//! Postgres runs in a container (`store::testing`): needs a Docker daemon.

use std::sync::{Arc, Mutex};

use store::testing::{Container, database};
use testcontainers::core::ExecCommand;
use tracing::{Event, Subscriber};
use tracing_subscriber::{Layer, layer::Context, layer::SubscriberExt as _, registry::Registry};

const USER: &str = "01934f5e-0000-7000-8000-000000000001";

#[tokio::test]
async fn cost_counter_is_partitioned_daily_with_seven_day_retention() {
    let (_container, pool) = database(2).await;

    let config: (String, i32, String, bool, bool) = sqlx::query_as(
        "SELECT partition_interval, premake, retention, retention_keep_table, infinite_time_partitions \
         FROM partman.part_config WHERE parent_table = 'public.cost_counter'",
    )
    .fetch_one(&pool)
    .await
    .expect("cost_counter is managed by pg_partman");
    assert_eq!(config, ("1 day".into(), 3, "7 days".into(), false, true));

    // Today, three days ahead (premake) and three behind, plus the default partition.
    let partitions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_inherits WHERE inhparent = 'cost_counter'::regclass",
    )
    .fetch_one(&pool)
    .await
    .expect("count partitions");
    assert_eq!(partitions, 8);
}

#[tokio::test]
async fn partition_maintenance_runs_hourly_from_pg_cron() {
    let (_container, pool) = database(2).await;

    let job: (String, String, String) = sqlx::query_as(
        "SELECT schedule, command, database FROM cron.job WHERE jobname = 'partman-maintenance'",
    )
    .fetch_one(&pool)
    .await
    .expect("maintenance job");
    assert_eq!(
        job,
        (
            "@hourly".into(),
            "CALL partman.run_maintenance_proc()".into(),
            "sereno".into()
        )
    );
}

#[tokio::test]
async fn app_roles_reserve_but_cannot_delete() {
    let (_container, pool) = database(2).await;

    for (role, set_role) in [
        ("app_api", "SET LOCAL ROLE app_api"),
        ("app_worker", "SET LOCAL ROLE app_worker"),
    ] {
        let mut tx = pool.begin().await.expect("begin");
        sqlx::query(set_role)
            .execute(&mut *tx)
            .await
            .expect("set role");
        let units: i64 = sqlx::query_scalar(
            "INSERT INTO cost_counter (user_id, kind, day, units) VALUES ($1::uuid, 'ai', current_date, 1) \
             ON CONFLICT (user_id, kind, day) DO UPDATE SET units = cost_counter.units + EXCLUDED.units \
             RETURNING units",
        )
        .bind(USER)
        .fetch_one(&mut *tx)
        .await
        .unwrap_or_else(|err| panic!("{role} reserves: {err}"));
        assert_eq!(units, 1);
        let delete = sqlx::query("DELETE FROM cost_counter")
            .execute(&mut *tx)
            .await
            .expect_err("no DELETE grant");
        assert_eq!(
            delete
                .as_database_error()
                .and_then(sqlx::error::DatabaseError::code)
                .as_deref(),
            Some("42501"),
            "{role}"
        );
    }
}

#[tokio::test]
async fn down_migration_removes_the_table_and_its_maintenance() {
    let (_container, pool) = database(2).await;

    store::MIGRATOR.undo(&pool, 0).await.expect("undo");

    let left: (Option<String>, Option<String>, i64, i64) = sqlx::query_as(
        "SELECT to_regclass('public.cost_counter')::text, \
                to_regclass('partman.template_public_cost_counter')::text, \
                (SELECT count(*) FROM partman.part_config WHERE parent_table = 'public.cost_counter'), \
                (SELECT count(*) FROM cron.job WHERE jobname = 'partman-maintenance')",
    )
    .fetch_one(&pool)
    .await
    .expect("inspect");
    assert_eq!(left, (None, None, 0, 0));

    store::MIGRATOR
        .run(&pool)
        .await
        .expect("migrations re-apply");
}

/// The schema as `pg_dump` writes it, without the random key it puts around
/// the dump.
async fn schema(container: &Container) -> String {
    let mut dump = container
        .exec(ExecCommand::new([
            "pg_dump",
            "--schema-only",
            "--username=sereno",
            "sereno",
        ]))
        .await
        .expect("run pg_dump");
    let dump = dump.stdout_to_vec().await.expect("read the dump");
    String::from_utf8(dump)
        .expect("UTF-8")
        .lines()
        .filter(|line| !line.starts_with("\\restrict") && !line.starts_with("\\unrestrict"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn undoing_and_repeating_the_core_schema_changes_nothing() {
    let (container, pool) = database(1).await;
    let before = schema(&container).await;
    assert!(before.contains("CREATE TABLE public.account"));

    store::MIGRATOR.undo(&pool, 2).await.expect("undo");
    assert!(
        !schema(&container)
            .await
            .contains("CREATE TABLE public.account")
    );
    store::MIGRATOR.run(&pool).await.expect("migrate again");

    assert_eq!(schema(&container).await, before);
}

/// Records the target of every event.
#[derive(Clone, Default)]
struct Targets(Arc<Mutex<Vec<String>>>);

impl<S: Subscriber> Layer<S> for Targets {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        self.0
            .lock()
            .expect("not poisoned")
            .push(event.metadata().target().to_owned());
    }
}

#[tokio::test]
async fn connections_never_log_statements() {
    let (_container, pool) = database(2).await;
    let targets = Targets::default();
    let _subscriber = tracing::subscriber::set_default(Registry::default().with(targets.clone()));

    sqlx::query("SELECT pg_sleep(1.1)")
        .execute(&pool)
        .await
        .expect("query");

    let targets = targets.0.lock().expect("not poisoned");
    assert!(
        !targets.iter().any(|target| target == "sqlx::query"),
        "{targets:?}"
    );
}
