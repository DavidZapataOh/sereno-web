//! Cost of telemetry on one request: the same router served without telemetry
//! (`bare`) and with the production pipeline installed (`instrumented`), its
//! batch exporters aimed at an unreachable Collector so the queues fill and
//! drop, the worst case they meet in production.
//!
//! Each is measured in memory (`oneshot`, the router alone) and over a
//! keep-alive TCP connection on loopback (`loopback`, the server as a client
//! reaches it, minus the network and the reverse proxy).

use std::{
    io::{Read as _, Write as _},
    net::TcpStream,
};

use api::{AppState, router};
use axum::{Router, body::Body, http::Request};
use criterion::{Criterion, criterion_group, criterion_main};
use http_body_util::BodyExt as _;
use sqlx::postgres::PgPoolOptions;
use telemetry::{Environment, TelemetryConfig};
use tokio::{net::TcpListener, runtime::Runtime};
use tower::ServiceExt as _;

/// TEST-NET-1 (RFC 5737): never routed, so every export waits out its timeout.
const UNREACHABLE_COLLECTOR: &str = "http://192.0.2.1:4317";

async fn healthz(router: Router) {
    let response = router
        .oneshot(
            Request::get("/healthz")
                .body(Body::empty())
                .expect("valid request"),
        )
        .await
        .expect("router is infallible");
    // The server span ends with the body, as it does for a real client.
    response.into_body().collect().await.expect("readable body");
}

const REQUEST: &[u8] = b"GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n";

/// One request on a kept-alive connection; `/healthz` always answers with the body `ok`.
fn healthz_over_tcp(stream: &mut TcpStream, buffer: &mut [u8]) {
    stream.write_all(REQUEST).expect("send request");
    let mut read = 0;
    while !buffer[..read].ends_with(b"\r\n\r\nok") {
        let n = stream.read(&mut buffer[read..]).expect("read response");
        assert!(n > 0, "connection closed");
        read += n;
    }
}

fn telemetry_overhead(c: &mut Criterion) {
    let runtime = Runtime::new().expect("tokio runtime");
    // `/healthz` never touches the database, so the pool never connects.
    let pool = {
        let _runtime = runtime.enter();
        PgPoolOptions::new().connect_lazy_with(
            store::connect_options("postgres://sereno@127.0.0.1:1/sereno").expect("valid url"),
        )
    };
    let router = router(AppState::new(pool));
    let listener = runtime
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .expect("bind loopback");
    let address = listener.local_addr().expect("local address");
    runtime.spawn(axum::serve(listener, router.clone()).into_future());
    let mut stream = TcpStream::connect(address).expect("connect");
    stream.set_nodelay(true).expect("nodelay");
    let mut buffer = [0; 512];

    let mut group = c.benchmark_group("telemetry_overhead");
    group.bench_function("bare/oneshot", |b| {
        b.to_async(&runtime).iter(|| healthz(router.clone()));
    });
    group.bench_function("bare/loopback", |b| {
        b.iter(|| healthz_over_tcp(&mut stream, &mut buffer));
    });

    let config = TelemetryConfig {
        service_name: "api",
        service_version: env!("CARGO_PKG_VERSION"),
        environment: Environment::Prod,
        otlp_endpoint: UNREACHABLE_COLLECTOR.parse().expect("valid URL"),
        sentry_dsn: None,
    };
    // The exporters are built on the runtime, as in `main`.
    let guard = runtime
        .block_on(async { telemetry::init(config) })
        .expect("telemetry");
    group.bench_function("instrumented/oneshot", |b| {
        b.to_async(&runtime).iter(|| healthz(router.clone()));
    });
    group.bench_function("instrumented/loopback", |b| {
        b.iter(|| healthz_over_tcp(&mut stream, &mut buffer));
    });
    group.finish();

    // Shutting down against a Collector that never answers only waits out the timeouts.
    std::mem::forget(guard);
}

criterion_group!(benches, telemetry_overhead);
criterion_main!(benches);
