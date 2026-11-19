use std::{
    io::{Read as _, Write as _},
    net::{TcpListener, TcpStream},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use api::{AppState, router};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use opentelemetry::Value;
use sqlx::postgres::PgPoolOptions;
use telemetry::{Environment, TelemetryConfig};
use tower::ServiceExt as _;

#[expect(clippy::unwrap_used, reason = "fixture built from constants")]
fn config() -> TelemetryConfig {
    TelemetryConfig {
        service_name: "api",
        service_version: env!("CARGO_PKG_VERSION"),
        environment: Environment::Local,
        otlp_endpoint: "http://127.0.0.1:4317".parse().unwrap(),
        sentry_dsn: None,
    }
}

#[tokio::test]
async fn healthz_is_traced_with_route_template() {
    let t = telemetry::init_for_test(config());
    let pool = PgPoolOptions::new().connect_lazy_with(
        store::connect_options("postgres://sereno@127.0.0.1:1/sereno").expect("valid url"),
    );
    let response = router(AppState::new(pool))
        .oneshot(
            Request::get("/healthz")
                .body(Body::empty())
                .expect("valid request"),
        )
        .await
        .expect("router is infallible");
    assert_eq!(response.status(), StatusCode::OK);
    // The server span ends with the response body.
    drop(response);
    t.flush();

    let spans = t.spans.get_finished_spans().expect("read spans");
    assert_eq!(spans.len(), 1, "one span per request: {spans:#?}");
    let span = &spans[0];
    assert_eq!(span.name, "GET /healthz");
    let status = span
        .attributes
        .iter()
        .find(|kv| kv.key.as_str() == "http.response.status_code")
        .map(|kv| kv.value.clone());
    assert_eq!(status, Some(Value::I64(200)));
    // Nothing per span beyond the conventions: no source location, thread,
    // target or busy/idle time.
    let mut keys: Vec<_> = span.attributes.iter().map(|kv| kv.key.as_str()).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "http.request.method",
            "http.response.status_code",
            "http.route",
            "url.scheme"
        ]
    );
}

/// The API starts and serves when the telemetry settings are missing: it says
/// so once on stderr and runs without telemetry. Its database refuses every
/// connection, which `/healthz` never needs.
#[test]
fn api_serves_without_telemetry_config() {
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("free port")
        .port();
    let mut api = Command::new(env!("CARGO_BIN_EXE_api"))
        .env("PORT", port.to_string())
        .env("DATABASE_URL", "postgres://sereno@127.0.0.1:1/sereno")
        .env_remove("SERENO_ENV")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
        .env_remove("TELEMETRY_USER_HASH_KEY_SECRET_ID")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the api");

    let response = healthz(port);
    api.kill().expect("stop the api");
    let mut stderr = String::new();
    api.stderr
        .take()
        .expect("piped stderr")
        .read_to_string(&mut stderr)
        .expect("read stderr");
    api.wait().expect("reap the api");

    assert!(
        response.starts_with("HTTP/1.1 200 OK\r\n"),
        "unexpected response: {response:?}"
    );
    assert_eq!(
        stderr.lines().collect::<Vec<_>>(),
        ["telemetry is off: environment variable SERENO_ENV is not set"]
    );
}

/// `GET /healthz` over TCP, retried while the server is still starting.
fn healthz(port: u16) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match TcpStream::connect(("127.0.0.1", port)) {
            Ok(mut stream) => {
                stream
                    .write_all(
                        b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                    )
                    .expect("send request");
                let mut response = String::new();
                stream.read_to_string(&mut response).expect("read response");
                return response;
            }
            Err(_) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => panic!("the api never listened on {port}: {error}"),
        }
    }
}
