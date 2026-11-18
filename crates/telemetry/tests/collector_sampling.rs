//! Tail sampling keeps every error and slow trace and a share of the rest,
//! while span metrics count every server span before sampling. Needs a
//! Docker daemon.

mod collector;

use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, SystemTime},
};

use collector::{Collector, Signal, attribute_values, visit};
use opentelemetry::{
    KeyValue, global,
    trace::{Span as _, SpanKind, Status, Tracer as _},
};
use serde_json::Value;

const CALLS: &str = "traces.span.metrics.calls";
const DURATION: &str = "traces.span.metrics.duration";

/// One fast successful request, one failed and one slow (300 ms against a
/// 200 ms threshold), each its own trace, plus an internal span that span
/// metrics must leave out.
async fn send_traces(collector: &Collector) {
    let guard = telemetry::init(collector.telemetry_config().await).expect("install telemetry");
    let tracer = global::tracer("collector-test");
    let start = SystemTime::now();
    let requests = [
        ("ok-fast", "/fast", 200, 5),
        ("error-trace", "/error", 500, 5),
        ("slow-trace", "/slow", 200, 300),
    ];
    for (name, route, status, millis) in requests {
        let mut span = tracer
            .span_builder(name)
            .with_kind(SpanKind::Server)
            .with_start_time(start)
            .with_attributes([
                KeyValue::new("http.route", route),
                KeyValue::new("http.response.status_code", i64::from(status)),
            ])
            .start(&tracer);
        if status >= 500 {
            span.set_status(Status::error("Internal Server Error"));
        }
        span.end_with_timestamp(start + Duration::from_millis(millis));
    }
    tracer
        .span_builder("internal-step")
        .with_kind(SpanKind::Internal)
        .with_attributes([KeyValue::new("http.route", "/internal")])
        .start(&tracer)
        .end();
    tokio::task::spawn_blocking(move || drop(guard))
        .await
        .expect("flush telemetry");
}

fn exported_span_names(traces: &[Value]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for value in traces {
        visit(value, &mut |object| {
            if object.contains_key("spanId") {
                names.extend(object["name"].as_str().map(str::to_owned));
            }
        });
    }
    names
}

#[tokio::test(flavor = "multi_thread")]
async fn sampler_keeps_errors_and_slow_traces_at_zero_percent() {
    let collector = Collector::start("0", "200").await;
    send_traces(&collector).await;

    collector
        .wait_for(Signal::Traces, |traces| {
            exported_span_names(traces).len() >= 2
        })
        .await;
    // Every trace arrived in the same batch, so all four decisions are in by
    // now; give a late one a few more ticks of the decision timer.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        exported_span_names(&collector.exported(Signal::Traces).await),
        BTreeSet::from(["error-trace".to_owned(), "slow-trace".to_owned()]),
    );
}

/// A data point's attributes, and the exported data point.
type DataPoint<'a> = (BTreeMap<String, String>, &'a serde_json::Map<String, Value>);

/// Each data point of `metric`.
fn data_points<'a>(metrics: &'a [Value], metric: &str) -> Vec<DataPoint<'a>> {
    let mut points = Vec::new();
    for value in metrics {
        visit(value, &mut |object| {
            if object.get("name").and_then(Value::as_str) != Some(metric) {
                return;
            }
            for kind in ["sum", "histogram"] {
                let Some(found) = object
                    .get(kind)
                    .and_then(|data| data["dataPoints"].as_array())
                else {
                    continue;
                };
                for point in found {
                    let attributes = point["attributes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|attribute| {
                            let value = &attribute["value"];
                            let text = value["stringValue"]
                                .as_str()
                                .map_or_else(|| value.to_string(), str::to_owned);
                            (attribute["key"].as_str().expect("key").to_owned(), text)
                        })
                        .collect();
                    points.push((attributes, point.as_object().expect("data point")));
                }
            }
        });
    }
    points
}

fn calls_by_route(metrics: &[Value]) -> BTreeMap<String, u64> {
    let mut calls = BTreeMap::new();
    for (attributes, point) in data_points(metrics, CALLS) {
        let count = point["asInt"]
            .as_str()
            .and_then(|n| n.parse().ok())
            .expect("integer count");
        let route = attributes.get("http.route").cloned().unwrap_or_default();
        // Cumulative sums: the latest export carries the total.
        calls
            .entry(route)
            .and_modify(|total: &mut u64| *total = (*total).max(count))
            .or_insert(count);
    }
    calls
}

#[tokio::test(flavor = "multi_thread")]
async fn spanmetrics_count_unsampled_traces() {
    let collector = Collector::start("0", "2000").await;
    send_traces(&collector).await;

    let expected = BTreeMap::from([
        ("/error".to_owned(), 1),
        ("/fast".to_owned(), 1),
        ("/slow".to_owned(), 1),
    ]);
    let metrics = collector
        .wait_for(Signal::Metrics, |metrics| {
            calls_by_route(metrics) == expected
        })
        .await;

    // The series budget: route and status class on server spans only.
    let dimensions: BTreeSet<String> = data_points(&metrics, CALLS)
        .into_iter()
        .flat_map(|(attributes, _)| attributes.into_keys())
        .collect();
    assert_eq!(
        dimensions,
        [
            "http.route",
            "sereno.status_class",
            "service.name",
            "span.kind",
            "status.code"
        ]
        .map(str::to_owned)
        .into(),
    );
    let classes: BTreeSet<(String, String)> = data_points(&metrics, CALLS)
        .into_iter()
        .map(|(attributes, _)| {
            (
                attributes["http.route"].clone(),
                attributes["sereno.status_class"].clone(),
            )
        })
        .collect();
    assert_eq!(
        classes,
        [("/error", "5xx"), ("/fast", "2xx"), ("/slow", "2xx")]
            .map(|(route, class)| (route.to_owned(), class.to_owned()))
            .into(),
    );
    for (_, point) in data_points(&metrics, DURATION) {
        let bounds: Vec<f64> = point["explicitBounds"]
            .as_array()
            .expect("explicit bounds")
            .iter()
            .map(|bound| bound.as_f64().expect("number"))
            .collect();
        assert_eq!(
            bounds,
            [0.1, 0.5, 1.0, 2.0, 5.0],
            "buckets are the latency thresholds, in seconds"
        );
    }
    let environments: BTreeSet<&str> = attribute_values(&metrics, "deployment.environment.name")
        .into_iter()
        .filter_map(|value| value["stringValue"].as_str())
        .collect();
    assert_eq!(
        environments,
        BTreeSet::from(["local"]),
        "SERENO_ENV on every resource"
    );
}
