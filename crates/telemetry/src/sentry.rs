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

/// Keys removed from every attribute map, matched on their [`normalized`]
/// form: the forbidden words as the last segment, with or without a prefix
/// or a `_number`/`_address`/`_addr` suffix (`phone`, `user.phone`,
/// `phoneNumber`), including Spanish and alternative names,
/// plus the semantic-convention keys that hold personal data. The Collector
/// and the web app follow the same rules, all checked against
/// `tests/fixtures/pii-canaries.json`.
static FORBIDDEN_KEY: LazyLock<[Regex; 2]> = LazyLock::new(|| {
    [
        format!(
            "(^|[._])({}|{})(_number|_address|_addr)?$",
            FORBIDDEN_KEYS.join("|"),
            ALSO_FORBIDDEN_KEYS.join("|")
        ),
        SEMCONV_FORBIDDEN_KEYS.to_owned(),
    ]
    .map(|pattern| Regex::new(&pattern).expect("valid forbidden key pattern"))
});

/// Spanish and alternative names for the same personal data, beyond the
/// spec's [`FORBIDDEN_KEYS`].
const ALSO_FORBIDDEN_KEYS: [&str; 12] = [
    "e_mail",
    "account_no",
    "ip_address",
    "celular",
    "telefono",
    "correo",
    "cedula",
    "documento",
    "nit",
    "saldo",
    "monto",
    "msisdn",
];

const SEMCONV_FORBIDDEN_KEYS: &str = r"^(user\.(email|full_name|name)|enduser\.id|client\.address|url\.query|url\.full|http\.request\.header\..*|db\.query\.parameter\..*)$";

/// Free-text masks, applied in order: emails, WhatsApp message ids (their
/// base64 embeds the phone), currency amounts, IPv6 (Rust paths such as
/// `Face::Add` excluded) and IPv4 addresses, numbers glued after a word
/// with a non-hex letter (`CEL3001234567`, `Cuenta123456789`) or after the
/// hex-letter labels CC and CE, a mobile glued to letters (`3001234567ext`), dashed and
/// parenthesized phones, numbers of six or more digits with an optional sign
/// and check digit, digit groups (`50.000`, `1,250,000`), dashed accounts and
/// 4×4 card numbers. The Collector and the web app mask with the same list,
/// from the same fixture.
///
/// Without lookaround (RE2 has none), the digit masks consume the character
/// on each side, which must not be a letter, digit or id punctuation, and put
/// it back through `$1`/`$2`/`$3`; no shape they accept occurs in a hex id, a
/// UUID or an RFC 3339 timestamp.
const MASKS: [(&str, &str); 13] = [
    (r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}", "<email>"),
    (r"wamid\.[A-Za-z0-9+/=_-]+", "<wamid>"),
    (r"(?:\$|COP) ?-?[0-9](?:[0-9.,]*[0-9])?", "<amount>"),
    (
        r"(^|[^0-9A-Za-z_.:-])(?:(?:[0-9A-Fa-f]{1,4}:){7}[0-9A-Fa-f]{1,4}|(?:[0-9A-Fa-f]{1,4}:){2,6}(?::[0-9A-Fa-f]{1,4}){1,5}|(?:[0-9A-Fa-f]{1,4}:){1,5}(?::[0-9A-Fa-f]{1,4}){2,6}|[0-9A-Fa-f]{1,4}::[0-9A-Fa-f]{0,3}[0-9][0-9A-Fa-f]{0,3}|[0-9A-Fa-f]{0,3}[0-9][0-9A-Fa-f]{0,3}::[0-9A-Fa-f]{1,4})($|[^0-9A-Za-z_:-])",
        "$1<ip>$2",
    ),
    (
        r"(^|[^0-9A-Za-z_.:-])[0-9]{1,3}\.(?:[0-9]{1,2}\.[0-9]{1,3}\.[0-9]{1,3}|[0-9]{3}\.[0-9]{1,2}\.[0-9]{1,3}|[0-9]{3}\.[0-9]{3}\.[0-9]{1,2})($|[^0-9A-Za-z_-])",
        "$1<ip>$2",
    ),
    (
        r"(^|[^0-9A-Za-z_.:-])((?:[Cc][Cc]|[Cc][Ee])[.:#-]?)[0-9](?:\.?[0-9]){5,10}(?:-[0-9])?($|[^0-9A-Za-z_-])",
        "$1$2<number>$3",
    ),
    (
        r"(^|[^0-9A-Za-z_.:-])([A-Za-z]*[G-Zg-z][A-Za-z]*[.:#-]?)[0-9](?:\.?[0-9]){5,}(?:-[0-9])?($|[^0-9A-Za-z_-])",
        "$1$2<number>$3",
    ),
    (
        r"(^|[^0-9A-Za-z_.:-])(?:\+?57)?3[0-9]{9}([A-Za-z]+)($|[^0-9A-Za-z_-])",
        "$1<number>$2$3",
    ),
    (
        r"(^|[^0-9A-Za-z_.:-])(?:\+?57[ -]?)?(?:\([0-9]{3}\) ?|[0-9]{3}[ -])[0-9]{3}-[0-9]{4}($|[^0-9A-Za-z_-])",
        "$1<number>$2",
    ),
    (
        r"(^|[^0-9A-Za-z_.-])[+-]?[0-9](?:[ .,]?[0-9]){5,}(?:-[0-9]|-[0-9]{6,})?($|[^0-9A-Za-z_+-])",
        "$1<number>$2",
    ),
    (
        r"(^|[^0-9A-Za-z_.,-])-?[0-9]{1,3}(?:[.,][0-9]{3})+($|[^0-9A-Za-z_+-])",
        "$1<number>$2",
    ),
    (
        r"(^|[^0-9A-Za-z_.:-])[0-9]{2,3}(?:-[0-9]{3,})+(?:-[0-9]{1,2})?($|[^0-9A-Za-z_-])",
        "$1<number>$2",
    ),
    (
        r"(^|[^0-9A-Za-z_.:-])[0-9]{4}(?:[ -][0-9]{4}){3}($|[^0-9A-Za-z_-])",
        "$1<number>$2",
    ),
];

/// JSON numbers with at least this many integer digits are masked.
const NUMERIC_MIN_DIGITS: i32 = 6;
const NUMERIC_REPLACEMENT: &str = "<number>";
/// Values under these keys are hashes and ids by design and keep their value.
const KEPT_VALUES_PREFIX: &str = "sereno.";

static MASK_REGEXES: LazyLock<[(Regex, &str); 13]> = LazyLock::new(|| {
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
/// except the method and the URL without its query, and masks the message,
/// transaction, URL path, exception values, breadcrumb messages and every
/// remaining value, except those under `sereno.` keys: strings through
/// [`MASKS`], numbers of six or more integer digits as `<number>`.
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
            let mut path = url.path().to_owned();
            mask(&mut path);
            url.set_path(&path);
        }
    }
    mask_option(&mut event.message);
    mask_option(&mut event.transaction);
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
    for (key, value) in &mut event.tags {
        if !key.starts_with(KEPT_VALUES_PREFIX) {
            mask(value);
        }
    }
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
    let key = normalized(key);
    FORBIDDEN_KEY.iter().any(|pattern| pattern.is_match(&key))
}

/// `phoneNumber` → `phone_number`, `X-Forwarded-For` → `x_forwarded_for`:
/// `_` before an uppercase letter that follows a lowercase letter or digit,
/// then ASCII lowercase, with `-` as `_`.
fn normalized(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    let mut after_lower_or_digit = false;
    for c in key.chars() {
        if c.is_ascii_uppercase() && after_lower_or_digit {
            out.push('_');
        }
        after_lower_or_digit = c.is_ascii_lowercase() || c.is_ascii_digit();
        out.push(if c == '-' {
            '_'
        } else {
            c.to_ascii_lowercase()
        });
    }
    out
}

fn scrub_map(map: &mut Map<String, Value>) {
    map.retain(|key, _| !is_forbidden(key));
    scrub_entries(map.iter_mut());
}

fn scrub_entries<'a>(entries: impl Iterator<Item = (&'a String, &'a mut Value)>) {
    for (key, value) in entries {
        if !key.starts_with(KEPT_VALUES_PREFIX) {
            scrub_value(value);
        }
    }
}

fn scrub_value(value: &mut Value) {
    match value {
        Value::String(text) => mask(text),
        Value::Number(number) => {
            if number
                .as_f64()
                .is_some_and(|n| n.abs() >= 10f64.powi(NUMERIC_MIN_DIGITS - 1))
            {
                *value = Value::from(NUMERIC_REPLACEMENT);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(scrub_value),
        Value::Object(map) => {
            map.retain(|key, _| !is_forbidden(key));
            scrub_entries(map.iter_mut());
        }
        Value::Null | Value::Bool(_) => {}
    }
}

fn mask_option(text: &mut Option<String>) {
    if let Some(text) = text {
        mask(text);
    }
}

/// Applies each mask until the text stops changing: a match consumes one
/// boundary character per side, so a number right after another one (two
/// numbers joined by `;`) is only found on the next pass.
fn mask(text: &mut String) {
    for (pattern, replacement) in MASK_REGEXES.iter() {
        while let Cow::Owned(masked) = pattern.replace_all(text, *replacement) {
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
        assert_eq!(fixture["numeric_min_digits"], NUMERIC_MIN_DIGITS);
        assert_eq!(fixture["numeric_replacement"], NUMERIC_REPLACEMENT);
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
    fn ids_and_timestamps_in_the_shared_fixture_stay_intact() {
        for text in fixture()["unchanged"].as_array().expect("array") {
            let text = text.as_str().expect("string");
            let mut masked = text.to_owned();
            mask(&mut masked);
            assert_eq!(masked, text);
        }
    }

    /// xorshift64*: deterministic ids without a random-number dependency.
    struct Ids(u64);

    impl Ids {
        fn hex(&mut self, len: usize) -> String {
            (0..len)
                .map(|_| {
                    self.0 ^= self.0 >> 12;
                    self.0 ^= self.0 << 25;
                    self.0 ^= self.0 >> 27;
                    let nibble = (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 60) as u32;
                    char::from_digit(nibble, 16).expect("nibble")
                })
                .collect()
        }

        fn number(&mut self, below: u64) -> u64 {
            u64::from_str_radix(&self.hex(8), 16).expect("hex") % below
        }
    }

    #[test]
    fn random_ids_and_timestamps_are_never_masked() {
        let mut ids = Ids(0x5eed_5e7e_1234_abcd);
        for _ in 0..20_000 {
            let uuid = format!(
                "{}-{}-{}-{}-{}",
                ids.hex(8),
                ids.hex(4),
                ids.hex(4),
                ids.hex(4),
                ids.hex(12)
            );
            let span = loop {
                let span = ids.hex(16);
                if span.bytes().any(|byte| byte.is_ascii_alphabetic()) {
                    break span;
                }
            };
            let timestamp = format!(
                "2026-{:02}-{:02}T{:02}:{:02}:{:02}.{:06}{}",
                1 + ids.number(12),
                1 + ids.number(28),
                ids.number(24),
                ids.number(60),
                ids.number(60),
                ids.number(1_000_000),
                ["Z", "-05:00", "+00:00"][usize::try_from(ids.number(3)).expect("index")],
            );
            for id in [uuid, ids.hex(64), ids.hex(32), span, timestamp] {
                for text in [
                    id.clone(),
                    format!("documento {id} no encontrado"),
                    format!("/v1/{id}/x"),
                ] {
                    let mut masked = text.clone();
                    mask(&mut masked);
                    assert_eq!(masked, text);
                }
            }
        }
    }

    #[test]
    fn canaries_in_free_text_are_masked() {
        for canary in fixture()["canaries"].as_array().expect("array") {
            let canary = canary.as_str().expect("string");
            let mut text = format!("dato {canary} fin");
            mask(&mut text);
            assert!(!text.contains(canary), "leaked {canary}: {text}");
        }
    }

    /// Colombian numbers in every written shape, glued to labels,
    /// separators and punctuation: no digit may survive.
    #[test]
    fn generated_personal_numbers_never_survive() {
        let mut ids = Ids(0x0c01_0b1a_57a7_e5ed);
        for _ in 0..10_000 {
            let digits = |ids: &mut Ids, len: usize| -> String {
                (0..len)
                    .map(|_| char::from(b'0' + u8::try_from(ids.number(10)).expect("digit")))
                    .collect()
            };
            let mobile = format!("3{}", digits(&mut ids, 9));
            let (a, b, c) = (&mobile[..3], &mobile[3..6], &mobile[6..]);
            let lead = 1 + ids.number(9);
            let len = 5 + usize::try_from(ids.number(5)).expect("len");
            let id = format!("{lead}{}", digits(&mut ids, len));
            let grouped = grouped(&id);
            let card = digits(&mut ids, 16);
            let shapes = [
                mobile.clone(),
                format!("{a} {b} {c}"),
                format!("{a}-{b}-{c}"),
                format!("({a}) {b}-{c}"),
                format!("+57 ({a}) {b}-{c}"),
                format!("+57-{a}-{b}-{c}"),
                format!("+57 {mobile}"),
                format!("{a} {b}-{c}"),
                format!("{a}-{b}{c}"),
                format!("{mobile}-{mobile}"),
                format!("{mobile}ext"),
                id.clone(),
                format!("-{id}"),
                format!("{id}-{}", ids.number(10)),
                grouped.clone(),
                format!("{grouped}-{}", ids.number(10)),
                format!("${grouped}"),
                format!("$-{grouped}"),
                format!("COP {}", grouped.replace('.', ",")),
                format!(
                    "{}-{}-{}-{}",
                    &card[..4],
                    &card[4..8],
                    &card[8..12],
                    &card[12..]
                ),
                card.clone(),
                format!("{}-{}-{}", &card[..3], &card[3..9], &card[9..11]),
                format!("CC{id}"),
                format!("cc.{id}"),
                format!("NIT{id}"),
                format!("ref-{id}"),
                format!("CEL{mobile}"),
                format!("tel{mobile}"),
                format!("Cuenta{id}"),
                format!("Cédula{id}"),
            ];
            let shape = &shapes[usize::try_from(ids.number(shapes.len() as u64)).expect("index")];
            let before = [
                "llamar al ",
                "cédula: ",
                "cuenta=",
                "(",
                "monto/",
                "x\n",
                "",
            ];
            let after = ["", " gracias", ".", ",", ";", ")", ":", "/x"];
            let mut text = format!(
                "{}{shape}{}",
                before[usize::try_from(ids.number(before.len() as u64)).expect("index")],
                after[usize::try_from(ids.number(after.len() as u64)).expect("index")],
            );
            mask(&mut text);
            assert!(
                !text.bytes().any(|byte| byte.is_ascii_digit()),
                "{shape} -> {text}"
            );
        }
    }

    fn grouped(digits: &str) -> String {
        let head = digits.len() % 3;
        let mut out = digits[..head].to_owned();
        for (index, chunk) in digits.as_bytes()[head..].chunks(3).enumerate() {
            if head > 0 || index > 0 {
                out.push('.');
            }
            out.push_str(std::str::from_utf8(chunk).expect("ascii"));
        }
        out
    }

    /// Masking is stable: a second run over arbitrary punctuation and digit
    /// soup changes nothing.
    #[test]
    fn masking_pathological_text_is_idempotent() {
        const ALPHABET: &[u8] =
            b"01234567890123456789012345678901234567890123456789-.:;, ()+abcdefABCDEF$@#/=_";
        let mut ids = Ids(0x9a7b_01c0_ffee_0001);
        for _ in 0..10_000 {
            let len = 1 + usize::try_from(ids.number(64)).expect("len");
            let text: String = (0..len)
                .map(|_| {
                    char::from(
                        ALPHABET
                            [usize::try_from(ids.number(ALPHABET.len() as u64)).expect("index")],
                    )
                })
                .collect();
            let mut once = text.clone();
            mask(&mut once);
            let mut twice = once.clone();
            mask(&mut twice);
            assert_eq!(twice, once, "{text}");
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
