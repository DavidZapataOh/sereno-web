use opentelemetry::global;
use opentelemetry_sdk::metrics::data::{
    AggregatedMetrics, Metric, MetricData, ScopeMetrics, SumDataPoint,
};
use telemetry::{
    Environment, TelemetryConfig, TestTelemetry,
    metrics::{self, ReplyPath},
};

#[expect(clippy::unwrap_used, reason = "fixture built from constants")]
fn config() -> TelemetryConfig {
    TelemetryConfig {
        service_name: "api",
        service_version: "1.2.3",
        environment: Environment::Local,
        otlp_endpoint: "http://127.0.0.1:4317".parse().unwrap(),
        sentry_dsn: None,
    }
}

/// Runs `read` over the metrics of the latest export from the meter named `scope`.
fn exported<R>(t: &TestTelemetry, scope: &str, read: impl FnOnce(Vec<&Metric>) -> R) -> R {
    let mut exports = t.metrics.get_finished_metrics().expect("read exports");
    let latest = exports.pop().expect("at least one export");
    read(
        latest
            .scope_metrics()
            .filter(|scope_metrics| scope_metrics.scope().name() == scope)
            .flat_map(ScopeMetrics::metrics)
            .collect(),
    )
}

#[derive(Debug)]
struct ExportedHistogram {
    unit: String,
    bounds: Vec<f64>,
    attrs: Vec<(String, String)>,
}

fn histogram(t: &TestTelemetry, scope: &str, name: &str) -> ExportedHistogram {
    exported(t, scope, |metrics| {
        let metric = metrics
            .into_iter()
            .find(|metric| metric.name() == name)
            .unwrap_or_else(|| panic!("{name} was not exported"));
        let AggregatedMetrics::F64(MetricData::Histogram(data)) = metric.data() else {
            panic!("{name} is not an f64 histogram");
        };
        let point = data.data_points().next().expect("one data point");
        ExportedHistogram {
            unit: metric.unit().to_owned(),
            bounds: point.bounds().collect(),
            attrs: point
                .attributes()
                .map(|kv| (kv.key.to_string(), kv.value.to_string()))
                .collect(),
        }
    })
}

#[tokio::test]
async fn slo_thresholds_are_exact_bucket_boundaries() {
    let t = telemetry::init_for_test(config());
    metrics::first_number_latency().record(42.0, &[]);
    metrics::whatsapp_reply_latency().record(4.0, &[metrics::reply_path_attr(ReplyPath::Llm)]);
    metrics::ledger_post_latency().record(0.02, &[]);
    t.flush();

    let h = histogram(&t, "sereno", "first_number_latency");
    assert_eq!(h.unit, "s");
    assert!(h.bounds.contains(&180.0) && h.bounds.contains(&600.0));
    assert_eq!(
        h.bounds,
        [30.0, 60.0, 120.0, 180.0, 300.0, 600.0, 900.0, 1800.0]
    );

    let w = histogram(&t, "sereno", "whatsapp_reply_latency");
    assert_eq!(w.unit, "s");
    assert!(w.bounds.contains(&5.0) && w.bounds.contains(&12.0));
    assert_eq!(w.bounds, [0.5, 1.0, 2.0, 3.0, 5.0, 8.0, 12.0, 20.0, 30.0]);
    assert_eq!(w.attrs, vec![("path".into(), "llm".into())]);

    let l = histogram(&t, "sereno", "ledger_post_latency");
    assert_eq!(l.unit, "s");
    assert_eq!(l.bounds, [0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0]);
}

#[tokio::test]
async fn reply_paths_have_fixed_label_values() {
    let t = telemetry::init_for_test(config());
    metrics::whatsapp_reply_latency()
        .record(0.3, &[metrics::reply_path_attr(ReplyPath::Deterministic)]);
    t.flush();

    let w = histogram(&t, "sereno", "whatsapp_reply_latency");
    assert_eq!(w.attrs, vec![("path".into(), "deterministic".into())]);
}

#[tokio::test]
async fn slo_buckets_apply_only_to_the_sereno_meter() {
    let t = telemetry::init_for_test(config());
    global::meter("other")
        .f64_histogram("ledger_post_latency")
        .with_unit("s")
        .build()
        .record(0.02, &[]);
    t.flush();

    let other = histogram(&t, "other", "ledger_post_latency");
    assert_eq!(
        other.bounds,
        [
            0.0, 5.0, 10.0, 25.0, 50.0, 75.0, 100.0, 250.0, 500.0, 750.0, 1000.0, 2500.0, 5000.0,
            7500.0, 10000.0
        ]
    );
}

#[tokio::test]
async fn counters_exist_with_contract_names() {
    let t = telemetry::init_for_test(config());
    metrics::statements_supported().add(1, &[]);
    metrics::statements_reconciled().add(1, &[]);
    metrics::unverified_figure_sent().add(1, &[]);
    metrics::deadline_alert_due().add(1, &[]);
    metrics::deadline_alert_delivered_before_due().add(1, &[]);
    t.flush();

    let counters: Vec<(String, Vec<u64>, bool)> = exported(&t, "sereno", |metrics| {
        metrics
            .into_iter()
            .map(|metric| {
                let AggregatedMetrics::U64(MetricData::Sum(sum)) = metric.data() else {
                    panic!("{} is not a u64 counter", metric.name());
                };
                (
                    metric.name().to_owned(),
                    sum.data_points().map(SumDataPoint::value).collect(),
                    sum.is_monotonic(),
                )
            })
            .collect()
    });
    let mut names: Vec<&str> = counters.iter().map(|(name, ..)| name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "deadline_alert_delivered_before_due",
            "deadline_alert_due",
            "statements_reconciled",
            "statements_supported",
            "unverified_figure_sent",
        ]
    );
    for (name, values, monotonic) in &counters {
        assert_eq!(values, &[1], "{name} exports the one increment");
        assert!(monotonic, "{name} is a monotonic counter");
    }
}
