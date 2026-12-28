//! `restore-validator --job-id <id>`: validates the copy of the database that
//! an AWS Backup restore job created, reports the result to AWS Backup and
//! exports RPO and RTO to the local Collector. The host runs it when a restore
//! test completes; AWS Backup deletes the copy once a result is reported or
//! the validation window closes.
//! <https://docs.aws.amazon.com/aws-backup/latest/devguide/restore-testing-validation.html>

use std::{env, process::ExitCode, time::Duration};

use aws_sdk_backup::{
    error::DisplayErrorContext,
    types::{RestoreJobStatus, RestoreValidationStatus},
};
use jiff::Timestamp;
use restore_validator::{
    checks::{self, Check, RestoreCheck as _},
    measure::{self, Measurement, RestoreJob, ValidationStatus},
};
use sqlx::{PgPool, postgres::PgPoolOptions};
use telemetry::{TelemetryConfig, TelemetryGuard};
use tokio::time::{Instant, sleep};

/// The database user the restored copy is read as: it may read only the
/// recovery marker, the migration history and the ledgers.
const DB_USER: &str = "restore_validator";
/// A restore job reports COMPLETED when the instance exists; it may still be
/// finishing its own setup. The wait stays well inside the 2 h validation window.
const AVAILABLE_TIMEOUT: Duration = Duration::from_mins(30);
const POLL_INTERVAL: Duration = Duration::from_secs(15);

/// Every way a run ends records `restore_validation_passed`, and every way that
/// knows the job reports FAILED or SUCCESSFUL to AWS Backup.
#[tokio::main]
async fn main() -> ExitCode {
    // Declared first so it is dropped last, flushing the metrics on exit.
    let _telemetry = start_telemetry();
    let Some(job_id) = job_id_from(env::args().skip(1)) else {
        eprintln!("usage: restore-validator --job-id <restore job id>");
        measure::record(None, ValidationStatus::Failed);
        return ExitCode::from(2);
    };
    let sdk = aws_config::load_from_env().await;
    let backup = aws_sdk_backup::Client::new(&sdk);

    let (measurement, status, message) = match describe(&backup, &job_id).await {
        Err(reason) => (None, ValidationStatus::Failed, measure::truncate(reason)),
        Ok(job) => match validate(&aws_sdk_rds::Client::new(&sdk), &job).await {
            Ok((measurement, outcomes)) => {
                let (status, message) = measure::verdict(&measurement, &outcomes);
                (Some(measurement), status, message)
            }
            Err(reason) => (None, ValidationStatus::Failed, measure::truncate(reason)),
        },
    };
    measure::record(measurement.as_ref(), status);
    println!("restore job {job_id}: {status:?}: {message}");

    let reported = backup
        .put_restore_validation_result()
        .restore_job_id(&job_id)
        .validation_status(match status {
            ValidationStatus::Successful => RestoreValidationStatus::Successful,
            ValidationStatus::Failed => RestoreValidationStatus::Failed,
        })
        .validation_status_message(message)
        .send()
        .await;
    if let Err(error) = reported {
        eprintln!(
            "cannot report the validation to AWS Backup: {}",
            DisplayErrorContext(error)
        );
        return ExitCode::FAILURE;
    }
    match status {
        ValidationStatus::Successful => ExitCode::SUCCESS,
        ValidationStatus::Failed => ExitCode::FAILURE,
    }
}

/// The value of `--job-id`, the only argument.
fn job_id_from(mut args: impl Iterator<Item = String>) -> Option<String> {
    match (args.next().as_deref(), args.next(), args.next()) {
        (Some("--job-id"), Some(id), None)
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') =>
        {
            Some(id)
        }
        _ => None,
    }
}

/// Without telemetry the validation still runs and reports to AWS Backup.
fn start_telemetry() -> Option<TelemetryGuard> {
    match TelemetryConfig::from_env("restore-validator", env!("CARGO_PKG_VERSION"))
        .and_then(telemetry::init)
    {
        Ok(guard) => Some(guard),
        Err(error) => {
            eprintln!("telemetry is off: {error}");
            None
        }
    }
}

struct CompletedJob {
    restore: RestoreJob,
    /// Identifier of the RDS instance the job created.
    instance: String,
}

async fn describe(backup: &aws_sdk_backup::Client, job_id: &str) -> Result<CompletedJob, String> {
    let job = backup
        .describe_restore_job()
        .restore_job_id(job_id)
        .send()
        .await
        .map_err(|error| {
            format!(
                "cannot describe the restore job: {}",
                DisplayErrorContext(error)
            )
        })?;
    if job.status() != Some(&RestoreJobStatus::Completed) {
        return Err(format!(
            "the restore job is {:?}, not COMPLETED",
            job.status()
        ));
    }
    let timestamp = |date: Option<&aws_sdk_backup::primitives::DateTime>, what: &str| {
        date.and_then(|date| Timestamp::new(date.secs(), date.subsec_nanos().cast_signed()).ok())
            .ok_or_else(|| format!("the restore job has no {what}"))
    };
    let instance = job
        .created_resource_arn()
        .and_then(db_instance_identifier)
        .ok_or("the restore job created no RDS instance")?;
    Ok(CompletedJob {
        restore: RestoreJob {
            id: job_id.to_owned(),
            created_at: timestamp(job.creation_date(), "creation date")?,
            completed_at: timestamp(job.completion_date(), "completion date")?,
        },
        instance: instance.to_owned(),
    })
}

/// `awsbackup-restore-test-…` in `arn:aws:rds:<region>:<account>:db:awsbackup-restore-test-…`.
fn db_instance_identifier(arn: &str) -> Option<&str> {
    let mut parts = arn.splitn(7, ':');
    match (parts.next(), parts.nth(1), parts.nth(2), parts.next()) {
        (Some("arn"), Some("rds"), Some("db"), Some(id)) if !id.is_empty() => Some(id),
        _ => None,
    }
}

/// Reaches the restored copy and measures it. An error is the reason the
/// copy could not be validated, which fails the restore test.
async fn validate(
    rds: &aws_sdk_rds::Client,
    job: &CompletedJob,
) -> Result<(Measurement, Vec<checks::CheckOutcome>), String> {
    let target = wait_until_available(rds, &job.instance).await?;
    let options = target
        .signed_connect_options()
        .await
        .map_err(|error| format!("cannot sign in as {DB_USER}: {error}"))?;
    let db: PgPool = PgPoolOptions::new()
        .max_connections(1)
        // A new connection would need another token: these last 15 minutes.
        .max_lifetime(None)
        .acquire_timeout(Duration::from_secs(30))
        .connect_with(options)
        .await
        .map_err(|error| format!("cannot connect to {}: {error}", job.instance))?;

    let last_marker = checks::last_marker(&db)
        .await
        .map_err(|error| format!("cannot read the recovery marker: {error}"))?
        .ok_or("the restored copy has no recovery marker")?;
    let mut outcomes = Vec::with_capacity(Check::ALL.len());
    for check in Check::ALL {
        outcomes.push(check.run(&db).await);
    }
    db.close().await;
    Ok((
        measure::measure(&job.restore, last_marker, Timestamp::now()),
        outcomes,
    ))
}

async fn wait_until_available(
    rds: &aws_sdk_rds::Client,
    instance: &str,
) -> Result<store::Rds, String> {
    let deadline = Instant::now() + AVAILABLE_TIMEOUT;
    loop {
        let described = rds
            .describe_db_instances()
            .db_instance_identifier(instance)
            .send()
            .await
            .map_err(|error| {
                format!("cannot describe {instance}: {}", DisplayErrorContext(error))
            })?;
        let db = described
            .db_instances()
            .first()
            .ok_or_else(|| format!("{instance} does not exist"))?;
        if db.db_instance_status() == Some("available") {
            let endpoint = db
                .endpoint()
                .and_then(|endpoint| Some((endpoint.address()?, endpoint.port()?)))
                .ok_or_else(|| format!("{instance} has no endpoint"))?;
            return Ok(store::Rds {
                host: endpoint.0.to_owned(),
                port: u16::try_from(endpoint.1)
                    .map_err(|_| format!("{instance} has no valid port"))?,
                database: db
                    .db_name()
                    .ok_or_else(|| format!("{instance} has no database name"))?
                    .to_owned(),
                user: DB_USER.to_owned(),
            });
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "{instance} is still {:?} after {} minutes",
                db.db_instance_status(),
                AVAILABLE_TIMEOUT.as_secs() / 60
            ));
        }
        sleep(POLL_INTERVAL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> impl Iterator<Item = String> {
        list.iter()
            .map(|arg| (*arg).to_owned())
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn takes_exactly_one_job_id() {
        assert_eq!(
            job_id_from(args(&["--job-id", "5A0B6E12-07F4-4F2C-9C40-7E1D2E3F4A5B"])).as_deref(),
            Some("5A0B6E12-07F4-4F2C-9C40-7E1D2E3F4A5B")
        );
        assert_eq!(job_id_from(args(&[])), None);
        assert_eq!(job_id_from(args(&["--job-id"])), None);
        assert_eq!(job_id_from(args(&["--job-id", ""])), None);
        assert_eq!(job_id_from(args(&["--job-id", "a", "b"])), None);
        assert_eq!(job_id_from(args(&["--job", "a"])), None);
        assert_eq!(job_id_from(args(&["--job-id", "a;reboot"])), None);
    }

    #[test]
    fn finds_the_restored_instance_in_its_arn() {
        assert_eq!(
            db_instance_identifier(
                "arn:aws:rds:us-east-1:111111111111:db:awsbackup-restore-test-0a1b2c"
            ),
            Some("awsbackup-restore-test-0a1b2c")
        );
        assert_eq!(
            db_instance_identifier(
                "arn:aws:rds:us-east-1:111111111111:cluster:awsbackup-restore-test-0a1b2c"
            ),
            None
        );
        assert_eq!(
            db_instance_identifier("arn:aws:dynamodb:us-east-1:111111111111:table/sereno-keystore"),
            None
        );
        assert_eq!(
            db_instance_identifier("arn:aws:rds:us-east-1:111111111111:db:"),
            None
        );
    }
}
