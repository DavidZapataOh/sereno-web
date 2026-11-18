use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode},
    routing::get,
};
use opentelemetry::{
    Value,
    trace::{SpanId, SpanKind, Status},
};
use opentelemetry_sdk::trace::SpanData;
use telemetry::{
    Environment, TelemetryConfig, TestTelemetry,
    http::{http_trace_layer, inbound_webhook_span},
};
use tower::ServiceExt as _;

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

fn app() -> Router {
    Router::new()
        .route("/v1/users/{id}", get(|| async { "ok" }))
        .route("/boom", get(|| async { StatusCode::INTERNAL_SERVER_ERROR }))
        .layer(http_trace_layer())
}

/// Sends `request` through the traced router and returns its status and the one span it exported.
async fn serve(t: &TestTelemetry, request: Request<Body>) -> (StatusCode, SpanData) {
    let response = app().oneshot(request).await.expect("infallible router");
    let status = response.status();
    // The span ends with the response body.
    drop(response);
    t.flush();
    let mut spans = t.spans.get_finished_spans().expect("read spans");
    assert_eq!(spans.len(), 1, "one span per request: {spans:#?}");
    (status, spans.remove(0))
}

fn get_request(uri: &str, traceparent: Option<&str>) -> Request<Body> {
    let mut request = Request::get(uri);
    if let Some(traceparent) = traceparent {
        request = request.header("traceparent", traceparent);
    }
    request.body(Body::empty()).expect("valid request")
}

fn attr(span: &SpanData, key: &str) -> Value {
    span.attributes
        .iter()
        .find(|kv| kv.key.as_str() == key)
        .unwrap_or_else(|| panic!("{key} missing in {:#?}", span.attributes))
        .value
        .clone()
}

fn no_attr(span: &SpanData, key: &str) -> bool {
    span.attributes.iter().all(|kv| kv.key.as_str() != key)
}

#[tokio::test]
async fn continues_incoming_trace_and_uses_route_template() {
    let t = telemetry::init_for_test(config());
    let (status, span) = serve(
        &t,
        get_request(
            "/v1/users/0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b?ref=x",
            Some("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01"),
        ),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        span.span_context.trace_id().to_string(),
        "4bf92f3577b34da6a3ce929d0e0e4736"
    );
    assert_eq!(span.parent_span_id.to_string(), "00f067aa0ba902b7");
    assert!(span.parent_span_is_remote);
    assert_eq!(span.span_kind, SpanKind::Server);
    assert_eq!(span.name, "GET /v1/users/{id}");
    assert_eq!(attr(&span, "http.route"), Value::from("/v1/users/{id}"));
    assert_eq!(attr(&span, "http.request.method"), Value::from("GET"));
    assert_eq!(attr(&span, "url.scheme"), Value::from("http"));
    assert_eq!(attr(&span, "http.response.status_code"), Value::I64(200));
    assert_eq!(span.status, Status::Unset);
    assert!(no_attr(&span, "url.query") && no_attr(&span, "url.full"));
    assert!(no_attr(&span, "url.path") && no_attr(&span, "client.address"));
}

#[tokio::test]
async fn malformed_traceparent_starts_new_root() {
    let t = telemetry::init_for_test(config());
    let (status, span) = serve(&t, get_request("/v1/users/1", Some("garbage"))).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(span.parent_span_id, SpanId::INVALID);
    assert!(span.span_context.is_valid());
    assert_eq!(span.name, "GET /v1/users/{id}");
}

#[tokio::test]
async fn unmatched_route_uses_method_only_name() {
    let t = telemetry::init_for_test(config());
    let (status, span) = serve(&t, get_request("/wp-admin/../x?phone=3001234567", None)).await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(span.name, "GET");
    assert!(no_attr(&span, "http.route"));
    assert_eq!(attr(&span, "http.response.status_code"), Value::I64(404));
    assert_eq!(span.status, Status::Unset);
    for kv in &span.attributes {
        let value = kv.value.as_str();
        assert!(
            !value.contains("3001234567") && !value.contains("wp-admin"),
            "{} leaks the request target: {value}",
            kv.key
        );
    }
}

#[tokio::test]
async fn unknown_method_is_reported_as_other() {
    let t = telemetry::init_for_test(config());
    let request = Request::builder()
        .method(Method::from_bytes(b"PROPFIND").expect("valid token"))
        .uri("/v1/users/1")
        .body(Body::empty())
        .expect("valid request");
    let (status, span) = serve(&t, request).await;

    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(span.name, "HTTP /v1/users/{id}");
    assert_eq!(attr(&span, "http.request.method"), Value::from("_OTHER"));
    assert_eq!(
        attr(&span, "http.request.method_original"),
        Value::from("PROPFIND")
    );
}

#[tokio::test]
async fn server_error_marks_span_error() {
    let t = telemetry::init_for_test(config());
    let (status, span) = serve(&t, get_request("/boom", None)).await;

    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        matches!(span.status, Status::Error { .. }),
        "{:?}",
        span.status
    );
    assert_eq!(attr(&span, "http.response.status_code"), Value::I64(500));
    assert_eq!(attr(&span, "error.type"), Value::from("500"));
}

#[tokio::test]
async fn webhook_span_is_a_root_with_provider_id() {
    let t = telemetry::init_for_test(config());
    let outer = tracing::info_span!("outer");
    let outer_trace = {
        let _entered = outer.enter();
        let webhook = inbound_webhook_span("whatsapp", "wamid.HBgMNTczMDAxMjM0NTY3FQIAEhgg");
        drop(webhook);
        opentelemetry::trace::TraceContextExt::span(
            &tracing_opentelemetry::OpenTelemetrySpanExt::context(&outer),
        )
        .span_context()
        .trace_id()
    };
    drop(outer);
    t.flush();

    let spans = t.spans.get_finished_spans().expect("read spans");
    let webhook = spans
        .iter()
        .find(|span| span.span_kind == SpanKind::Consumer)
        .expect("webhook span exported");
    assert_eq!(webhook.parent_span_id, SpanId::INVALID);
    assert_ne!(webhook.span_context.trace_id(), outer_trace);
    assert_eq!(webhook.name, "process whatsapp");
    assert_eq!(
        attr(webhook, "messaging.message.id"),
        Value::from("wamid.HBgMNTczMDAxMjM0NTY3FQIAEhgg")
    );
    assert_eq!(attr(webhook, "messaging.system"), Value::from("whatsapp"));
    assert_eq!(
        attr(webhook, "messaging.operation.type"),
        Value::from("process")
    );
}
