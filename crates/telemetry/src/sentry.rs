//! Error reporting to Sentry: events carry the OpenTelemetry trace of the
//! code that raised them and leave the process without personal data.

use std::{borrow::Cow, sync::LazyLock};

use ::sentry::{
    ClientOptions,
    protocol::{Context, Event, Map, SpanId, TraceContext, TraceId, Value},
};
use opentelemetry::trace::TraceContextExt as _;
use regex::Regex;

use crate::{TelemetryConfig, attributes::FORBIDDEN_KEYS};

/// Keys removed from every attribute map, with or without a prefix
/// (`phone`, `user.phone`), plus the semantic-convention keys that hold
/// personal data. The Collector deletes the same keys; both are checked
/// against `tests/fixtures/pii-canaries.json`.
static FORBIDDEN_KEY: LazyLock<[Regex; 2]> = LazyLock::new(|| {
    [
        format!("(^|\\.)({})$", FORBIDDEN_KEYS.join("|")),
        SEMCONV_FORBIDDEN_KEYS.to_owned(),
    ]
    .map(|pattern| Regex::new(&pattern).expect("valid forbidden key pattern"))
});

const SEMCONV_FORBIDDEN_KEYS: &str = r"^(user\.(email|full_name|name)|enduser\.id|client\.address|url\.query|url\.full|http\.request\.header\..*|db\.query\.parameter\..*)$";

/// Free-text masks, applied in order: emails, then amounts, then any run of
/// seven or more digits (phones, cédulas, account numbers, unsigned amounts).
/// The Collector and the web app mask with the same list, from the same fixture.
const MASKS: [(&str, &str); 3] = [
    (r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}", "<email>"),
    (r"\$\s?\d[\d.,]*", "<amount>"),
    (r"\+?\d[\d .-]{5,}\d", "<number>"),
];

static MASK_REGEXES: LazyLock<[(Regex, &str); 3]> = LazyLock::new(|| {
    MASKS.map(|(pattern, replacement)| {
        (
            Regex::new(pattern).expect("valid mask pattern"),
            replacement,
        )
    })
});

/// Sentry options for `config`'s service, without a DSN.
///
/// Sentry receives errors only: traces go through OpenTelemetry, so Sentry
/// tracing keeps its default, disabled. Every event goes through [`scrub_event`]
/// after being linked to the active OpenTelemetry span. `server_name` is the
/// service name because the host name embeds the host's IP address.
pub fn client_options(config: &TelemetryConfig) -> ClientOptions {
    ClientOptions::new()
        .release(config.service_version)
        .environment(config.environment.as_str())
        .server_name(config.service_name)
        .send_default_pii(false)
        .attach_stacktrace(true)
        .before_send(|event| scrub_event(link_otel_trace(event)))
}

/// Sets the event's trace context to the active OpenTelemetry span, the one
/// `tracing-opentelemetry` activates when a `tracing` span is entered, so the
/// Sentry issue opens the same trace in Grafana.
///
/// Does what `sentry-opentelemetry`'s event processor does, which cannot be
/// used here: its 0.49 release targets OpenTelemetry 0.32, and it links
/// events only to spans it has itself turned into Sentry transactions.
fn link_otel_trace(mut event: Event<'static>) -> Event<'static> {
    let cx = opentelemetry::Context::current();
    let span = cx.span();
    let otel = span.span_context();
    if !otel.is_valid() {
        return event;
    }
    let trace_id = TraceId::from(otel.trace_id().to_bytes());
    let span_id = SpanId::from(otel.span_id().to_bytes());
    match event.contexts.get_mut("trace") {
        Some(Context::Trace(trace)) => {
            trace.trace_id = trace_id;
            trace.span_id = span_id;
            trace.parent_span_id = None;
        }
        _ => {
            event.contexts.insert(
                "trace".into(),
                TraceContext {
                    trace_id,
                    span_id,
                    ..TraceContext::default()
                }
                .into(),
            );
        }
    }
    event
}

/// Removes personal data from an event; used as Sentry's `before_send`.
///
/// Deletes the forbidden keys from `extra`, `tags`, free-form `contexts` and
/// breadcrumb data at any depth, drops `user` and everything in `request`
/// except the method and the URL without its query, and masks emails,
/// amounts and long numbers in the message, exception values, breadcrumb
/// messages and every remaining string value.
#[must_use]
pub fn scrub_event(mut event: Event<'static>) -> Option<Event<'static>> {
    event.user = None;
    if let Some(request) = &mut event.request {
        request.data = None;
        request.query_string = None;
        request.cookies = None;
        request.headers.clear();
        request.env.clear();
        if let Some(url) = &mut request.url {
            url.set_query(None);
            url.set_fragment(None);
        }
    }
    mask_option(&mut event.message);
    if let Some(entry) = &mut event.logentry {
        mask(&mut entry.message);
        entry.params.iter_mut().for_each(scrub_value);
    }
    for exception in &mut event.exception.values {
        mask_option(&mut exception.value);
    }
    for breadcrumb in &mut event.breadcrumbs.values {
        mask_option(&mut breadcrumb.message);
        scrub_map(&mut breadcrumb.data);
    }
    event.tags.retain(|key, _| !is_forbidden(key));
    event.tags.values_mut().for_each(mask);
    scrub_map(&mut event.extra);
    event.contexts.retain(|key, _| !is_forbidden(key));
    for context in event.contexts.values_mut() {
        // Free-form contexts, such as the fields of a `tracing` event; the
        // typed ones (os, runtime, trace) hold no user input.
        if let Context::Other(map) = context {
            scrub_map(map);
        }
    }
    Some(event)
}

fn is_forbidden(key: &str) -> bool {
    FORBIDDEN_KEY.iter().any(|pattern| pattern.is_match(key))
}

fn scrub_map(map: &mut Map<String, Value>) {
    map.retain(|key, _| !is_forbidden(key));
    map.values_mut().for_each(scrub_value);
}

fn scrub_value(value: &mut Value) {
    match value {
        Value::String(text) => mask(text),
        Value::Array(items) => items.iter_mut().for_each(scrub_value),
        Value::Object(map) => {
            map.retain(|key, _| !is_forbidden(key));
            map.values_mut().for_each(scrub_value);
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

fn mask_option(text: &mut Option<String>) {
    if let Some(text) = text {
        mask(text);
    }
}

fn mask(text: &mut String) {
    for (pattern, replacement) in MASK_REGEXES.iter() {
        if let Cow::Owned(masked) = pattern.replace_all(text, *replacement) {
            *text = masked;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> serde_json::Value {
        serde_json::from_str(include_str!("../tests/fixtures/pii-canaries.json"))
            .expect("valid fixture")
    }

    #[test]
    fn patterns_match_the_shared_fixture() {
        let fixture = fixture();
        let key_patterns: Vec<_> = FORBIDDEN_KEY.iter().map(Regex::as_str).collect();
        assert_eq!(
            fixture["forbidden_key_patterns"],
            serde_json::json!(key_patterns)
        );
        let masks: Vec<_> = MASKS
            .iter()
            .map(|(pattern, replacement)| {
                serde_json::json!({ "pattern": pattern, "replacement": replacement })
            })
            .collect();
        assert_eq!(fixture["masks"], serde_json::json!(masks));
    }

    #[test]
    fn forbidden_keys_follow_the_shared_fixture() {
        let fixture = fixture();
        for key in fixture["keys"]["forbidden"].as_array().expect("array") {
            assert!(is_forbidden(key.as_str().expect("string")), "kept {key}");
        }
        for key in fixture["keys"]["allowed"].as_array().expect("array") {
            assert!(
                !is_forbidden(key.as_str().expect("string")),
                "dropped {key}"
            );
        }
    }

    #[test]
    fn free_text_is_masked_as_the_shared_fixture_says() {
        for case in fixture()["free_text"].as_array().expect("array") {
            let mut text = case["input"].as_str().expect("string").to_owned();
            mask(&mut text);
            assert_eq!(text, case["masked"].as_str().expect("string"));
        }
    }
}
