//! Tail sampling keeps every error and slow trace and a share of the rest,
//! while span metrics count every server span before sampling; the metrics
//! stay within the series budget, and every resource says its environment.
//! Needs a Docker daemon.

mod collector;

use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, SystemTime},
};

use collector::{BEARER_TOKEN, Collector, Signal, attribute_values, visit};
use opentelemetry::{
    KeyValue, global,
    trace::{Span as _, SpanKind, Status, Tracer as _},
};
use serde_json::Value;

const CALLS: &str = "traces.span.metrics.calls";
const DURATION: &str = "traces.span.metrics.duration";
const CADDY_REQUESTS: &str = "caddy_http_request_duration_seconds_count";
const OVERFLOW: &str = "otel.metric.overflow";
/// `aggregation_cardinality_limit` of `span_metrics`.
const SPAN_METRICS_LIMIT: usize = 150;

/// One fast successful request, one failed, one that failed before it had a
/// status code (a handler panic or a dropped connection) and one slow (300 ms
/// against a 200 ms threshold), each its own trace, plus an internal span that
/// span metrics must leave out.
async fn send_traces(collector: &Collector) {
    let guard = telemetry::init(collector.telemetry_config().await).expect("install telemetry");
    let tracer = global::tracer("collector-test");
    let start = SystemTime::now();
    let requests = [
        ("ok-fast", "/fast", Some(200), false, 5),
        ("error-trace", "/error", Some(500), true, 5),
        ("aborted-trace", "/aborted", None, true, 5),
        ("slow-trace", "/slow", Some(200), false, 300),
    ];
    for (name, route, status, failed, millis) in requests {
        let mut attributes = vec![KeyValue::new("http.route", route)];
        attributes
            .extend(status.map(|code| KeyValue::new("http.response.status_code", i64::from(code))));
        let mut span = tracer
            .span_builder(name)
            .with_kind(SpanKind::Server)
            .with_start_time(start)
            .with_attributes(attributes)
            .start(&tracer);
        if failed {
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
            exported_span_names(traces).len() >= 3
        })
        .await;
    // Every trace arrived in the same batch, so all five decisions are in by
    // now; give a late one a few more ticks of the decision timer.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        exported_span_names(&collector.exported(Signal::Traces).await),
        BTreeSet::from(["aborted-trace", "error-trace", "slow-trace"].map(str::to_owned)),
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
                            let text = value["stringValue"].as_str().map_or_else(
                                || match value["boolValue"].as_bool() {
                                    Some(flag) => flag.to_string(),
                                    None => value.to_string(),
                                },
                                str::to_owned,
                            );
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
        ("/aborted".to_owned(), 1),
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
                attributes
                    .get("sereno.status_class")
                    .cloned()
                    .unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        classes,
        [
            ("/aborted", "5xx"),
            ("/error", "5xx"),
            ("/fast", "2xx"),
            ("/slow", "2xx")
        ]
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

/// The latest cumulative value of each series of the integer sum `metric`.
fn latest_counts(metrics: &[Value], metric: &str) -> BTreeMap<BTreeMap<String, String>, u64> {
    let mut counts = BTreeMap::new();
    for (attributes, point) in data_points(metrics, metric) {
        let count = point["asInt"]
            .as_str()
            .and_then(|n| n.parse().ok())
            .expect("integer count");
        counts
            .entry(attributes)
            .and_modify(|latest: &mut u64| *latest = (*latest).max(count))
            .or_insert(count);
    }
    counts
}

fn metric_names(metrics: &[Value]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for value in metrics {
        visit(value, &mut |object| {
            // A metric holds its data under one of these; a histogram data
            // point's `sum` is a number.
            let is_metric = ["sum", "gauge", "histogram"]
                .iter()
                .any(|kind| object.get(*kind).is_some_and(Value::is_object));
            if is_metric {
                names.extend(
                    object
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                );
            }
        });
    }
    names
}

#[tokio::test(flavor = "multi_thread")]
async fn caddy_metrics_keep_only_request_counts_by_code_and_host() {
    let mut collector = Collector::start("100", "2000").await;
    let site = collector.start_caddy().await;
    let client = reqwest::Client::new();
    for path in ["/", "/", "/fail"] {
        client
            .get(format!("{site}{path}"))
            .header(reqwest::header::HOST, "api.test")
            .send()
            .await
            .expect("request through Caddy");
    }

    let by_code = |code: &str, count: u64| {
        (
            BTreeMap::from([
                ("code".to_owned(), code.to_owned()),
                ("host".to_owned(), "api.test".to_owned()),
            ]),
            count,
        )
    };
    let expected = BTreeMap::from([by_code("200", 2), by_code("500", 1)]);
    // Scraped every 30 s: up to two scrapes before the counts show.
    let metrics = collector
        .wait_for_within(Signal::Metrics, Duration::from_secs(90), |metrics| {
            latest_counts(metrics, CADDY_REQUESTS) == expected
        })
        .await;
    assert_eq!(
        metric_names(&metrics),
        BTreeSet::from([CADDY_REQUESTS.to_owned()]),
        "no latency histogram, in-flight gauge or scrape series",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn spanmetrics_overflow_past_the_cardinality_limit() {
    let collector = Collector::start("100", "2000").await;
    let requests = SPAN_METRICS_LIMIT + 10;
    let guard = telemetry::init(collector.telemetry_config().await).expect("install telemetry");
    let tracer = global::tracer("collector-test");
    for route in 0..requests {
        tracer
            .span_builder("GET")
            .with_kind(SpanKind::Server)
            .with_attributes([
                KeyValue::new("http.route", format!("/r{route}")),
                KeyValue::new("http.response.status_code", 200),
            ])
            .start(&tracer)
            .end();
    }
    tokio::task::spawn_blocking(move || drop(guard))
        .await
        .expect("flush telemetry");

    let total = |metrics: &[Value]| latest_counts(metrics, CALLS).values().sum::<u64>();
    let metrics = collector
        .wait_for(Signal::Metrics, |metrics| {
            total(metrics) == u64::try_from(requests).expect("small count")
        })
        .await;
    let series = latest_counts(&metrics, CALLS);
    assert!(
        series.len() <= SPAN_METRICS_LIMIT + 1,
        "{} call series past a limit of {SPAN_METRICS_LIMIT}",
        series.len()
    );
    assert!(
        series
            .keys()
            .any(|attributes| attributes.get(OVERFLOW).map(String::as_str) == Some("true")),
        "the routes past the limit add to one overflow series"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn resource_environment_is_added_only_where_missing() {
    let collector = Collector::start("100", "2000").await;
    let resource_logs = |service: &str, environment: Option<&str>| {
        let mut attributes =
            vec![serde_json::json!({"key": "service.name", "value": {"stringValue": service}})];
        attributes.extend(environment.map(|environment| {
            serde_json::json!({"key": "deployment.environment.name", "value": {"stringValue": environment}})
        }));
        serde_json::json!({
            "resource": {"attributes": attributes},
            "scopeLogs": [{"logRecords": [{"body": {"stringValue": "probe"}}]}],
        })
    };
    let body = serde_json::json!({
        "resourceLogs": [resource_logs("unlabelled", None), resource_logs("labelled", Some("staging"))],
    });
    let response = reqwest::Client::new()
        .post(format!("{}/v1/logs", collector.http_url().await))
        .bearer_auth(BEARER_TOKEN)
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .expect("POST logs");
    assert_eq!(response.status(), reqwest::StatusCode::OK);

    let environments = |logs: &[Value]| {
        let mut found = BTreeMap::new();
        for value in logs {
            visit(value, &mut |object| {
                let Some(resource) = object.get("resource") else {
                    return;
                };
                let text = |key: &str| {
                    attribute_values(std::slice::from_ref(resource), key)
                        .first()
                        .and_then(|value| value["stringValue"].as_str())
                        .map(str::to_owned)
                };
                if let Some(service) = text("service.name") {
                    found.insert(service, text("deployment.environment.name"));
                }
            });
        }
        found
    };
    let logs = collector
        .wait_for(Signal::Logs, |logs| environments(logs).len() == 2)
        .await;
    assert_eq!(
        environments(&logs),
        BTreeMap::from([
            ("labelled".to_owned(), Some("staging".to_owned())),
            ("unlabelled".to_owned(), Some("local".to_owned())),
        ]),
    );
}
