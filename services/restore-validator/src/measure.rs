//! Recovery point and recovery time of a restore test, against Sereno's budgets.

use std::fmt::Write as _;

use jiff::{SignedDuration, Timestamp};

use crate::checks::CheckOutcome;

/// The product loses at most five minutes of writes: RDS point-in-time
/// recovery restores to within the last five minutes
/// (<https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/USER_PIT.html>).
/// The measurement adds the recovery marker's 30 s interval, so the budget is
/// 300 s + 30 s + 30 s of margin.
pub const RPO_BUDGET: SignedDuration = SignedDuration::from_secs(360);
/// The database must be back, and proven sound, within an hour of asking for it.
pub const RTO_BUDGET: SignedDuration = SignedDuration::from_secs(3600);
/// Bound of the validation message, in bytes. `PutRestoreValidationResult`
/// documents no limit; this keeps a message with many failed checks readable.
pub const MESSAGE_LIMIT: usize = 1000;

/// A restore job of AWS Backup, as `DescribeRestoreJob` reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreJob {
    pub id: String,
    /// When the restore was requested.
    pub created_at: Timestamp,
    pub completed_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measurement {
    /// Writes lost: from the last recovery marker in the restored copy to the request.
    pub rpo: SignedDuration,
    /// From the request until the restored copy has been validated.
    pub rto: SignedDuration,
}

/// What the validator reports to AWS Backup (`PutRestoreValidationResult`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidationStatus {
    Successful,
    Failed,
}

/// RPO is `created_at − last_marker`; RTO is `validated_at − created_at`.
#[must_use]
pub fn measure(job: &RestoreJob, last_marker: Timestamp, validated_at: Timestamp) -> Measurement {
    Measurement {
        rpo: job.created_at.duration_since(last_marker),
        rto: validated_at.duration_since(job.created_at),
    }
}

/// Successful only when both budgets hold and every check passed. The message
/// names each measurement and every failed check, within [`MESSAGE_LIMIT`].
#[must_use]
pub fn verdict(m: &Measurement, checks: &[CheckOutcome]) -> (ValidationStatus, String) {
    let fits_rpo = m.rpo <= RPO_BUDGET;
    let meets_rto = m.rto <= RTO_BUDGET;
    let mut message = format!(
        "rpo {} s {} {} s; rto {} s {} {} s",
        m.rpo.as_secs(),
        if fits_rpo { "within" } else { "exceeds" },
        RPO_BUDGET.as_secs(),
        m.rto.as_secs(),
        if meets_rto { "within" } else { "exceeds" },
        RTO_BUDGET.as_secs(),
    );
    let failed: Vec<_> = checks.iter().filter(|check| !check.passed).collect();
    let _ = write!(
        message,
        "; {} of {} checks passed",
        checks.len() - failed.len(),
        checks.len()
    );
    let passed = checks.iter().filter(|check| check.passed);
    for check in failed.iter().copied().chain(passed) {
        let _ = write!(message, "; {}: {}", check.name, check.detail);
    }
    let status = if fits_rpo && meets_rto && failed.is_empty() {
        ValidationStatus::Successful
    } else {
        ValidationStatus::Failed
    };
    (status, truncate(message))
}

/// Cuts `message` to [`MESSAGE_LIMIT`] bytes on a character boundary.
#[must_use]
pub fn truncate(mut message: String) -> String {
    if message.len() > MESSAGE_LIMIT {
        let mut end = MESSAGE_LIMIT - '…'.len_utf8();
        while !message.is_char_boundary(end) {
            end -= 1;
        }
        message.truncate(end);
        message.push('…');
    }
    message
}

/// Exports a restore test's outcome through OpenTelemetry: RPO and RTO when
/// they were measured, and whether its validation passed.
pub fn record(measurement: Option<&Measurement>, status: ValidationStatus) {
    if let Some(m) = measurement {
        telemetry::metrics::restore_rpo().record(m.rpo.as_secs_f64(), &[]);
        telemetry::metrics::restore_rto().record(m.rto.as_secs_f64(), &[]);
    }
    telemetry::metrics::restore_validation_passed()
        .record(u64::from(status == ValidationStatus::Successful), &[]);
}
