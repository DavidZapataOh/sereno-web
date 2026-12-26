use opentelemetry::trace::TraceContextExt as _;
use sentry::protocol::{
    Breadcrumb, Context, Event, Exception, LogEntry, Map, Request, TraceContext, User, Value,
};
use serde_json::json;
use telemetry::{Environment, TelemetryConfig, sentry::scrub_event};
use tracing_opentelemetry::OpenTelemetrySpanExt as _;

const FIXTURE: &str = include_str!("fixtures/pii-canaries.json");

#[expect(clippy::unwrap_used, reason = "fixture built from constants")]
fn config(sentry_dsn: Option<&str>) -> TelemetryConfig {
    TelemetryConfig {
        service_name: "api",
        service_version: "1.2.3",
        environment: Environment::Staging,
        otlp_endpoint: "http://127.0.0.1:4317".parse().unwrap(),
        sentry_dsn: sentry_dsn.map(ToOwned::to_owned),
    }
}

fn fixture() -> serde_json::Value {
    serde_json::from_str(FIXTURE).expect("valid fixture")
}

fn strings(value: &serde_json::Value) -> Vec<String> {
    value
        .as_array()
        .expect("array")
        .iter()
        .map(|item| item.as_str().expect("string").to_owned())
        .collect()
}

fn trace_context<'a>(event: &'a Event<'static>) -> &'a TraceContext {
    match event.contexts.get("trace") {
        Some(Context::Trace(trace)) => trace,
        other => panic!("event has no trace context: {other:?}"),
    }
}

#[test]
fn error_event_carries_otel_trace_id() {
    let config = config(None);
    let _telemetry = telemetry::init_for_test(config.clone());
    let mut otel_span = None;

    let events = sentry::test::with_captured_events_options(
        || {
            let span = tracing::info_span!("checkout");
            let _entered = span.enter();
            otel_span = Some(span.context().span().span_context().clone());
            tracing::error!("boom");
        },
        telemetry::sentry::client_options(&config),
    );

    let otel_span = otel_span.expect("span recorded");
    assert!(otel_span.is_valid());
    assert_eq!(events.len(), 1);
    let trace = trace_context(&events[0]);
    assert_eq!(trace.trace_id.to_string(), otel_span.trace_id().to_string());
    assert_eq!(trace.span_id.to_string(), otel_span.span_id().to_string());
}

#[test]
fn client_options_describe_the_service_without_personal_data() {
    let options = telemetry::sentry::client_options(&config(None));

    assert_eq!(options.release.as_deref(), Some("1.2.3"));
    assert_eq!(options.environment.as_deref(), Some("staging"));
    assert_eq!(options.server_name.as_deref(), Some("api"));
    assert!(!options.send_default_pii);
    assert!(options.attach_stacktrace);
    assert!(matches!(
        options.traces_sampling_strategy,
        sentry::TracesSamplingStrategy::Disabled
    ));
    assert!(options.before_send.is_some());
}

#[test]
fn captured_events_are_scrubbed_before_sending() {
    let config = config(None);
    let _telemetry = telemetry::init_for_test(config.clone());

    let events = sentry::test::with_captured_events_options(
        || tracing::error!(phone = "3001234567", "falló para 3001234567"),
        telemetry::sentry::client_options(&config),
    );

    assert_eq!(events.len(), 1);
    let json = serde_json::to_string(&events[0]).expect("serializable event");
    assert!(!json.contains("3001234567"), "leaked phone: {json}");
    assert_eq!(events[0].message.as_deref(), Some("falló para <number>"));
}

#[test]
fn only_errors_outside_the_otel_sdk_reach_sentry() {
    let config = config(None);
    let _telemetry = telemetry::init_for_test(config.clone());

    let events = sentry::test::with_captured_events_options(
        || {
            tracing::warn!("slow statement");
            tracing::error!(target: "opentelemetry_sdk", "BatchSpanProcessor.ExportError");
            tracing::error!("boom");
        },
        telemetry::sentry::client_options(&config),
    );

    let messages: Vec<_> = events
        .iter()
        .map(|event| event.message.as_deref())
        .collect();
    assert_eq!(messages, [Some("boom")]);
}

#[tokio::test]
async fn init_without_dsn_leaves_sentry_off() {
    let _guard = telemetry::init(config(None)).expect("telemetry starts");

    assert!(sentry::Hub::current().client().is_none());
}

#[tokio::test]
async fn init_with_an_invalid_dsn_keeps_telemetry_running_without_sentry() {
    let _guard = telemetry::init(config(Some("not a dsn"))).expect("telemetry starts");

    assert!(sentry::Hub::current().client().is_none());
}

#[tokio::test]
async fn init_with_a_dsn_binds_the_sentry_client() {
    let _guard = telemetry::init(config(Some("https://public@o1.ingest.sentry.io/1")))
        .expect("telemetry starts");

    let client = sentry::Hub::current()
        .client()
        .expect("Sentry client bound");
    assert!(client.is_enabled());
    assert_eq!(client.options().release.as_deref(), Some("1.2.3"));
}

/// A hash and an id under `sereno.` keys; the id alone would be masked.
fn kept_sereno_values() -> [(&'static str, &'static str); 2] {
    [
        (
            "sereno.user_hash",
            "9876543210b44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b78",
        ),
        ("sereno.document_id", "9876543210"),
    ]
}

fn polluted_event() -> Event<'static> {
    let fixture = fixture();
    let mut canaries = strings(&fixture["canaries"]);
    canaries.extend(strings(&fixture["key_only_canaries"]));
    let forbidden = strings(&fixture["keys"]["forbidden"]);
    let free_text: Vec<String> = fixture["free_text"]
        .as_array()
        .expect("array")
        .iter()
        .map(|case| case["input"].as_str().expect("string").to_owned())
        .collect();

    let mut extra = Map::new();
    let mut tags = Map::new();
    let mut fields = Map::new();
    // Every key holds a value and every canary sits under some key.
    let mut under_key = vec![Vec::new(); forbidden.len()];
    for index in 0..forbidden.len().max(canaries.len()) {
        under_key[index % forbidden.len()].push(canaries[index % canaries.len()].clone());
    }
    for (key, values) in forbidden.iter().zip(under_key) {
        extra.insert(key.clone(), json!(values));
        tags.insert(key.clone(), values.join(" "));
        fields.insert(key.clone(), json!(values));
    }
    extra.insert("phone".into(), json!("3001234567"));
    extra.insert("amount".into(), json!("1250000"));
    extra.insert(
        "nested".into(),
        json!({ "user": { "email": "ana.canary@example.com" } }),
    );
    extra.insert("note".into(), Value::from(free_text[0].as_str()));
    extra.insert("recipients".into(), json!(["ana.canary@example.com"]));
    tags.insert("email".into(), "ana.canary@example.com".into());
    tags.insert("reason".into(), free_text[1].clone());
    fields.insert("detail".into(), Value::from(free_text[2].as_str()));
    fields.insert("sereno.flow".into(), json!("statement_ingest"));
    for (key, value) in kept_sereno_values() {
        fields.insert(key.into(), json!(value));
        tags.insert(key.into(), value.into());
    }
    for case in fixture["numeric"].as_array().expect("array") {
        let key = case["key"].as_str().expect("string");
        extra.insert(key.into(), case["value"].clone());
    }

    let mut contexts = Map::new();
    contexts.insert("Rust Tracing Fields".into(), Context::Other(fields));
    contexts.insert(
        "phone".into(),
        Context::Other(Map::from([("value".into(), json!("3001234567"))])),
    );

    Event {
        event_id: sentry::protocol::Uuid::nil(),
        timestamp: std::time::UNIX_EPOCH,
        transaction: Some("GET /v1/users/1020304050".into()),
        message: Some(free_text[1].clone()),
        logentry: Some(LogEntry {
            message: free_text[0].clone(),
            params: vec![json!("ana.canary@example.com")],
        }),
        exception: vec![Exception {
            ty: "Error".into(),
            value: Some(free_text[3].clone()),
            ..Default::default()
        }]
        .into(),
        breadcrumbs: vec![Breadcrumb {
            message: Some(free_text[0].clone()),
            data: Map::from([("email".into(), json!("ana.canary@example.com"))]),
            ..Default::default()
        }]
        .into(),
        user: Some(User {
            id: Some("1020304050".into()),
            email: Some("ana.canary@example.com".into()),
            ip_address: Some("203.0.113.7".parse().expect("ip")),
            ..Default::default()
        }),
        request: Some(Request {
            url: Some(
                "https://api.sereno.finance/v1/users/1020304050?phone=3001234567#0011223344556677"
                    .parse()
                    .expect("url"),
            ),
            method: Some("POST".into()),
            data: Some(r#"{"amount":"$1.250.000"}"#.into()),
            query_string: Some("phone=3001234567".into()),
            cookies: Some("session=CANARY-MESSAGE-TEXT".into()),
            headers: Map::from([("X-Forwarded-For".into(), "203.0.113.7".into())]),
            env: Map::from([("REMOTE_ADDR".into(), "203.0.113.7".into())]),
        }),
        extra,
        tags,
        contexts,
        ..Default::default()
    }
}

#[test]
fn scrub_event_removes_forbidden_keys_and_masks_free_text() {
    let event = scrub_event(polluted_event()).expect("event kept");
    let json = serde_json::to_string(&event).expect("serializable event");

    let fixture = fixture();
    let canaries = strings(&fixture["canaries"])
        .into_iter()
        .chain(strings(&fixture["key_only_canaries"]));
    for canary in canaries {
        assert!(!json.contains(&canary), "leaked {canary}: {json}");
    }
    for key in strings(&fixture["keys"]["forbidden"]) {
        assert!(
            !json.contains(&format!("\"{key}\"")),
            "kept key {key}: {json}"
        );
    }
    assert!(event.user.is_none());
    let request = event.request.as_ref().expect("request kept");
    assert_eq!(request.query_string, None);
    assert_eq!(request.cookies, None);
    assert!(request.headers.is_empty());
    assert!(request.env.is_empty());
    assert_eq!(request.data, None);
    assert_eq!(
        request.url.as_ref().map(ToString::to_string).as_deref(),
        Some("https://api.sereno.finance/v1/users/%3Cnumber%3E")
    );
    assert_eq!(request.method.as_deref(), Some("POST"));
}

#[test]
fn scrub_event_masks_message_and_exception_text() {
    let fixture = fixture();
    let cases = fixture["free_text"].as_array().expect("array");
    let event = scrub_event(polluted_event()).expect("event kept");

    assert_eq!(event.message.as_deref(), cases[1]["masked"].as_str());
    assert_eq!(
        event.logentry.as_ref().map(|entry| entry.message.as_str()),
        cases[0]["masked"].as_str()
    );
    assert_eq!(
        event.exception.values[0].value.as_deref(),
        cases[3]["masked"].as_str()
    );
    assert_eq!(
        event.breadcrumbs.values[0].message.as_deref(),
        cases[0]["masked"].as_str()
    );
    assert_eq!(
        event.tags.get("reason").map(String::as_str),
        cases[1]["masked"].as_str()
    );
    assert_eq!(
        event.extra.get("note").and_then(Value::as_str),
        cases[0]["masked"].as_str()
    );
}

#[test]
fn scrub_event_keeps_what_is_not_personal_data() {
    let event = scrub_event(polluted_event()).expect("event kept");

    let Some(Context::Other(fields)) = event.contexts.get("Rust Tracing Fields") else {
        panic!("tracing fields context dropped");
    };
    assert_eq!(fields.get("sereno.flow"), Some(&json!("statement_ingest")));
    assert_eq!(event.exception.values[0].ty, "Error");
    for (key, value) in kept_sereno_values() {
        assert_eq!(fields.get(key), Some(&json!(value)), "{key}");
        assert_eq!(
            event.tags.get(key).map(String::as_str),
            Some(value),
            "{key}"
        );
    }
}

#[test]
fn scrub_event_masks_long_numeric_values() {
    let event = scrub_event(polluted_event()).expect("event kept");

    for case in fixture()["numeric"].as_array().expect("array") {
        let key = case["key"].as_str().expect("string");
        assert_eq!(event.extra.get(key), Some(&case["masked"]), "{key}");
    }
}

#[test]
fn scrub_event_masks_the_transaction_name() {
    let event = scrub_event(polluted_event()).expect("event kept");

    assert_eq!(event.transaction.as_deref(), Some("GET /v1/users/<number>"));
}
