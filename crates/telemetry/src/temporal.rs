//! Trace context through Temporal: client → workflow → activity.
//!
//! The context travels as W3C Trace Context in the `_tracer-data` header, a
//! JSON string map, which is what Temporal's own OpenTelemetry interceptors
//! (Go, TypeScript, Python and the Rust SDK's `opentelemetry` feature) read
//! and write, so a trace crosses workers written in any of them. Only W3C
//! Trace Context travels, whatever the process's global propagator: no
//! baggage, which could carry user data.
//!
//! A worker wires these with a workflow interceptor: `execute` keeps
//! [`workflow_context`] of the start headers, `schedule_activity` adds
//! [`inject_headers`] of that context to the activity's headers, and the
//! activity opens [`activity_span`] from its own headers.
//!
//! As in Temporal's Python interceptor, the workflow span is a completed
//! span, started and ended at once: a cached workflow can wait for days, and
//! a worker crash or eviction would otherwise leave it open or cut it short.

use std::{collections::HashMap, hash::BuildHasher};

use opentelemetry::{Context, propagation::TextMapPropagator as _, trace::TraceContextExt as _};
use opentelemetry_sdk::propagation::TraceContextPropagator;
use temporalio_common::{
    data_converters::{
        GenericPayloadConverter as _, PayloadConverter, SerializationContext,
        SerializationContextData,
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
    TraceContextPropagator::new().inject_context(cx, &mut carrier);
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
            TraceContextPropagator::new().extract_with_context(&Context::new(), &carrier)
        })
        .unwrap_or_default()
}

/// The context a workflow execution hands to the activities it schedules.
///
/// Outside replay it records the completed server span `"workflow {name}"`,
/// child of the trace in the start `headers`, and returns that span's
/// context. While `is_replaying` it records nothing, since that span was
/// exported when the code first ran, and returns the header context, so
/// activities scheduled after a replay stay in the same trace.
#[must_use]
pub fn workflow_context<S: BuildHasher>(
    name: &'static str,
    headers: &HashMap<String, Payload, S>,
    is_replaying: bool,
) -> Context {
    let parent = extract_context(headers);
    if is_replaying {
        return parent;
    }
    let span = tracing::info_span!(
        "temporal.workflow",
        otel.name = %format_args!("workflow {name}"),
        otel.kind = "server",
    );
    // The header alone is the parent: without one the span starts its own trace.
    // Fails only when telemetry is off or the span is filtered out; the workflow goes on.
    let _ = span.set_parent(parent.clone());
    // Dropping the span ends it; its context outlives it.
    let context = span.context();
    // A span filtered out has no context of its own: the header's still reaches the activities.
    if context.span().span_context().is_valid() {
        context
    } else {
        parent
    }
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
/// the one every SDK decodes headers with. The header is the same on the
/// client, workflow and activity sides, so no side-specific context applies.
fn with_converter<T>(f: impl FnOnce(&PayloadConverter, &SerializationContext<'_>) -> T) -> T {
    let converter = PayloadConverter::default();
    let data = SerializationContextData::None;
    f(&converter, &SerializationContext::new(&data, &converter))
}
