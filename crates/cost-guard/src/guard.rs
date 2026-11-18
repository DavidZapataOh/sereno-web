use std::{fmt, future::Future, io, time::Duration};

use common::UserId;
use jiff::{Timestamp, civil};
use opentelemetry::{KeyValue, metrics::Counter};
use sqlx::PgPool;
use telemetry::db::{self, SafeDbError};
use tracing::{Instrument as _, Span};

use crate::{Budget, Budgets, CostKind, Limit, Priority, TemplateCategory, budget_day, limit_for};

/// Longest wait for the counters, connection included, before a call is
/// refused. A reservation is one indexed upsert (about 0.3 ms); waiting longer
/// only queues paid work behind a struggling database, whatever pool settings
/// the service uses. A query cut off after Postgres committed leaves its units
/// charged: the error refuses work, it never lets spend through.
const QUERY_TIMEOUT: Duration = Duration::from_millis(250);

/// Adds `$4` to the user's counter for the day only while the total stays
/// within the limit `$5`. A single statement: concurrent reservations of one
/// row wait on its lock and each sees the latest total. The condition reads
/// `spent <= limit - units` rather than `spent + units <= limit` so it cannot
/// overflow `bigint`; `units <= limit` is checked before, which also covers
/// the first insert of the day. No row returned means the limit was reached.
const RESERVE: &str = "\
    INSERT INTO cost_counter (user_id, kind, day, units) VALUES ($1, $2, $3::date, $4) \
    ON CONFLICT (user_id, kind, day) DO UPDATE SET units = cost_counter.units + EXCLUDED.units \
    WHERE cost_counter.units <= $5 - EXCLUDED.units \
    RETURNING units";

const SPENT: &str =
    "SELECT units FROM cost_counter WHERE user_id = $1 AND kind = $2 AND day = $3::date";

const ADJUST: &str = "UPDATE cost_counter SET units = units + $4 WHERE user_id = $1 AND kind = $2 AND day = $3::date";

/// Enforces the per-user daily [`Budgets`] with counters in Postgres.
///
/// Reserve before calling a paid service, then [`settle`](Self::settle) with
/// what it actually cost. When the counters cannot be reached, everything but
/// deadline alerts is refused.
///
/// Build it after `telemetry::init`: its instruments bind to the meter
/// provider installed at construction. Call it from a Tokio runtime, which
/// runs the deadline-alert override checks.
pub struct CostGuard {
    pool: PgPool,
    budgets: Budgets,
    clock: fn() -> Timestamp,
    metrics: Metrics,
}

/// Units held against one user's day, to settle once the call completes.
#[derive(Debug)]
#[must_use = "settle the reservation with the actual cost, 0 if the call failed"]
pub struct Reservation {
    user: UserId,
    kind: CostKind,
    day: civil::Date,
    units: u64,
    /// Deadline alerts are never written to the counters.
    counted: bool,
}

#[derive(thiserror::Error)]
pub enum CostGuardError {
    /// The budget for this priority has no room left today.
    #[error("daily budget exhausted at the {} limit", limit_label(*.limit))]
    Exceeded { limit: Limit },
    /// The counters could not be read or written.
    #[error("cost counters unavailable: {}", SafeDbError::from(.0))]
    Unavailable(sqlx::Error),
}

/// Shows a database error only as its [`SafeDbError`]: the raw error quotes
/// the values Postgres complained about.
impl fmt::Debug for CostGuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exceeded { limit } => f.debug_struct("Exceeded").field("limit", limit).finish(),
            Self::Unavailable(err) => f
                .debug_tuple("Unavailable")
                .field(&SafeDbError::from(err))
                .finish(),
        }
    }
}

impl CostGuard {
    #[must_use]
    pub fn new(pool: PgPool, budgets: Budgets) -> Self {
        Self {
            pool,
            budgets,
            clock: Timestamp::now,
            metrics: Metrics::new(),
        }
    }

    /// Replaces the wall clock that picks the budget day.
    #[must_use]
    pub fn with_clock(self, clock: fn() -> Timestamp) -> Self {
        Self { clock, ..self }
    }

    /// Holds `units` of `kind` against the user's budget for today in Bogota.
    ///
    /// Allowed while the day's total plus `units` stays at or below the limit
    /// `priority` stops at. A [`Priority::DeadlineAlert`] is allowed at once
    /// and never counted; one that would take the day past the hard limit is
    /// recorded as an override in the background.
    ///
    /// # Errors
    ///
    /// [`CostGuardError::Exceeded`] when the limit would be passed, and
    /// [`CostGuardError::Unavailable`] when the counters cannot be reached.
    pub async fn reserve(
        &self,
        user: UserId,
        kind: CostKind,
        units: u64,
        priority: Priority,
    ) -> Result<Reservation, CostGuardError> {
        let day = budget_day((self.clock)()).date;
        let budget = self.budget(kind);
        let (Some(limit), Some(stop)) = (limit_for(&budget, priority), priority.stops_at()) else {
            self.record_deadline_override(user, kind, day, units, budget.hard);
            return Ok(Reservation {
                user,
                kind,
                day,
                units,
                counted: false,
            });
        };

        // A limit beyond what `bigint` holds cannot be reached anyway.
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let amount = match i64::try_from(units) {
            Ok(amount) if amount <= limit => amount,
            _ => return Err(self.exceeded(kind, stop)),
        };
        let reserved = traced(
            db::span("INSERT", "cost_counter"),
            sqlx::query(RESERVE)
                .bind(user.as_uuid())
                .bind(kind.code())
                .bind(day.to_string())
                .bind(amount)
                .bind(limit)
                .fetch_optional(&self.pool),
        )
        .await;
        match reserved {
            Ok(Some(_)) => Ok(Reservation {
                user,
                kind,
                day,
                units,
                counted: true,
            }),
            Ok(None) => Err(self.exceeded(kind, stop)),
            Err(err) => {
                tracing::warn!(error = %SafeDbError::from(&err), cost.kind = kind.code(), "cost counters unavailable; refusing the call");
                self.metrics
                    .blocked
                    .add(1, &[kind_attr(kind), limit_attr("unavailable")]);
                Err(CostGuardError::Unavailable(err))
            }
        }
    }

    /// Replaces the reserved units with `actual_units`, on the day the
    /// reservation was made, and records the spend.
    ///
    /// # Errors
    ///
    /// [`CostGuardError::Unavailable`] when the counter cannot be updated in
    /// time; the reservation then stays charged at its reserved units.
    pub async fn settle(
        &self,
        reservation: Reservation,
        actual_units: u64,
    ) -> Result<(), CostGuardError> {
        self.metrics.record_spend(reservation.kind, actual_units);
        if !reservation.counted || actual_units == reservation.units {
            return Ok(());
        }
        // A counted reservation fits `bigint`; an actual that does not
        // saturates and the database refuses the overflow.
        let reserved = i64::try_from(reservation.units).unwrap_or(i64::MAX);
        let actual = i64::try_from(actual_units).unwrap_or(i64::MAX);
        traced(
            db::span("UPDATE", "cost_counter"),
            sqlx::query(ADJUST)
                .bind(reservation.user.as_uuid())
                .bind(reservation.kind.code())
                .bind(reservation.day.to_string())
                .bind(actual - reserved)
                .execute(&self.pool),
        )
        .await
        .map(drop)
        .map_err(|err| {
            tracing::warn!(error = %SafeDbError::from(&err), cost.kind = reservation.kind.code(), "could not settle a cost reservation");
            CostGuardError::Unavailable(err)
        })
    }

    const fn budget(&self, kind: CostKind) -> Budget {
        match kind {
            CostKind::AiTokens { .. } => self.budgets.ai_micro_usd,
            CostKind::WhatsAppBusinessInitiated { .. } => self.budgets.whatsapp_messages,
        }
    }

    fn exceeded(&self, kind: CostKind, limit: Limit) -> CostGuardError {
        self.metrics
            .blocked
            .add(1, &[kind_attr(kind), limit_attr(limit_label(limit))]);
        CostGuardError::Exceeded { limit }
    }

    /// Counts a deadline alert that takes the day past `hard`, off the
    /// request path: the alert goes out whatever the counters say, or if
    /// they are down. Reads only.
    fn record_deadline_override(
        &self,
        user: UserId,
        kind: CostKind,
        day: civil::Date,
        units: u64,
        hard: u64,
    ) {
        let pool = self.pool.clone();
        let overridden = self.metrics.overridden.clone();
        let read = async move {
            let spent = traced(
                db::span("SELECT", "cost_counter"),
                sqlx::query_scalar::<_, i64>(SPENT)
                    .bind(user.as_uuid())
                    .bind(kind.code())
                    .bind(day.to_string())
                    .fetch_optional(&pool),
            )
            .await;
            match spent {
                Ok(spent) => {
                    // `units >= 0` is a table constraint.
                    let spent = spent.map_or(0, i64::cast_unsigned);
                    if spent.checked_add(units).is_none_or(|total| total > hard) {
                        overridden.add(1, &[KeyValue::new("reason", "deadline")]);
                    }
                }
                Err(err) => {
                    tracing::warn!(error = %SafeDbError::from(&err), cost.kind = kind.code(), "cost counters unavailable; deadline alert sent without checking the budget");
                }
            }
        };
        tokio::spawn(read.instrument(Span::current()));
    }
}

async fn traced<T>(
    span: Span,
    query: impl Future<Output = Result<T, sqlx::Error>>,
) -> Result<T, sqlx::Error> {
    let result = tokio::time::timeout(QUERY_TIMEOUT, query.instrument(span.clone()))
        .await
        .unwrap_or_else(|_| {
            Err(sqlx::Error::Io(io::Error::new(
                io::ErrorKind::TimedOut,
                "cost counters did not answer in time",
            )))
        });
    if let Err(err) = &result {
        db::record_error(&span, err);
    }
    result
}

/// Instruments on the `sereno` meter. Labels take only fixed values: never a
/// user.
struct Metrics {
    blocked: Counter<u64>,
    overridden: Counter<u64>,
    ai_cost_usd: Counter<f64>,
    whatsapp_messages: Counter<u64>,
}

impl Metrics {
    fn new() -> Self {
        let meter = telemetry::metrics::meter();
        Self {
            blocked: meter
                .u64_counter("cost_guard_blocked")
                .with_description("Paid calls refused by a daily budget or with the counters down")
                .build(),
            overridden: meter
                .u64_counter("cost_guard_override")
                .with_description("Deadline alerts sent past the hard daily budget")
                .build(),
            ai_cost_usd: meter
                .f64_counter("ai_cost_usd")
                .with_description("AI spend in US dollars")
                .build(),
            whatsapp_messages: meter
                .u64_counter("whatsapp_messages")
                .with_description("Business-initiated WhatsApp messages sent")
                .build(),
        }
    }

    fn record_spend(&self, kind: CostKind, units: u64) {
        match kind {
            CostKind::AiTokens { model } => {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "exact below 2^53 micro-USD, billions of dollars"
                )]
                let usd = units as f64 / 1_000_000.0;
                self.ai_cost_usd
                    .add(usd, &[KeyValue::new("model", model.0)]);
            }
            CostKind::WhatsAppBusinessInitiated { category } => {
                self.whatsapp_messages.add(
                    units,
                    &[KeyValue::new("category", category_label(category))],
                );
            }
        }
    }
}

fn kind_attr(kind: CostKind) -> KeyValue {
    KeyValue::new("kind", kind.code())
}

fn limit_attr(limit: &'static str) -> KeyValue {
    KeyValue::new("limit", limit)
}

const fn limit_label(limit: Limit) -> &'static str {
    match limit {
        Limit::Soft => "soft",
        Limit::Hard => "hard",
    }
}

const fn category_label(category: TemplateCategory) -> &'static str {
    match category {
        TemplateCategory::Utility => "utility",
        TemplateCategory::Marketing => "marketing",
        TemplateCategory::Authentication => "authentication",
    }
}
