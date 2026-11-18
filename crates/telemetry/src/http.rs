//! Server spans for the HTTP API, following the stable OpenTelemetry HTTP
//! semantic conventions (<https://opentelemetry.io/docs/specs/semconv/http/http-spans/>).
//!
//! Only the method, the route template, the scheme and the status code are
//! recorded: never the real path, the query string, headers or the client
//! address, so neither personal data nor scanner noise reaches a span.
//! `url.path` (required by the conventions) is left out on purpose: real paths
//! carry user ids and whatever a scanner sends.

use std::time::Duration;

use axum::{
    extract::MatchedPath,
    http::{Method, Request, Response},
};
use opentelemetry::{Context, global, trace::TraceContextExt as _};
use opentelemetry_http::HeaderExtractor;
use tower_http::{
    classify::{ServerErrorsAsFailures, ServerErrorsFailureClass, SharedClassifier},
    trace::{
        DefaultOnBodyChunk, DefaultOnEos, DefaultOnRequest, MakeSpan, OnFailure, OnResponse,
        TraceLayer,
    },
};
use tracing::{Span, field::Empty};
use tracing_opentelemetry::OpenTelemetrySpanExt as _;

use crate::UserHasher;

pub type HttpTraceLayer = TraceLayer<
    SharedClassifier<ServerErrorsAsFailures>,
    HttpMakeSpan,
    DefaultOnRequest,
    HttpOnResponse,
    DefaultOnBodyChunk,
    DefaultOnEos,
    HttpOnFailure,
>;

/// Traces every request as a server span that continues the caller's W3C
/// `traceparent`, or starts a new trace when it is missing or malformed.
///
/// Add it with `Router::layer` so that `MatchedPath` is already known.
#[must_use]
pub fn http_trace_layer() -> HttpTraceLayer {
    TraceLayer::new_for_http()
        .make_span_with(HttpMakeSpan)
        .on_response(HttpOnResponse)
        .on_failure(HttpOnFailure)
}

/// Root span for an inbound webhook delivery, named after its `source`
/// (`messaging.system`), linked to the request that delivered it.
///
/// The provider's retries belong to no trace of ours, so each delivery starts
/// its own trace. `messaging.message.id` is the keyed hash of the provider's
/// id, never the id itself: WhatsApp ids embed the sender's phone number.
#[must_use]
pub fn inbound_webhook_span(
    source: &'static str,
    provider_message_id: &str,
    hasher: &UserHasher,
) -> Span {
    let name = format!("process {source}");
    let span = tracing::info_span!(
        parent: None,
        "webhook",
        otel.name = name.as_str(),
        otel.kind = "consumer",
        messaging.system = source,
        messaging.destination.name = source,
        messaging.operation.name = "process",
        messaging.operation.type = "process",
        messaging.message.id = hasher.hash_provider_id(provider_message_id).as_str(),
    );
    // Ignored when invalid, that is, when no request is being traced.
    span.add_link(Span::current().context().span().span_context().clone());
    span
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HttpMakeSpan;

impl<B> MakeSpan<B> for HttpMakeSpan {
    fn make_span(&mut self, request: &Request<B>) -> Span {
        let method = known_method(request.method());
        let route = request
            .extensions()
            .get::<MatchedPath>()
            .map(MatchedPath::as_str);
        // Spec: "{method} {http.route}", or "{method}" alone when no route matched.
        let name = match route {
            Some(route) => format!("{} {route}", span_method(method)),
            None => span_method(method).to_owned(),
        };
        let span = tracing::info_span!(
            "http.request",
            otel.name = name.as_str(),
            otel.kind = "server",
            otel.status_code = Empty,
            http.request.method = method,
            http.route = route,
            http.response.status_code = Empty,
            // TLS ends at the reverse proxy: the scheme this server sees is http.
            url.scheme = request.uri().scheme_str().unwrap_or("http"),
            error.type = Empty,
        );
        // Extracted on an empty context: a request continues only the trace it names.
        let parent = global::get_text_map_propagator(|propagator| {
            propagator.extract_with_context(&Context::new(), &HeaderExtractor(request.headers()))
        });
        // Fails only when telemetry is off or the span is filtered out; the request goes on.
        let _ = span.set_parent(parent);
        span
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HttpOnResponse;

impl<B> OnResponse<B> for HttpOnResponse {
    fn on_response(self, response: &Response<B>, _latency: Duration, span: &Span) {
        // As i64: the OpenTelemetry layer exports unsigned fields as strings, and the convention is an int.
        span.record(
            "http.response.status_code",
            i64::from(response.status().as_u16()),
        );
    }
}

/// Marks the span as an error when the response is a 5xx; 4xx stay unset on
/// server spans, as the conventions require.
#[derive(Clone, Copy, Debug, Default)]
pub struct HttpOnFailure;

impl OnFailure<ServerErrorsFailureClass> for HttpOnFailure {
    fn on_failure(&mut self, failure: ServerErrorsFailureClass, _latency: Duration, span: &Span) {
        span.record("otel.status_code", "ERROR");
        match failure {
            ServerErrorsFailureClass::StatusCode(status) => {
                span.record("error.type", status.as_str());
            }
            ServerErrorsFailureClass::Error(_) => {
                span.record("error.type", "_OTHER");
            }
        }
    }
}

/// The conventions' well-known methods pass through; anything else becomes
/// `_OTHER` so arbitrary tokens cannot multiply span names. The original is
/// not kept: it is client text of any length.
fn known_method(method: &Method) -> &'static str {
    match *method {
        Method::CONNECT => "CONNECT",
        Method::DELETE => "DELETE",
        Method::GET => "GET",
        Method::HEAD => "HEAD",
        Method::OPTIONS => "OPTIONS",
        Method::PATCH => "PATCH",
        Method::POST => "POST",
        Method::PUT => "PUT",
        Method::TRACE => "TRACE",
        _ => "_OTHER",
    }
}

fn span_method(method: &'static str) -> &'static str {
    if method == "_OTHER" { "HTTP" } else { method }
}
