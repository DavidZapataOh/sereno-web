//! Keeps the official dollar rates complete: each run fetches what is
//! missing, so the first loads the whole history and one after an outage
//! catches up.

mod sources;
mod workflow;

use std::collections::BTreeMap;

use common::Currency;
use ledger::{RateSource, RateValue};
use store::{Store, StoreError};
use time::{Date, Duration, macros::date};

pub use sources::{DATOS_ABIERTOS, Period, Published, SUPERFINANCIERA, SourceError, Sources};
pub use workflow::{OfficialRates, OfficialRatesActivities, SCHEDULE_ID, ensure_schedule};

/// The first day with an official rate.
const FIRST_DAY: Date = date!(1991 - 12 - 02);
/// How far back a day is still taken to the Superfinanciera, which answers
/// for one day at a time.
const RECENT: Duration = Duration::days(6);
/// A larger daily change needs both sources. It has happened five times since
/// 1991, the largest 6.1 %.
const JUMP_PERCENT: i128 = 5;

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// Worth trying again. What the other source gave is saved.
    #[error(transparent)]
    Source(#[from] SourceError),
    #[error("the sources disagree on {day}: {datos_abiertos} and {superfinanciera}")]
    Disagreement {
        day: Date,
        datos_abiertos: RateValue,
        superfinanciera: RateValue,
    },
    #[error("the rate of {day} went from {before} to {after}, and only one source says so")]
    UnconfirmedJump {
        day: Date,
        before: RateValue,
        after: RateValue,
    },
    #[error("there is no rate for the day before {day} to compare with")]
    Unanchored { day: Date },
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Fetches the rates missing up to the day after `today`. Rates are published the afternoon before they apply, so
/// tomorrow's may not be there yet.
///
/// # Errors
/// Returns [`LoadError`] when a source fails or a rate is not to be trusted.
/// Nothing doubtful is saved.
pub async fn load(store: &Store, sources: &Sources, today: Date) -> Result<(), LoadError> {
    let tomorrow = today + Duration::DAY;
    let (listed, certified) = tokio::try_join!(
        store.days_without_rate(RateSource::DatosAbiertos, FIRST_DAY, tomorrow),
        store.days_without_rate(RateSource::Superfinanciera, today - RECENT, tomorrow),
    )?;
    let (listed, certified) = tokio::join!(
        from_datos_abiertos(sources, listed.first().copied()),
        from_superfinanciera(sources, &certified),
    );
    let (listed, listed_error) = split(listed);
    let (mut certified, mut certified_error) = certified;

    // A large change in the list is taken to the other source, however old.
    for day in jumps(listed.iter()) {
        if value_on(&certified, day).is_none() {
            match sources.superfinanciera(day).await {
                Ok(published) => certified.extend(published),
                Err(error) => certified_error = Some(error),
            }
        }
    }
    match (
        check(store, listed.as_ref(), &certified).await,
        certified_error,
    ) {
        // The source that failed may confirm it on the next try.
        (Err(LoadError::UnconfirmedJump { .. }), Some(error)) => return Err(error.into()),
        (checked, error) => {
            checked?;
            certified_error = error;
        }
    }

    for published in listed.iter().chain(&certified) {
        let rates: Vec<_> = published.periods.iter().flat_map(|p| p.rates()).collect();
        if !rates.is_empty() {
            store
                .record_official_rates(&rates, &published.response)
                .await?;
        }
    }
    if let Some(error) = listed_error.or(certified_error) {
        return Err(error.into());
    }
    Ok(())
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

/// What it certifies for `days`, up to its first failure.
async fn from_superfinanciera(
    sources: &Sources,
    days: &[Date],
) -> (Vec<Published>, Option<SourceError>) {
    let mut certified = Vec::new();
    for day in days {
        if value_on(&certified, *day).is_none() {
            match sources.superfinanciera(*day).await {
                Ok(published) => certified.extend(published),
                Err(error) => return (certified, Some(error)),
            }
        }
    }
    (certified, None)
}

fn split<T, E>(result: Result<Option<T>, E>) -> (Option<T>, Option<E>) {
    match result {
        Ok(value) => (value, None),
        Err(error) => (None, Some(error)),
    }
}

fn value_on<'a>(
    published: impl IntoIterator<Item = &'a Published>,
    day: Date,
) -> Option<RateValue> {
    published
        .into_iter()
        .flat_map(|published| &published.periods)
        .find(|period| period.contains(day))
        .map(|period| period.value)
}

/// The first days of the periods that change too much from the one before.
fn jumps<'a>(published: impl Iterator<Item = &'a Published>) -> Vec<Date> {
    published
        .flat_map(|published| published.periods.windows(2))
        .filter(|pair| is_jump(pair[0].value, pair[1].value))
        .map(|pair| pair[1].from)
        .collect()
}

fn is_jump(before: RateValue, after: RateValue) -> bool {
    let (before, after) = (i128::from(before.as_e8()), i128::from(after.as_e8()));
    (after - before).abs() * 100 > before * JUMP_PERCENT
}

/// Where both sources speak they must agree; where only one does, it must not
/// jump.
async fn check(
    store: &Store,
    listed: Option<&Published>,
    certified: &[Published],
) -> Result<(), LoadError> {
    let mut values: BTreeMap<Date, RateValue> = BTreeMap::new();
    for period in certified.iter().flat_map(|published| &published.periods) {
        for rate in period.rates() {
            if let Some(datos_abiertos) = value_on(listed, rate.day)
                && datos_abiertos != rate.value
            {
                return Err(LoadError::Disagreement {
                    day: rate.day,
                    datos_abiertos,
                    superfinanciera: rate.value,
                });
            }
        }
        values.insert(period.from, period.value);
    }
    let certified_days = values.clone();
    values.extend(
        listed
            .iter()
            .flat_map(|published| &published.periods)
            .map(|period| (period.from, period.value)),
    );
    for (day, after) in values {
        let both = certified_days.contains_key(&day) && value_on(listed, day).is_some();
        if both || day == FIRST_DAY {
            continue;
        }
        let eve = day - Duration::DAY;
        let before = match value_on(listed.into_iter().chain(certified), eve) {
            Some(value) => value,
            None => {
                store
                    .official_rate(Currency::USD, Currency::COP, eve)
                    .await?
                    .ok_or(LoadError::Unanchored { day })?
                    .value
            }
        };
        if is_jump(before, after) {
            return Err(LoadError::UnconfirmedJump { day, before, after });
        }
    }
    Ok(())
}
