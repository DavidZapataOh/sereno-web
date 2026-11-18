//! Trace context through Temporal: client → workflow → activity.
//!
//! The context travels as W3C Trace Context in the `_tracer-data` header, a
//! JSON string map, which is what Temporal's own OpenTelemetry interceptors
//! (Go, TypeScript, Python and the Rust SDK's `opentelemetry` feature) read
//! and write, so a trace crosses workers written in any of them.
//!
//! A worker wires these with a workflow interceptor: `execute` opens
//! [`workflow_span`] from the start headers, `schedule_activity` adds
//! [`inject_headers`] of that span to the activity's headers, and the
//! activity opens [`activity_span`] from its own headers.

use std::{collections::HashMap, hash::BuildHasher};

use opentelemetry::{Context, global};
use temporalio_common::{
    data_converters::{
        GenericPayloadConverter as _, PayloadConverter, SerializationContext,
        SerializationContextData, WorkflowSerializationContext,
    },
    protos::temporal::api::common::v1::Payload,
};
use tracing::Span;
use tracing_opentelemetry::OpenTelemetrySpanExt as _;

/// Temporal header that carries the trace context, shared by every Temporal SDK.
pub const HEADER_KEY: &str = "_tracer-data";

/// Headers that carry `cx` to the workflow or activity they are sent with;
/// empty when `cx` holds no trace.
#[must_use]
pub fn inject_headers(cx: &Context) -> HashMap<String, Payload> {
    let mut carrier = HashMap::<String, String>::new();
    global::get_text_map_propagator(|propagator| propagator.inject_context(cx, &mut carrier));
    if carrier.is_empty() {
        return HashMap::new();
    }
    with_converter(|converter, context| converter.to_payload(context, &carrier))
        .map(|payload| HashMap::from([(HEADER_KEY.to_owned(), payload)]))
        .unwrap_or_default()
}

/// The trace context `headers` carry, or an empty context when the header is
/// missing or malformed.
#[must_use]
pub fn extract_context<S: BuildHasher>(headers: &HashMap<String, Payload, S>) -> Context {
    headers
        .get(HEADER_KEY)
        .and_then(|payload| {
            with_converter(|converter, context| {
                converter.from_payload::<HashMap<String, String>>(context, payload.clone())
            })
            .ok()
        })
        .map(|carrier| {
            // Extracted on an empty context: a workflow continues only the trace its header names.
            global::get_text_map_propagator(|propagator| {
                propagator.extract_with_context(&Context::new(), &carrier)
            })
        })
        .unwrap_or_default()
}

/// Server span `"workflow {name}"` for one workflow execution, child of the
/// trace in its start `headers`.
///
/// Returns [`Span::none`] while `is_replaying`: a replay re-executes code
/// whose span was already exported, so recording it again would duplicate it.
#[must_use]
pub fn workflow_span<S: BuildHasher>(
    name: &'static str,
    headers: &HashMap<String, Payload, S>,
    is_replaying: bool,
) -> Span {
    if is_replaying {
        return Span::none();
    }
    let span = tracing::info_span!(
        "temporal.workflow",
        otel.name = %format_args!("workflow {name}"),
        otel.kind = "server",
    );
    // The header alone is the parent: without one the span starts its own trace.
    // Fails only when telemetry is off or the span is filtered out; the workflow goes on.
    let _ = span.set_parent(extract_context(headers));
    span
}

/// Server span `"activity {name}"` for one activity attempt, child of the
/// trace in its `headers`.
#[must_use]
pub fn activity_span<S: BuildHasher>(
    name: &'static str,
    headers: &HashMap<String, Payload, S>,
) -> Span {
    let span = tracing::info_span!(
        "temporal.activity",
        otel.name = %format_args!("activity {name}"),
        otel.kind = "server",
    );
    let _ = span.set_parent(extract_context(headers));
    span
}

/// Runs `f` with Temporal's default converter (`json/plain` for a string map),
/// the one every SDK decodes headers with.
fn with_converter<T>(f: impl FnOnce(&PayloadConverter, &SerializationContext<'_>) -> T) -> T {
    let converter = PayloadConverter::default();
    let data = SerializationContextData::Workflow(WorkflowSerializationContext::new());
    f(&converter, &SerializationContext::new(&data, &converter))
}
