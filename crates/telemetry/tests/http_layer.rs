use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode},
    routing::get,
};
use opentelemetry::{
    Value,
    trace::{SpanId, SpanKind, Status, TraceContextExt as _},
};
use opentelemetry_sdk::trace::SpanData;
use secrecy::SecretBox;
use telemetry::{
    Environment, TelemetryConfig, TestTelemetry, UserHasher,
    http::{http_trace_layer, inbound_webhook_span},
};
use tower::ServiceExt as _;
use tracing_opentelemetry::OpenTelemetrySpanExt as _;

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
    assert!(no_attr(&span, "http.request.method_original"));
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

/// A real-shaped WhatsApp message id: its base64 part embeds the sender's phone number.
const WAMID: &str = "wamid.HBgMNTczMDAxMjM0NTY3FQIAEhgg";
const WAMID_PHONE: &str = "573001234567";

fn hasher() -> UserHasher {
    UserHasher::new(SecretBox::new(Box::new([7; 32])))
}

fn webhook_spans(t: &TestTelemetry) -> Vec<SpanData> {
    t.flush();
    t.spans
        .get_finished_spans()
        .expect("read spans")
        .into_iter()
        .filter(|span| span.span_kind == SpanKind::Consumer)
        .collect()
}

#[tokio::test]
async fn webhook_span_is_a_root_linked_to_the_delivering_request() {
    let t = telemetry::init_for_test(config());
    let hasher = hasher();
    let delivery = tracing::info_span!("delivery");
    let delivery_cx = {
        let _entered = delivery.enter();
        drop(inbound_webhook_span("whatsapp", WAMID, &hasher));
        delivery.context().span().span_context().clone()
    };
    drop(delivery);

    let spans = webhook_spans(&t);
    let [webhook] = spans.as_slice() else {
        panic!("one webhook span: {spans:#?}");
    };
    assert_eq!(webhook.parent_span_id, SpanId::INVALID);
    assert_ne!(webhook.span_context.trace_id(), delivery_cx.trace_id());
    assert_eq!(webhook.name, "process whatsapp");
    assert_eq!(attr(webhook, "messaging.system"), Value::from("whatsapp"));
    assert_eq!(
        attr(webhook, "messaging.destination.name"),
        Value::from("whatsapp")
    );
    assert_eq!(
        attr(webhook, "messaging.operation.type"),
        Value::from("process")
    );
    assert_eq!(
        attr(webhook, "messaging.message.id"),
        Value::from(hasher.hash_provider_id(WAMID))
    );
    let links: Vec<_> = webhook
        .links
        .iter()
        .map(|link| &link.span_context)
        .collect();
    assert_eq!(links, [&delivery_cx]);
}

#[tokio::test]
async fn webhook_span_without_a_delivering_span_has_no_link() {
    let t = telemetry::init_for_test(config());
    drop(inbound_webhook_span("whatsapp", WAMID, &hasher()));

    let spans = webhook_spans(&t);
    assert_eq!(spans.len(), 1);
    assert!(spans[0].links.is_empty());
}

#[tokio::test]
async fn webhook_span_never_exports_the_provider_id() {
    let t = telemetry::init_for_test(config());
    let hasher = hasher();
    drop(inbound_webhook_span("whatsapp", WAMID, &hasher));
    drop(inbound_webhook_span("whatsapp", WAMID, &hasher));

    let spans = webhook_spans(&t);
    assert_eq!(spans.len(), 2);
    let ids: Vec<_> = spans
        .iter()
        .map(|span| attr(span, "messaging.message.id"))
        .collect();
    assert_eq!(ids[0], ids[1], "same id, same pseudonym");
    assert_eq!(ids[0].as_str().len(), 64);
    for kv in spans.iter().flat_map(|span| &span.attributes) {
        let value = kv.value.as_str();
        assert!(
            !value.contains(WAMID) && !value.contains("HBgM") && !value.contains(WAMID_PHONE),
            "{} leaks the provider id: {value}",
            kv.key
        );
    }
}
