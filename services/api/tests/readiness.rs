//! Postgres runs in a container (`store::testing`): needs a Docker daemon.

use std::time::{Duration, Instant};

use api::{AppState, router};
use axum::{
    body::Body,
    http::{Request, Response, StatusCode},
};
use http_body_util::BodyExt as _;
use sqlx::{PgPool, postgres::PgPoolOptions};
use tower::ServiceExt as _;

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
        (Duration::from_secs(1)..Duration::from_secs(2)).contains(&elapsed),
        "{elapsed:?}"
    );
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
