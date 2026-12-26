//! Postgres runs in a container: needs a Docker daemon.

use opentelemetry::{
    Value,
    trace::{SpanKind, Status, TraceContextExt as _},
};
use opentelemetry_sdk::trace::SpanData;
use sqlx::{PgPool, postgres::PgPoolOptions};
use telemetry::{
    Environment, TelemetryConfig,
    db::{self, DbErrorKind, SafeDbError},
};
use testcontainers::{ContainerAsync, ImageExt as _, runners::AsyncRunner as _};
use testcontainers_modules::postgres::Postgres;
use tracing::Instrument as _;
use tracing_opentelemetry::OpenTelemetrySpanExt as _;

/// The image the local stack builds on (`infra/local/postgres/Dockerfile`).
const POSTGRES_TAG: &str =
    "18@sha256:2ea8630df176ad090ec92136dee850397c5af8781e4bcf2e4162593691c61bbc";
const PHONE: &str = "3001234567";

#[expect(clippy::unwrap_used, reason = "fixture built from constants")]
fn config() -> TelemetryConfig {
    TelemetryConfig {
        service_name: "worker",
        service_version: "1.2.3",
        environment: Environment::Local,
        otlp_endpoint: "http://127.0.0.1:4317".parse().unwrap(),
        sentry_dsn: None,
    }
}

/// Starts Postgres with a table whose `phone` column is unique.
async fn postgres() -> (ContainerAsync<Postgres>, PgPool) {
    let container = Postgres::default()
        .with_tag(POSTGRES_TAG)
        .start()
        .await
        .expect("start postgres");
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        container.get_host().await.expect("host"),
        container.get_host_port_ipv4(5432).await.expect("port"),
    );
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .expect("connect");
    sqlx::query("CREATE TABLE t (phone text CONSTRAINT t_phone_key UNIQUE)")
        .execute(&pool)
        .await
        .expect("create table");
    (container, pool)
}

async fn insert_phone(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO t (phone) VALUES ($1)")
        .bind(PHONE)
        .execute(pool)
        .await
        .map(drop)
}

/// The first violation of `t_phone_key`, whose message and detail name the phone.
async fn unique_violation(pool: &PgPool) -> sqlx::Error {
    insert_phone(pool).await.expect("first insert");
    insert_phone(pool).await.expect_err("duplicate phone")
}

fn attr(span: &SpanData, key: &str) -> Option<Value> {
    span.attributes
        .iter()
        .find(|kv| kv.key.as_str() == key)
        .map(|kv| kv.value.clone())
}

fn str_attr(span: &SpanData, key: &str) -> Value {
    attr(span, key).unwrap_or_else(|| panic!("{key} missing in {:#?}", span.attributes))
}

fn span_named<'a>(spans: &'a [SpanData], name: &str) -> &'a SpanData {
    spans
        .iter()
        .find(|span| span.name == name)
        .unwrap_or_else(|| panic!("no span {name} in {spans:#?}"))
}

#[tokio::test]
async fn unique_violation_exposes_only_sqlstate_and_constraint() {
    let (_container, pool) = postgres().await;
    let err = unique_violation(&pool).await;
    // The raw error carries the value; that is what must not leak.
    assert!(
        format!("{err:?}").contains(PHONE),
        "fixture must put the phone in the raw error: {err:?}"
    );

    let safe = SafeDbError::from(&err);

    assert_eq!(safe.kind, DbErrorKind::Database);
    assert_eq!(safe.sqlstate.as_deref(), Some("23505"));
    assert_eq!(safe.constraint.as_deref(), Some("t_phone_key"));
    assert_eq!(
        safe.to_string(),
        "database error sqlstate=23505 constraint=t_phone_key"
    );
    assert!(!format!("{safe:?}").contains(PHONE));
}

#[tokio::test]
async fn client_errors_keep_only_their_kind() {
    let (_container, pool) = postgres().await;
    let err = sqlx::query("SELECT phone FROM t")
        .fetch_one(&pool)
        .await
        .expect_err("empty table");

    let safe = SafeDbError::from(&err);

    assert_eq!(safe.kind, DbErrorKind::RowNotFound);
    assert_eq!(safe.sqlstate, None);
    assert_eq!(safe.constraint, None);
    assert_eq!(safe.to_string(), "database error kind=row_not_found");
}

#[tokio::test]
async fn db_span_follows_semconv_and_nests_under_request() {
    let t = telemetry::init_for_test(config());
    let (_container, pool) = postgres().await;
    let outer = tracing::info_span!("request");

    async {
        sqlx::query("SELECT phone FROM t")
            .fetch_all(&pool)
            .instrument(db::span("SELECT", "t"))
            .await
            .expect("select");
    }
    .instrument(outer.clone())
    .await;
    let outer_id = outer.context().span().span_context().span_id();
    drop(outer);
    t.flush();

    let spans = t.spans.get_finished_spans().expect("read spans");
    let span = span_named(&spans, "SELECT t");
    assert_eq!(span.span_kind, SpanKind::Client);
    assert_eq!(span.parent_span_id, outer_id);
    assert_eq!(span.status, Status::Unset);
    assert_eq!(str_attr(span, "db.system.name"), "postgresql".into());
    assert_eq!(str_attr(span, "db.operation.name"), "SELECT".into());
    assert_eq!(str_attr(span, "db.collection.name"), "t".into());
    assert_eq!(str_attr(span, "db.query.summary"), "SELECT t".into());
    assert_eq!(attr(span, "db.response.status_code"), None);
    assert_eq!(attr(span, "error.type"), None);
    assert!(
        span.attributes
            .iter()
            .all(|kv| !kv.key.as_str().starts_with("db.query.parameter")
                && kv.key.as_str() != "db.query.text"),
        "no query text or parameters: {:#?}",
        span.attributes
    );
}

#[tokio::test]
async fn record_error_marks_span_with_sqlstate_only() {
    let t = telemetry::init_for_test(config());
    let (_container, pool) = postgres().await;
    insert_phone(&pool).await.expect("first insert");

    let span = db::span("INSERT", "t");
    let err = insert_phone(&pool)
        .instrument(span.clone())
        .await
        .expect_err("duplicate phone");
    db::record_error(&span, &err);
    drop(span);
    t.flush();

    let spans = t.spans.get_finished_spans().expect("read spans");
    let span = span_named(&spans, "INSERT t");
    assert_eq!(str_attr(span, "db.response.status_code"), "23505".into());
    assert_eq!(str_attr(span, "error.type"), "23505".into());
    assert_eq!(span.status, Status::error(""));
    let exported = format!("{:?} {:?}", span.attributes, span.events);
    assert!(!exported.contains(PHONE), "phone leaked: {exported}");
    assert!(
        !exported.contains("duplicate key"),
        "message leaked: {exported}"
    );
}

#[test]
fn record_error_without_sqlstate_uses_client_kind() {
    let t = telemetry::init_for_test(config());

    let span = db::span("SELECT", "t");
    db::record_error(&span, &sqlx::Error::PoolTimedOut);
    drop(span);
    t.flush();

    let spans = t.spans.get_finished_spans().expect("read spans");
    let span = span_named(&spans, "SELECT t");
    assert_eq!(str_attr(span, "error.type"), "pool_timed_out".into());
    assert_eq!(attr(span, "db.response.status_code"), None);
    assert_eq!(span.status, Status::error(""));
}

#[tokio::test]
async fn sqlx_statement_logs_never_reach_telemetry() {
    let t = telemetry::init_for_test(config());
    let (_container, pool) = postgres().await;

    // Longer than sqlx's default slow-statement threshold (1 s), which logs the SQL at WARN.
    sqlx::query("SELECT pg_sleep(1.1) AS sql_text_marker")
        .execute(&pool)
        .instrument(db::span("SELECT", "pg_sleep"))
        .await
        .expect("slow select");
    t.flush();

    let spans = t.spans.get_finished_spans().expect("read spans");
    let span = span_named(&spans, "SELECT pg_sleep");
    assert!(
        span.events.is_empty(),
        "sqlx events on the span: {:#?}",
        span.events
    );
    let logs = format!("{:?}", t.logs.get_emitted_logs().expect("read logs"));
    assert!(
        !logs.contains("sql_text_marker"),
        "SQL text in logs: {logs}"
    );
}
