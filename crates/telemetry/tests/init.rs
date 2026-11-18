use std::time::{Duration, Instant};

use opentelemetry::{Key, global, logs::AnyValue};
use opentelemetry_sdk::Resource;
use telemetry::{Environment, TelemetryConfig};

#[expect(clippy::unwrap_used, reason = "fixture built from constants")]
fn config(service_name: &'static str, environment: Environment) -> TelemetryConfig {
    TelemetryConfig {
        service_name,
        service_version: "1.2.3",
        environment,
        otlp_endpoint: "http://127.0.0.1:4317".parse().unwrap(),
        sentry_dsn: None,
    }
}

fn attr(resource: &Resource, key: &'static str) -> String {
    resource
        .get(&Key::from_static_str(key))
        .unwrap_or_else(|| panic!("resource lacks {key}"))
        .to_string()
}

fn assert_service_identity(resource: &Resource) {
    assert_eq!(attr(resource, "service.name"), "api");
    assert_eq!(attr(resource, "service.version"), "1.2.3");
    assert_eq!(attr(resource, "deployment.environment.name"), "staging");
}

#[tokio::test]
async fn resource_carries_service_identity() {
    let t = telemetry::init_for_test(config("api", Environment::Staging));

    tracing::info_span!("probe").in_scope(|| tracing::info!("probe"));
    global::meter("probe")
        .u64_counter("probe")
        .build()
        .add(1, &[]);
    t.flush();

    let spans = t.spans.get_finished_spans().unwrap();
    let names: Vec<_> = spans.iter().map(|span| span.name.as_ref()).collect();
    assert_eq!(names, ["probe"]);

    let logs = t.logs.get_emitted_logs().unwrap();
    let probe = logs
        .iter()
        .find(|log| log.record.body() == Some(&AnyValue::from("probe")))
        .expect("the probe event is exported as a log");
    assert_eq!(
        probe.record.trace_context().map(|cx| cx.span_id),
        Some(spans[0].span_context.span_id()),
    );
    assert_service_identity(&probe.resource);

    let metrics = t.metrics.get_finished_metrics().unwrap();
    assert_service_identity(metrics.last().unwrap().resource());
}

#[tokio::test(flavor = "multi_thread")]
async fn init_with_unreachable_collector_never_blocks() {
    let _g = telemetry::init(TelemetryConfig {
        otlp_endpoint: "http://127.0.0.1:9".parse().unwrap(),
        ..config("api", Environment::Local)
    })
    .unwrap();

    let start = Instant::now();
    for _ in 0..10_000 {
        tracing::info_span!("hot").in_scope(|| tracing::info!("x"));
    }
    assert!(start.elapsed() < Duration::from_millis(500));
}

#[test]
fn temporal_sdk_spans_stay_out_of_traces_and_its_events_reach_logs() {
    let t = telemetry::init_for_test(config("worker", Environment::Local));

    tracing::info_span!(target: "temporalio_sdk::workflow_future", "RunWorkflow").in_scope(|| {
        tracing::warn!(target: "temporalio_sdk_core::worker", "sdk warning");
    });
    tracing::info_span!("probe").in_scope(|| {});
    t.flush();

    let spans = t.spans.get_finished_spans().unwrap();
    let names: Vec<_> = spans.iter().map(|span| span.name.as_ref()).collect();
    assert_eq!(names, ["probe"]);
    let logs = t.logs.get_emitted_logs().unwrap();
    assert!(
        logs.iter()
            .any(|log| log.record.body() == Some(&AnyValue::from("sdk warning"))),
        "{logs:#?}"
    );
}
