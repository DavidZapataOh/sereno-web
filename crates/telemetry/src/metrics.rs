//! Instruments behind Sereno's service level indicators.
//!
//! Names follow OpenTelemetry; Prometheus-compatible backends append the unit
//! (`_seconds`) to histograms and `_total` to counters. Labels are built only
//! through the typed constructors here, so no instrument can carry a free-form
//! or per-user value.

use opentelemetry::{
    KeyValue, global,
    metrics::{Counter, Gauge, Histogram, Meter},
};
use opentelemetry_sdk::metrics::{Aggregation, Instrument, Stream};

const METER: &str = "sereno";
const SECONDS: &str = "s";

const FIRST_NUMBER_LATENCY: &str = "first_number_latency";
const WHATSAPP_REPLY_LATENCY: &str = "whatsapp_reply_latency";
const LEDGER_POST_LATENCY: &str = "ledger_post_latency";

/// Bucket boundaries, in seconds. Every SLO threshold (5 s and 12 s for a
/// reply, 180 s and 600 s for the first number) is a boundary, so an SLO
/// counts good events straight from one `le` bucket, and the short lists keep
/// the series count low.
const BUCKETS: [(&str, &[f64]); 3] = [
    (
        FIRST_NUMBER_LATENCY,
        &[30.0, 60.0, 120.0, 180.0, 300.0, 600.0, 900.0, 1800.0],
    ),
    (
        WHATSAPP_REPLY_LATENCY,
        &[0.5, 1.0, 2.0, 3.0, 5.0, 8.0, 12.0, 20.0, 30.0],
    ),
    (
        LEDGER_POST_LATENCY,
        &[0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0],
    ),
];

/// How a WhatsApp reply was produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyPath {
    Deterministic,
    Llm,
}

impl ReplyPath {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Deterministic => "deterministic",
            Self::Llm => "llm",
        }
    }
}

/// The `path` label of [`whatsapp_reply_latency`].
#[must_use]
pub fn reply_path_attr(path: ReplyPath) -> KeyValue {
    KeyValue::new("path", path.as_str())
}

/// Time from a statement's arrival to the first figure sent to the user.
#[must_use]
pub fn first_number_latency() -> Histogram<f64> {
    seconds(
        FIRST_NUMBER_LATENCY,
        "Time from receiving a statement to sending its first figure",
    )
}

/// Time from an inbound WhatsApp message to Sereno's reply; label with [`reply_path_attr`].
#[must_use]
pub fn whatsapp_reply_latency() -> Histogram<f64> {
    seconds(
        WHATSAPP_REPLY_LATENCY,
        "Time from an inbound WhatsApp message to the reply",
    )
}

/// Time to post one entry to the ledger.
#[must_use]
pub fn ledger_post_latency() -> Histogram<f64> {
    seconds(LEDGER_POST_LATENCY, "Time to post one ledger entry")
}

/// Statements received in a supported format.
#[must_use]
pub fn statements_supported() -> Counter<u64> {
    counter(
        "statements_supported",
        "Statements received in a supported format",
    )
}

/// Supported statements whose movements reconcile with the stated balances.
#[must_use]
pub fn statements_reconciled() -> Counter<u64> {
    counter(
        "statements_reconciled",
        "Supported statements that reconcile with their balances",
    )
}

/// Figures sent to a user without passing verification; the target is zero.
#[must_use]
pub fn unverified_figure_sent() -> Counter<u64> {
    counter(
        "unverified_figure_sent",
        "Figures sent to a user without passing verification",
    )
}

/// Deadline alerts that came due.
#[must_use]
pub fn deadline_alert_due() -> Counter<u64> {
    counter("deadline_alert_due", "Deadline alerts that came due")
}

/// Deadline alerts delivered before their due time.
#[must_use]
pub fn deadline_alert_delivered_before_due() -> Counter<u64> {
    counter(
        "deadline_alert_delivered_before_due",
        "Deadline alerts delivered before their due time",
    )
}

/// Writes a restore test lost: from the last recovery marker in the restored
/// copy to the restore request.
#[must_use]
pub fn restore_rpo() -> Gauge<f64> {
    seconds_gauge(
        "restore_rpo",
        "Writes lost by the last restore test, from its last recovery marker to the request",
    )
}

/// Time from a restore test's request until the restored copy was validated.
#[must_use]
pub fn restore_rto() -> Gauge<f64> {
    seconds_gauge(
        "restore_rto",
        "Time from the last restore test's request until its copy was validated",
    )
}

/// 1 when the last restore test met its budgets and passed every check, else 0.
#[must_use]
pub fn restore_validation_passed() -> Gauge<u64> {
    meter()
        .u64_gauge("restore_validation_passed")
        .with_description("1 when the last restore test passed its validation, else 0")
        .build()
}

/// When the last official exchange rate Sereno has stops being in force, as a
/// Unix time.
#[must_use]
pub fn official_rate_ends() -> Gauge<f64> {
    seconds_gauge(
        "official_rate_ends",
        "Unix time at which the last official exchange rate saved stops being in force",
    )
}

/// The `sereno` meter, which every Sereno instrument belongs to.
#[must_use]
pub fn meter() -> Meter {
    global::meter(METER)
}

fn seconds(name: &'static str, description: &'static str) -> Histogram<f64> {
    meter()
        .f64_histogram(name)
        .with_unit(SECONDS)
        .with_description(description)
        .build()
}

fn seconds_gauge(name: &'static str, description: &'static str) -> Gauge<f64> {
    meter()
        .f64_gauge(name)
        .with_unit(SECONDS)
        .with_description(description)
        .build()
}

fn counter(name: &'static str, description: &'static str) -> Counter<u64> {
    meter()
        .u64_counter(name)
        .with_description(description)
        .build()
}

/// Meter-provider view giving each SLI histogram its [`BUCKETS`]; registered
/// in the single provider builder that production and tests share.
pub(crate) fn slo_buckets(instrument: &Instrument) -> Option<Stream> {
    if instrument.scope().name() != METER {
        return None;
    }
    let (_, boundaries) = BUCKETS
        .iter()
        .find(|(name, _)| *name == instrument.name())?;
    Stream::builder()
        .with_aggregation(Aggregation::ExplicitBucketHistogram {
            boundaries: boundaries.to_vec(),
            // Exports are cumulative, so min and max would span the process
            // lifetime and no SLO reads them.
            record_min_max: false,
        })
        .build()
        .ok()
}
