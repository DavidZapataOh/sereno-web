//! The database checks run Postgres in a container (`store::testing`): they need a Docker daemon.

use common::{Currency, UserId};
use jiff::{SignedDuration, Timestamp};
use ledger::{AccountSubtype, Posting, TransactionDraft, TransactionId, TransactionKind};
use restore_validator::{
    checks::{CheckOutcome, LedgersCheck, RestoreCheck as _, SchemaVersionCheck},
    measure::{Measurement, RestoreJob, ValidationStatus, measure, verdict},
};
use sqlx::PgPool;
use store::{NewAccount, Store, testing::pool_as};
use time::macros::date;
use uuid::Uuid;

fn t0() -> Timestamp {
    "2026-12-01T06:00:00Z".parse().expect("valid timestamp")
}

fn mins(n: i64) -> SignedDuration {
    SignedDuration::from_mins(n)
}

fn secs(n: i64) -> SignedDuration {
    SignedDuration::from_secs(n)
}

fn job(created_at: Timestamp, completed_at: Timestamp) -> RestoreJob {
    RestoreJob {
        id: "a1b2c3d4-0000-4000-8000-000000000000".to_owned(),
        created_at,
        completed_at,
    }
}

fn m(rpo: SignedDuration, rto: SignedDuration) -> Measurement {
    Measurement { rpo, rto }
}

fn outcome(name: &'static str, passed: bool) -> CheckOutcome {
    CheckOutcome {
        name,
        passed,
        detail: if passed { "ok" } else { "broken" }.to_owned(),
    }
}

#[test]
fn rpo_is_request_time_minus_last_marker() {
    assert_eq!(
        measure(
            &job(t0(), t0() + mins(40)),
            t0() - secs(90),
            t0() + mins(45)
        )
        .rpo,
        secs(90)
    );
}

#[test]
fn rto_includes_validation_time() {
    assert_eq!(
        measure(&job(t0(), t0() + mins(40)), t0(), t0() + mins(45)).rto,
        mins(45)
    );
}

#[test]
fn within_both_budgets_and_every_check_passing_succeeds() {
    let (status, message) = verdict(&m(secs(360), mins(60)), &[outcome("schema_version", true)]);
    assert_eq!(status, ValidationStatus::Successful, "{message}");
    assert!(
        message.ends_with("; schema_version: ok")
            && message.contains("rpo 360 s")
            && message.contains("rto 3600 s"),
        "{message}"
    );
}

#[test]
fn marker_older_than_budget_fails() {
    let (s, msg) = verdict(&m(secs(361), mins(10)), &[]);
    assert_eq!(s, ValidationStatus::Failed);
    assert!(msg.contains("rpo"), "{msg}");
}

#[test]
fn rto_over_one_hour_fails() {
    let (s, msg) = verdict(&m(secs(60), mins(61)), &[]);
    assert_eq!(s, ValidationStatus::Failed);
    assert!(msg.contains("rto"), "{msg}");
}

#[test]
fn any_failed_check_fails() {
    let (s, msg) = verdict(
        &m(secs(60), mins(10)),
        &[outcome("schema_version", false), outcome("other", true)],
    );
    assert_eq!(s, ValidationStatus::Failed);
    assert!(msg.contains("schema_version: broken"), "{msg}");
}

#[test]
fn the_message_fits_aws_backup() {
    let many: Vec<_> = (0..200).map(|_| outcome("schema_version", false)).collect();
    let (_, msg) = verdict(&m(secs(60), mins(10)), &many);
    assert!(
        msg.len() <= restore_validator::measure::MESSAGE_LIMIT,
        "{} bytes",
        msg.len()
    );
}

/// A pool that signs in as `restore_validator`, the user the validator connects as.
async fn as_validator(migrated: &PgPool) -> PgPool {
    pool_as(migrated, "restore_validator", 1).await
}

/// Somebody with three transactions.
async fn somebody(store: &Store) -> UserId {
    let user = UserId::new(Uuid::now_v7());
    let mut work = store.unit_of_work(user).await.expect("begin");
    work.create_person(&[1; 33]).await.expect("person");
    let mut accounts = Vec::new();
    for subtype in [AccountSubtype::BankDeposit, AccountSubtype::Unclassified] {
        let account = NewAccount {
            subtype,
            currency: Currency::COP,
            business_id: None,
            institution: None,
            opened_on: date!(2026 - 01 - 01),
        };
        accounts.push(work.open_account(account).await.expect("account"));
    }
    for amount in [500, 80, 3] {
        let draft = TransactionDraft {
            id: TransactionId::generate(),
            kind: TransactionKind::Standard,
            value_date: date!(2026 - 03 - 15),
            sealed: None,
            postings: vec![
                Posting::new(&accounts[0], amount),
                Posting::new(&accounts[1], -amount),
            ],
        };
        work.post(draft.balance().expect("balances"))
            .await
            .expect("post");
    }
    work.commit().await.expect("commit");
    user
}

#[tokio::test]
async fn whole_ledgers_pass_and_broken_ones_are_named() {
    let (_container, migrated) = store::testing::database(2).await;
    let validator = as_validator(&migrated).await;
    let nobody = LedgersCheck.run(&validator).await;
    assert!(nobody.passed, "{}", nobody.detail);

    let store = Store::new(pool_as(&migrated, "app_api", 1).await);
    let (ana, luis, eva) = (
        somebody(&store).await,
        somebody(&store).await,
        somebody(&store).await,
    );
    let new = UserId::new(Uuid::now_v7());
    let mut work = store.unit_of_work(new).await.expect("begin");
    work.create_person(&[1; 33]).await.expect("person");
    work.commit().await.expect("commit");
    let whole = LedgersCheck.run(&validator).await;
    assert_eq!((whole.passed, whole.detail.as_str()), (true, "4 whole"));

    // As a damaged copy would be, past every rule of the database.
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "BEGIN; SET LOCAL session_replication_role = replica;
         UPDATE posting SET amount_minor = amount_minor * 2 WHERE user_id = '{ana}' AND sequence = 2;
         DELETE FROM posting WHERE user_id = '{luis}' AND sequence = 3;
         DELETE FROM ledger_transaction WHERE user_id = '{luis}' AND sequence = 3;
         UPDATE ledger_transaction SET hash = sha256('x') WHERE user_id = '{eva}' AND sequence = 1;
         UPDATE person SET ledger_sequence = 1 WHERE user_id = '{new}'; COMMIT"
    )))
    .execute(&migrated)
    .await
    .expect("damage");
    let damaged = LedgersCheck.run(&validator).await;
    assert!(!damaged.passed);
    assert_eq!(
        damaged.detail,
        format!("4 of 4 broken: {ana} at 2, {luis} at 3, {eva} at 1")
    );
}

#[tokio::test]
async fn ledgers_that_cannot_be_read_fail() {
    let (_container, migrated) = store::testing::database(1).await;
    sqlx::query("REVOKE SELECT ON person FROM restore_validator")
        .execute(&migrated)
        .await
        .expect("revoke");
    let outcome = LedgersCheck.run(&as_validator(&migrated).await).await;
    assert!(!outcome.passed, "{}", outcome.detail);
}

#[tokio::test]
async fn schema_version_check_passes_on_migrated_db() {
    let (_container, migrated) = store::testing::database(1).await;
    let outcome = SchemaVersionCheck.run(&as_validator(&migrated).await).await;
    assert!(outcome.passed, "{}", outcome.detail);
    assert_eq!(outcome.name, "schema_version");
}

#[tokio::test]
async fn schema_version_check_fails_behind_the_release() {
    let (_container, migrated) = store::testing::database(2).await;
    sqlx::query(
        "DELETE FROM _sqlx_migrations WHERE version = (SELECT max(version) FROM _sqlx_migrations)",
    )
    .execute(&migrated)
    .await
    .expect("forget the latest migration");
    let outcome = SchemaVersionCheck.run(&as_validator(&migrated).await).await;
    assert!(!outcome.passed);
    assert!(outcome.detail.contains("expected"), "{}", outcome.detail);
}

#[tokio::test]
async fn the_last_marker_is_read_as_restore_validator() {
    let (_container, migrated) = store::testing::database(2).await;
    let pool = as_validator(&migrated).await;
    assert_eq!(
        restore_validator::checks::last_marker(&pool)
            .await
            .expect("read"),
        None
    );

    sqlx::query(
        "INSERT INTO recovery_marker (id, written_at) VALUES (1, '2026-12-01T05:58:30.250Z')",
    )
    .execute(&migrated)
    .await
    .expect("write the marker");
    assert_eq!(
        restore_validator::checks::last_marker(&pool)
            .await
            .expect("read"),
        Some(t0() - secs(90) + SignedDuration::from_millis(250))
    );
}

/// The `sereno` gauges `record` exports, as (name, unit, value), by name.
fn exported_gauges(record: impl FnOnce()) -> Vec<(String, String, f64)> {
    use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData, ScopeMetrics};

    let t = telemetry::init_for_test(telemetry::TelemetryConfig {
        service_name: "restore-validator",
        service_version: "1.2.3",
        environment: telemetry::Environment::Local,
        otlp_endpoint: "http://127.0.0.1:4317".parse().expect("valid url"),
        sentry_dsn: None,
    });
    record();
    t.flush();

    let mut exports = t.metrics.get_finished_metrics().expect("read exports");
    let latest = exports.pop().expect("one export");
    let mut gauges: Vec<(String, String, f64)> = latest
        .scope_metrics()
        .filter(|scope| scope.scope().name() == "sereno")
        .flat_map(ScopeMetrics::metrics)
        .map(|metric| {
            let value = match metric.data() {
                AggregatedMetrics::F64(MetricData::Gauge(g)) => {
                    g.data_points().next().expect("a point").value()
                }
                #[expect(clippy::cast_precision_loss, reason = "0 or 1")]
                AggregatedMetrics::U64(MetricData::Gauge(g)) => {
                    g.data_points().next().expect("a point").value() as f64
                }
                _ => panic!("{} is not a gauge", metric.name()),
            };
            (metric.name().to_owned(), metric.unit().to_owned(), value)
        })
        .collect();
    gauges.sort_by(|a, b| a.0.cmp(&b.0));
    gauges
}

#[tokio::test]
async fn the_outcome_is_exported_as_restore_gauges() {
    let gauges = exported_gauges(|| {
        restore_validator::measure::record(
            Some(&m(secs(90), mins(45))),
            ValidationStatus::Successful,
        );
    });
    assert_eq!(
        gauges,
        [
            ("restore_rpo".to_owned(), "s".to_owned(), 90.0),
            ("restore_rto".to_owned(), "s".to_owned(), 2700.0),
            ("restore_validation_passed".to_owned(), String::new(), 1.0),
        ]
    );
}

#[tokio::test]
async fn a_run_that_measures_nothing_exports_only_a_failed_validation() {
    let gauges =
        exported_gauges(|| restore_validator::measure::record(None, ValidationStatus::Failed));
    assert_eq!(
        gauges,
        [("restore_validation_passed".to_owned(), String::new(), 0.0)]
    );
}
