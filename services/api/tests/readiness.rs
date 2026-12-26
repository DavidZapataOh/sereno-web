//! Postgres runs in a container (`store::testing`): needs a Docker daemon.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use api::{AppState, router};
use axum::{
    body::Body,
    http::{Request, Response, StatusCode},
};
use http_body_util::BodyExt as _;
use sqlx::{PgPool, postgres::PgPoolOptions};
use tower::ServiceExt as _;
use tracing::{
    Event, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{Layer, layer::Context, layer::SubscriberExt as _, registry::Registry};

async fn get(pool: PgPool, uri: &str) -> Response<Body> {
    router(AppState::new(pool))
        .oneshot(
            Request::get(uri)
                .body(Body::empty())
                .expect("valid request"),
        )
        .await
        .expect("router is infallible")
}

async fn json(response: Response<Body>) -> serde_json::Value {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body is readable")
        .to_bytes();
    serde_json::from_slice(&bytes).expect("body is json")
}

#[tokio::test]
async fn readyz_ok_when_db_reachable() {
    let (_container, pool) = store::testing::database(1).await;
    let response = get(pool, "/readyz").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json(response).await, serde_json::json!({"db": "ok"}));
}

#[tokio::test]
async fn readyz_503_names_db_when_pool_closed() {
    let (_container, pool) = store::testing::database(1).await;
    pool.close().await;
    let response = get(pool, "/readyz").await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(json(response).await["db"], "unavailable");
}

/// A server that accepts connections and never answers, like a database
/// that hangs: the probe gives up after a second instead of waiting on it.
#[tokio::test]
async fn readyz_503_within_a_second_when_db_hangs() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("address").port();
    let hold = tokio::spawn(async move {
        let mut open = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            open.push(socket);
        }
    });
    let pool = PgPoolOptions::new().connect_lazy_with(
        store::connect_options(&format!("postgres://sereno@127.0.0.1:{port}/sereno"))
            .expect("valid url"),
    );

    let start = Instant::now();
    let response = get(pool, "/readyz").await;
    let elapsed = start.elapsed();
    hold.abort();

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(json(response).await["db"], "unavailable");
    assert!(
        (Duration::from_secs(1)..Duration::from_secs(3)).contains(&elapsed),
        "{elapsed:?}"
    );
}

/// A database whose connections take longer to open than the probe waits, as
/// on RDS under load. The probe gives up; the connection it started must not,
/// or a pool short of connections under traffic never fills.
#[tokio::test]
async fn a_probe_that_gives_up_leaves_its_connection_to_the_pool() {
    let (_container, migrated) = store::testing::database(1).await;
    let options = (*migrated.connect_options()).clone();
    let upstream = (options.get_host().to_owned(), options.get_port());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("address").port();
    let proxy = tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            let upstream = upstream.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(1500)).await;
                let mut server = tokio::net::TcpStream::connect(upstream)
                    .await
                    .expect("reach postgres");
                let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
            });
        }
    });
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_lazy_with(options.host("127.0.0.1").port(port));

    let first = get(pool.clone(), "/readyz").await;
    assert_eq!(first.status(), StatusCode::SERVICE_UNAVAILABLE);
    let second = get(pool, "/readyz").await;
    proxy.abort();
    assert_eq!(second.status(), StatusCode::OK);
}

/// Without a database to point at there is nothing to be ready for: the API
/// names the missing setting and exits.
#[test]
fn api_exits_naming_the_missing_database_setting() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_api"))
        .env("PORT", "0")
        .env_remove("DATABASE_URL")
        .env("DATABASE_HOST", "localhost")
        .env("DATABASE_PORT", "5432")
        .env("DATABASE_NAME", "sereno")
        .env_remove("DATABASE_USER")
        .env_remove("SERENO_ENV")
        .output()
        .expect("run the api");
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).expect("utf-8 stderr");
    assert!(
        stderr
            .lines()
            .any(|line| line == "database: environment variable DATABASE_USER is not set"),
        "{stderr}"
    );
}

/// Every event, as its sorted `field=value` pairs.
#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<Vec<String>>>>);

struct Fields(Vec<String>);

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.push(format!("{}={value}", field.name()));
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.push(format!("{}={value:?}", field.name()));
    }
}

impl<S: Subscriber> Layer<S> for Events {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut fields = Fields(Vec::new());
        event.record(&mut fields);
        fields.0.sort();
        self.0.lock().expect("unpoisoned").push(fields.0);
    }
}

fn capture() -> (Events, tracing::subscriber::DefaultGuard) {
    let events = Events::default();
    let guard = tracing::subscriber::set_default(Registry::default().with(events.clone()));
    (events, guard)
}

/// A failed probe says why in one word, at most once every 30 s, and never
/// carries the driver's error text. A refused connection is retried until
/// the probe's deadline, so it reads as a timeout.
#[tokio::test(flavor = "current_thread")]
async fn readiness_failures_are_logged_by_kind_at_most_every_30_seconds() {
    let (events, _guard) = capture();
    let pool = PgPoolOptions::new().connect_lazy_with(
        store::connect_options("postgres://sereno@127.0.0.1:1/sereno").expect("valid url"),
    );
    let app = router(AppState::new(pool));
    for _ in 0..3 {
        let response = app
            .clone()
            .oneshot(
                Request::get("/readyz")
                    .body(Body::empty())
                    .expect("valid request"),
            )
            .await
            .expect("router is infallible");
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }
    let failures: Vec<_> = events
        .0
        .lock()
        .expect("unpoisoned")
        .iter()
        .filter(|fields| fields.iter().any(|f| f.starts_with("failure=")))
        .cloned()
        .collect();
    assert_eq!(
        failures,
        [vec![
            "failure=timeout".to_owned(),
            "message=the database is not ready".to_owned()
        ]]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_rejected_sign_in_is_logged_as_auth() {
    let (_container, migrated) = store::testing::database(1).await;
    let (events, _guard) = capture();
    let pool = PgPoolOptions::new()
        .connect_lazy_with((*migrated.connect_options()).clone().password("wrong"));
    assert_eq!(
        get(pool, "/readyz").await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    let events = events.0.lock().expect("unpoisoned");
    let failures: Vec<_> = events
        .iter()
        .filter(|fields| fields.iter().any(|f| f.starts_with("failure=")))
        .collect();
    assert_eq!(
        failures,
        [&vec![
            "failure=auth".to_owned(),
            "message=the database is not ready".to_owned()
        ]]
    );
    // Postgres's own message names the user it rejected.
    assert!(
        events
            .iter()
            .flatten()
            .all(|field| !field.contains("sereno")),
        "{events:?}"
    );
}
