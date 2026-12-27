//! Keeps the official dollar rates complete: each run fetches what is
//! missing, so the first loads the whole history and one after an outage
//! catches up. Each day is judged apart: a doubtful one is left out and asked
//! for again, and does not hold back the others.

mod sources;
mod workflow;

use std::collections::{BTreeMap, BTreeSet};

use common::Currency;
use ledger::{RateSource, RateValue};
use store::{Store, StoreError};
use time::{Date, Duration, macros::date};

pub use sources::{DATOS_ABIERTOS, Period, Published, SUPERFINANCIERA, SourceError, Sources};
pub use workflow::{OfficialRates, OfficialRatesActivities, SCHEDULE_ID, ensure_schedule};

/// The first day with an official rate.
pub const FIRST_DAY: Date = date!(1991 - 12 - 02);
/// How far back every day is taken to the Superfinanciera, which answers for
/// one at a time. An older one is when it is disputed or changes too much.
const RECENT: Duration = Duration::days(6);
/// A larger daily change needs both sources. It has happened five times since
/// 1991, the largest 6.1 %.
const JUMP_PERCENT: i128 = 5;

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// Worth trying again. What the other source gave is saved.
    #[error(transparent)]
    Source(#[from] SourceError),
    /// Between the sources, or with the rate already saved. From then on that
    /// day needs both.
    #[error("there are two rates for {day}: {one} and {other}")]
    Disagreement {
        day: Date,
        one: RateValue,
        other: RateValue,
    },
    /// The authority was asked and has no rate for that day.
    #[error("the Superfinanciera does not certify the rate that datos.gov.co gives for {day}")]
    Uncertified { day: Date },
    #[error("the sources disagreed on {day}, and only one answers now")]
    Disputed { day: Date },
    #[error("the rate of {day} went from {before} to {after}, and only one source says so")]
    UnconfirmedJump {
        day: Date,
        before: RateValue,
        after: RateValue,
    },
    #[error(
        "only one source gives the rate of {day}, and there is none the day before to compare with"
    )]
    Unanchored { day: Date },
    #[error(transparent)]
    Store(#[from] StoreError),
}

type Values = BTreeMap<Date, RateValue>;

/// Fetches the rates missing up to the day after `today`, the last one that
/// can be needed. They are published the afternoon before they apply, so
/// tomorrow's may not be there yet.
///
/// # Errors
/// Returns [`LoadError`] when a source fails or a rate is not to be trusted.
/// Every other rate is saved.
pub async fn load(store: &Store, sources: &Sources, today: Date) -> Result<(), LoadError> {
    let tomorrow = today + Duration::DAY;
    let (listed, recent, disputed) = tokio::try_join!(
        store.days_without_rate(RateSource::DatosAbiertos, FIRST_DAY, tomorrow),
        store.days_without_rate(RateSource::Superfinanciera, today - RECENT, tomorrow),
        store.disputed_rate_days(Currency::USD, Currency::COP),
    )?;
    // The day after a disputed one has none before to be compared with, so it
    // needs both sources too.
    let certified: BTreeSet<_> = disputed
        .iter()
        .flat_map(|day| [*day, *day + Duration::DAY])
        .chain(recent)
        .collect();
    let Some(first) = listed.first().into_iter().chain(&certified).min().copied() else {
        return Ok(());
    };
    let mut answers = Certified::default();
    let (listed, ()) = tokio::join!(
        from_datos_abiertos(sources, listed.first().copied()),
        answers.ask(sources, certified),
    );
    let (listed, listed_error) = match listed {
        Ok(listed) => (listed, None),
        Err(error) => (None, Some(error)),
    };
    let listed_values = values(&listed, tomorrow);
    // A large change in the list is taken to the other source, however old.
    answers.ask(sources, jumps(&listed_values)).await;
    let certified_values = values(&answers.published, tomorrow);

    let mut known = store
        .official_rates(Currency::USD, Currency::COP, first - Duration::DAY)
        .await?;
    let mut doubts = Vec::new();
    let mut trusted = BTreeSet::new();
    let days: BTreeSet<_> = listed_values
        .keys()
        .chain(certified_values.keys())
        .collect();
    for day in days {
        let given = Given {
            listed: listed_values.get(day).copied(),
            certified: certified_values.get(day).copied(),
            denied: answers.denied.contains(day),
            disputed: disputed.contains(day),
        };
        match judge(*day, given, &known) {
            Ok(value) => {
                known.insert(*day, value);
                trusted.insert(*day);
            }
            Err(doubt) => {
                tracing::warn!(%doubt, "a rate was left out");
                let disputed = match doubt {
                    LoadError::Disagreement { .. } => true,
                    // Tomorrow's may only be late.
                    LoadError::Uncertified { day } => day <= today,
                    _ => false,
                };
                if disputed {
                    store
                        .dispute_official_rate(Currency::USD, Currency::COP, *day)
                        .await?;
                }
                doubts.push(doubt);
            }
        }
    }

    for published in listed.iter().chain(&answers.published) {
        let rates: Vec<_> = published
            .periods
            .iter()
            .flat_map(|period| period.rates())
            .filter(|rate| trusted.contains(&rate.day))
            .collect();
        if !rates.is_empty() {
            store
                .record_official_rates(&rates, &published.response)
                .await?;
        }
    }
    // Waiting does not settle a disagreement. The source that failed may
    // settle any other doubt.
    if let Some(at) = doubts
        .iter()
        .position(|doubt| matches!(doubt, LoadError::Disagreement { .. }))
    {
        return Err(doubts.swap_remove(at));
    }
    if let Some(error) = listed_error.or(answers.error) {
        return Err(error.into());
    }
    doubts.into_iter().next().map_or(Ok(()), Err)
}

/// The list from the day before the first one missing, to compare with.
async fn from_datos_abiertos(
    sources: &Sources,
    missing: Option<Date>,
) -> Result<Option<Published>, SourceError> {
    match missing {
        Some(day) => sources.datos_abiertos(day - Duration::DAY).await.map(Some),
        None => Ok(None),
    }
}

/// What the Superfinanciera answers.
#[derive(Default)]
struct Certified {
    published: Vec<Published>,
    /// The days it has no rate for.
    denied: BTreeSet<Date>,
    error: Option<SourceError>,
}

impl Certified {
    /// Asks for each of `days` not answered yet, while it can be reached.
    async fn ask(&mut self, sources: &Sources, days: impl IntoIterator<Item = Date>) {
        for day in days {
            let answered = self
                .published
                .iter()
                .flat_map(|published| &published.periods)
                .any(|period| period.contains(day));
            if answered || self.denied.contains(&day) {
                continue;
            }
            if let Some(SourceError::Unreachable { .. }) = self.error {
                return;
            }
            match sources.superfinanciera(day).await {
                Ok(Some(published)) => self.published.push(published),
                Ok(None) => {
                    self.denied.insert(day);
                }
                Err(error) => self.error = Some(error),
            }
        }
    }
}

/// The rate of each day up to `last`.
fn values<'a>(published: impl IntoIterator<Item = &'a Published>, last: Date) -> Values {
    published
        .into_iter()
        .flat_map(|published| &published.periods)
        .flat_map(|period| period.rates())
        .filter(|rate| rate.day <= last)
        .map(|rate| (rate.day, rate.value))
        .collect()
}

/// The days that change too much from the one before.
fn jumps(values: &Values) -> Vec<Date> {
    values
        .iter()
        .zip(values.iter().skip(1))
        .filter(|((_, before), (_, after))| is_jump(**before, **after))
        .map(|(_, (day, _))| *day)
        .collect()
}

fn is_jump(before: RateValue, after: RateValue) -> bool {
    let (before, after) = (i128::from(before.as_e8()), i128::from(after.as_e8()));
    (after - before).abs() * 100 > before * JUMP_PERCENT
}

/// What the sources say of a day.
#[derive(Clone, Copy)]
struct Given {
    listed: Option<RateValue>,
    certified: Option<RateValue>,
    denied: bool,
    disputed: bool,
}

/// The rate of `day`, when it can be trusted: everyone who gives one gives
/// the same, and one that only one source gives does not jump.
fn judge(day: Date, given: Given, known: &Values) -> Result<RateValue, LoadError> {
    let saved = known.get(&day).copied();
    let mut all = [saved, given.certified, given.listed].into_iter().flatten();
    let one = all.next().ok_or(LoadError::Unanchored { day })?;
    if let Some(other) = all.find(|other| *other != one) {
        return Err(LoadError::Disagreement { day, one, other });
    }
    let both = given.certified.is_some() && given.listed.is_some();
    if saved.is_some() || both || day == FIRST_DAY {
        return Ok(one);
    }
    if given.denied {
        return Err(LoadError::Uncertified { day });
    }
    if given.disputed {
        return Err(LoadError::Disputed { day });
    }
    let before = *known
        .get(&(day - Duration::DAY))
        .ok_or(LoadError::Unanchored { day })?;
    if is_jump(before, one) {
        return Err(LoadError::UnconfirmedJump {
            day,
            before,
            after: one,
        });
    }
    Ok(one)
}
