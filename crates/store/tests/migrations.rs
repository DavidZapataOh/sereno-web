//! Postgres runs in a container built from the local stack's image
//! (`infra/local/postgres/Dockerfile`, `pg_partman` and a preloaded `pg_cron`):
//! needs a Docker daemon.

use std::sync::{Arc, Mutex};

use sqlx::{PgPool, postgres::PgPoolOptions};
use testcontainers::{
    ContainerAsync, GenericBuildableImage, ImageExt as _,
    runners::{AsyncBuilder as _, AsyncRunner as _},
};
use testcontainers_modules::postgres::Postgres;
use tracing::{Event, Subscriber};
use tracing_subscriber::{Layer, layer::Context, layer::SubscriberExt as _, registry::Registry};

/// The image `compose.yaml` builds; its base is pinned by digest in the Dockerfile.
const IMAGE: &str = "sereno-postgres";
const TAG: &str = "local";
const DOCKERFILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../infra/local/postgres/Dockerfile"
);
const USER: &str = "01934f5e-0000-7000-8000-000000000001";

/// Postgres configured like RDS (the compose service's flags), migrated.
async fn database() -> (ContainerAsync<Postgres>, PgPool) {
    // Test processes build the image concurrently and all but one can lose
    // the race to tag it; a retry finds every layer cached. The built image is
    // started through the Postgres module, which knows when it is ready.
    for attempt in 1..=3 {
        let built = GenericBuildableImage::new(IMAGE, TAG)
            .with_dockerfile(DOCKERFILE)
            .build_image()
            .await;
        match built {
            Ok(_) => break,
            Err(_) if attempt < 3 => {}
            Err(err) => panic!("build the local Postgres image: {err}"),
        }
    }
    let container = Postgres::default()
        .with_db_name("sereno")
        .with_user("sereno")
        .with_password("sereno")
        .with_name(IMAGE)
        .with_tag(TAG)
        .with_cmd([
            "-c",
            "fsync=off",
            "-c",
            "shared_preload_libraries=pg_cron,pg_stat_statements",
            "-c",
            "cron.database_name=sereno",
        ])
        .start()
        .await
        .expect("start postgres");
    let url = format!(
        "postgres://sereno:sereno@{}:{}/sereno",
        container.get_host().await.expect("host"),
        container.get_host_port_ipv4(5432).await.expect("port"),
    );
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(store::connect_options(&url).expect("valid url"))
        .await
        .expect("connect");
    store::MIGRATOR.run(&pool).await.expect("migrate");
    (container, pool)
}

#[tokio::test]
async fn cost_counter_is_partitioned_daily_with_seven_day_retention() {
    let (_container, pool) = database().await;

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
    let (_container, pool) = database().await;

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
    let (_container, pool) = database().await;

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
    let (_container, pool) = database().await;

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
    let (_container, pool) = database().await;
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
