//! Error reporting to Sentry: events carry the OpenTelemetry trace of the
//! code that raised them and leave the process without personal data.

use std::{ops::Range, sync::LazyLock};

use ::sentry::{
    ClientOptions,
    protocol::{Context, Event, Map, SpanId, TraceContext, TraceId, Value},
};
use opentelemetry::trace::TraceContextExt as _;
use regex::Regex;

use crate::{TelemetryConfig, attributes::FORBIDDEN_KEYS};

/// Keys removed from every attribute map, matched on their [`normalized`]
/// form: a forbidden word as the last segment, with or without a prefix, a
/// plural, a number or one of the suffixes (`phone`, `user.phone`,
/// `phoneNumber`, `telefono2`, `saldoCop`), including Spanish and alternative
/// names, plus the semantic-convention keys that hold personal data. The
/// Collector and the web app follow the same rules, all checked against
/// `tests/fixtures/pii-canaries.json`.
static FORBIDDEN_KEY: LazyLock<[Regex; 2]> = LazyLock::new(|| {
    [
        format!(
            "(^|[._])({}|{})(e?s)?(_?[0-9]+)?(_number|_address|_addr|_cop|_ciudadania)?$",
            FORBIDDEN_KEYS.join("|"),
            ALSO_FORBIDDEN_KEYS.join("|")
        ),
        SEMCONV_FORBIDDEN_KEYS.to_owned(),
    ]
    .map(|pattern| Regex::new(&pattern).expect("valid forbidden key pattern"))
});

/// Spanish and alternative names for the same personal data, beyond the
/// spec's [`FORBIDDEN_KEYS`].
const ALSO_FORBIDDEN_KEYS: [&str; 16] = [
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
    "mobile",
    "iban",
    "card_number",
    "wa_id",
];

const SEMCONV_FORBIDDEN_KEYS: &str = r"^(user\.(email|full_name|name)|enduser\.id|client\.address|url\.query|url\.full|http\.request\.header\..*|db\.query\.parameter\..*)$";

const EMAIL_MASK: &str = "<email>";
const WAMID_MASK: &str = "<wamid>";
const IP_MASK: &str = "<ip>";
const AMOUNT_MASK: &str = "<amount>";
const NUMBER_MASK: &str = "<number>";
const PLACEHOLDERS: [&str; 5] = [EMAIL_MASK, WAMID_MASK, IP_MASK, AMOUNT_MASK, NUMBER_MASK];

/// A number with at least this many digits is personal data: a JSON number
/// by its integer part, a digit run in free text by its digits in total.
const MIN_DIGITS: u8 = 6;
/// A hex token with this many digits in a row is not an id to keep: an
/// all-digit id, or a card or account number glued to a label of hex letters
/// (`cc4111111111111111`), at the cost of masking the rare id that has them.
const ACCOUNT_DIGITS: usize = 13;
/// Values under these keys are hashes and ids by design and keep their value.
const KEPT_VALUES_PREFIX: &str = "sereno.";

static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}").expect("valid email pattern")
});

/// What [`mask`] looks for, after emails, before it masks digits: personal
/// data with a shape of its own, and the ids and timestamps whose digits must
/// stay.
#[derive(Clone, Copy)]
enum Token {
    /// A WhatsApp message id; its base64 embeds the phone.
    Wamid,
    /// A date or RFC 3339 timestamp, a W3C traceparent or a UUID.
    Safe,
    /// Span, trace and dashless UUID ids and hashes, unless they read as an
    /// account number ([`ACCOUNT_DIGITS`]).
    Hex,
    Ipv6,
    Ipv4,
}

impl Token {
    /// No two can start at the same place, so the order only pairs each
    /// with its capture group in [`TOKEN`].
    const ALL: [Self; 5] = [Self::Wamid, Self::Safe, Self::Hex, Self::Ipv6, Self::Ipv4];

    /// The candidates, in ASCII classes and without lookaround so the
    /// Collector and the web app can share them; [`Token::replacement`]
    /// decides what the regex cannot. Only a hex token and a wamid are
    /// unbounded, and each is taken or skipped whole, so a search never
    /// reads far past the candidate it returns.
    const fn pattern(self) -> &'static str {
        match self {
            Self::Wamid => r"wamid\.[A-Za-z0-9+/=_-]+",
            Self::Safe => concat!(
                r"[0-9]{4}-(?:0[1-9]|1[0-2])-(?:0[1-9]|[12][0-9]|3[01])",
                r"(?:[Tt ][0-9]{2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]{1,9})?",
                r"(?:[Zz]|[+-][0-9]{2}:[0-9]{2})?)?",
                r"|[0-9a-f]{2}-[0-9a-f]{32}-[0-9a-f]{16}-[0-9a-f]{2}",
                r"|[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}",
            ),
            Self::Hex => r"[0-9A-Fa-f]{16,}",
            // The full form, `a::b`, `::a` and `a::`, each with an optional
            // IPv4 tail.
            Self::Ipv6 => concat!(
                r"(?:(?:[0-9A-Fa-f]{1,4}:){7}[0-9A-Fa-f]{1,4}",
                r"|(?:[0-9A-Fa-f]{1,4}:){1,6}(?::[0-9A-Fa-f]{1,4}){1,6}",
                r"|::(?:[0-9A-Fa-f]{1,4}:){0,5}[0-9A-Fa-f]{1,4}",
                r"|(?:[0-9A-Fa-f]{1,4}:){1,7}:)",
                r"(?:(?:\.[0-9]{1,3}){3})?",
            ),
            // Not the thousands shape (1.020.304.050), which is a number.
            Self::Ipv4 => concat!(
                r"[0-9]{1,3}\.(?:[0-9]{1,2}\.[0-9]{1,3}\.[0-9]{1,3}",
                r"|[0-9]{3}\.[0-9]{1,2}\.[0-9]{1,3}",
                r"|[0-9]{3}\.[0-9]{3}\.[0-9]{1,2})",
            ),
        }
    }

    /// What to write for `token`, found between `before` and `after`: a
    /// placeholder for personal data, the token itself when it is safe, and
    /// `None` when it is not a token there, so its digits get masked.
    ///
    /// Ids, timestamps and IPv6 addresses must stand alone, without a letter
    /// or digit on either side. An IPv6 address must also have three colons
    /// or a digit, which Rust paths such as `Face::Add` lack, and no
    /// placeholder next to it: a placeholder stands for the letters and
    /// digits it replaced, which keeps a second run from finding an address
    /// the first one rejected.
    fn replacement<'a>(self, token: &'a str, before: &str, after: &str) -> Option<&'a str> {
        let previous = before.as_bytes().last().copied();
        let next = after.as_bytes().first().copied();
        let touches = |is_part: fn(&u8) -> bool| {
            previous.as_ref().is_some_and(is_part) || next.as_ref().is_some_and(is_part)
        };
        let stands_alone = !touches(u8::is_ascii_alphanumeric);
        match self {
            Self::Wamid => Some(WAMID_MASK),
            Self::Safe => stands_alone.then_some(token),
            Self::Hex => {
                let reads_as_account = token
                    .split(|c: char| !c.is_ascii_digit())
                    .any(|digits| digits.len() >= ACCOUNT_DIGITS);
                (stands_alone && !reads_as_account).then_some(token)
            }
            Self::Ipv6 => {
                let is_address = token.bytes().filter(|byte| *byte == b':').count() >= 3
                    || token.bytes().any(|byte| byte.is_ascii_digit());
                let touches_placeholder = PLACEHOLDERS
                    .iter()
                    .any(|mask| before.ends_with(mask) || after.starts_with(mask));
                (stands_alone
                    && is_address
                    && !touches(|byte| *byte == b':')
                    && !touches_placeholder)
                    .then_some(IP_MASK)
            }
            Self::Ipv4 => (!touches(u8::is_ascii_digit)).then_some(IP_MASK),
        }
    }
}

/// One capture group per [`Token::ALL`] entry, in the same order.
static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    let alternatives = Token::ALL.map(|token| format!("({})", token.pattern()));
    Regex::new(&alternatives.join("|")).expect("valid token pattern")
});

/// A digit run: digit groups, each with or without parentheses, joined by at
/// most three separators (space, tab, no-break space, `.` `,` `/` `_` `+` `-`
/// `'` `(` `)`), with an optional sign, and with the currency before or after
/// it, if any.
static DIGIT_RUN: LazyLock<Regex> = LazyLock::new(|| {
    const GROUP: &str = r"(?:[0-9]|\([0-9]+\))";
    Regex::new(&format!(
        r"(?:(?:\$|COP) ?)?[+-]?{GROUP}(?:[ \t\u{{a0}}.,/_+'()-]{{0,3}}{GROUP})*(?: ?COP(?-u:\b))?"
    ))
    .expect("valid digit run pattern")
});

/// A thousands group inside a digit run: `50.000`, `1.250,5`, but not the
/// `0.219` of version `1.0.219`.
static THOUSANDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[^0-9.,])[0-9]{1,3}(?:[.,][0-9]{3})+(?:$|[^0-9])")
        .expect("valid thousands pattern")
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
/// [`mask`], numbers of six or more integer digits as `<number>`.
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

/// `phoneNumber` → `phone_number`, `IPAddress` → `ip_address`,
/// `X-Forwarded-For` → `x_forwarded_for`: `_` before an uppercase letter that
/// follows a lowercase letter or digit, or that ends a run of uppercase
/// letters and starts a word, then ASCII lowercase, with `-` as `_`.
fn normalized(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    let mut previous = None::<char>;
    let mut rest = key.chars().peekable();
    while let Some(c) = rest.next() {
        let starts_word = c.is_ascii_uppercase()
            && previous.is_some_and(|previous| {
                previous.is_ascii_lowercase()
                    || previous.is_ascii_digit()
                    || (previous.is_ascii_uppercase()
                        && rest.peek().is_some_and(char::is_ascii_lowercase))
            });
        if starts_word {
            out.push('_');
        }
        out.push(if c == '-' {
            '_'
        } else {
            c.to_ascii_lowercase()
        });
        previous = Some(c);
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
                .is_some_and(|n| n.abs() >= 10f64.powi(i32::from(MIN_DIGITS) - 1))
            {
                *value = Value::from(NUMBER_MASK);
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

/// Masks personal data in free text, in time linear in its length: emails
/// first, then in the text between them the [`Token`]s, personal ones as
/// placeholders and safe ones as they are, then in the text between those
/// the digit runs.
fn mask(text: &mut String) {
    let source = text.as_str();
    let mut masked = String::with_capacity(source.len());
    let mut written = 0;
    for email in EMAIL.find_iter(source) {
        mask_tokens(&mut masked, source, written..email.start());
        masked.push_str(EMAIL_MASK);
        written = email.end();
    }
    mask_tokens(&mut masked, source, written..source.len());
    *text = masked;
}

/// Appends `source[range]` to `masked` with its tokens and digit runs masked.
///
/// Emails are matched apart because an email candidate has no length limit:
/// as one more token, every search would read ahead to the end of a long
/// run of email characters.
fn mask_tokens(masked: &mut String, source: &str, range: Range<usize>) {
    let mut written = range.start;
    let mut from = range.start;
    while let Some(captures) = TOKEN.captures_at(&source[..range.end], from) {
        let Some((kind, token)) = Token::ALL
            .into_iter()
            .zip(captures.iter().skip(1))
            .find_map(|(kind, group)| Some((kind, group?)))
        else {
            break;
        };
        let (before, after) = (&source[..token.start()], &source[token.end()..]);
        if let Some(replacement) = kind.replacement(token.as_str(), before, after) {
            mask_digit_runs(masked, source, written..token.start());
            masked.push_str(replacement);
            written = token.end();
            from = written;
        } else {
            from = word_end(&source[..range.end], token.start());
        }
    }
    mask_digit_runs(masked, source, written..range.end);
}

/// The end of the run of ASCII letters and digits at `start`, and at least
/// one byte past it: where the search goes on after a rejected candidate,
/// since nothing that starts inside that run can stand alone.
fn word_end(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let mut end = start + 1;
    while end < bytes.len()
        && bytes[end - 1].is_ascii_alphanumeric()
        && bytes[end].is_ascii_alphanumeric()
    {
        end += 1;
    }
    end
}

/// Appends `source[range]` to `masked` with its digit runs masked: with a
/// currency as `<amount>`; with [`MIN_DIGITS`] digits or a thousands group as
/// `<number>`, sign included unless it follows a letter or digit (`ref-123456`
/// keeps its dash); shorter runs stay.
fn mask_digit_runs(masked: &mut String, source: &str, range: Range<usize>) {
    let mut written = range.start;
    for found in DIGIT_RUN.find_iter(&source[range.clone()]) {
        let run = found.as_str();
        let start = range.start + found.start();
        let has_currency = run.starts_with('$') || run.starts_with("COP") || run.ends_with("COP");
        let digits = run.bytes().filter(u8::is_ascii_digit).count();
        let (start, replacement) = if has_currency {
            (start, AMOUNT_MASK)
        } else if digits >= usize::from(MIN_DIGITS) || THOUSANDS.is_match(run) {
            let sign_joins_word = run.starts_with(['+', '-'])
                && source[..start].ends_with(|previous: char| previous.is_ascii_alphanumeric());
            (start + usize::from(sign_joins_word), NUMBER_MASK)
        } else {
            continue;
        };
        masked.push_str(&source[written..start]);
        masked.push_str(replacement);
        written = range.start + found.end();
    }
    masked.push_str(&source[written..range.end]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> serde_json::Value {
        serde_json::from_str(include_str!("../tests/fixtures/pii-canaries.json"))
            .expect("valid fixture")
    }

    fn masked(text: &str) -> String {
        let mut text = text.to_owned();
        mask(&mut text);
        text
    }

    #[test]
    fn constants_match_the_shared_fixture() {
        let fixture = fixture();
        let key_patterns: Vec<_> = FORBIDDEN_KEY.iter().map(Regex::as_str).collect();
        assert_eq!(
            fixture["forbidden_key_patterns"],
            serde_json::json!(key_patterns)
        );
        assert_eq!(fixture["min_digits"], MIN_DIGITS);
        assert_eq!(fixture["account_digits"], ACCOUNT_DIGITS);
        assert_eq!(
            fixture["placeholders"],
            serde_json::json!({
                "email": EMAIL_MASK,
                "wamid": WAMID_MASK,
                "ip": IP_MASK,
                "amount": AMOUNT_MASK,
                "number": NUMBER_MASK,
            })
        );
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
            assert_eq!(masked(text), text);
        }
    }

    #[test]
    fn free_text_is_masked_as_the_shared_fixture_says() {
        for case in fixture()["free_text"].as_array().expect("array") {
            let input = case["input"].as_str().expect("string");
            let expected = case["masked"].as_str().expect("string");
            assert_eq!(masked(input), expected, "{input}");
            assert_eq!(masked(expected), expected, "second run over {input}");
        }
    }

    #[test]
    fn canaries_in_free_text_are_masked() {
        for canary in fixture()["canaries"].as_array().expect("array") {
            let canary = canary.as_str().expect("string");
            let text = masked(&format!("dato {canary} fin"));
            assert!(!text.contains(canary), "leaked {canary}: {text}");
        }
    }

    /// xorshift64*: deterministic values without a random-number dependency.
    struct Random(u64);

    impl Random {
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

        fn below(&mut self, below: usize) -> usize {
            usize::from_str_radix(&self.hex(8), 16).expect("hex") % below
        }

        fn digits(&mut self, len: usize) -> String {
            (0..len)
                .map(|_| char::from(b'0' + u8::try_from(self.below(10)).expect("digit")))
                .collect()
        }

        fn pick<'a>(&mut self, options: &[&'a str]) -> &'a str {
            options[self.below(options.len())]
        }
    }

    /// The one documented exception: a hex id with 13 or more digits in a
    /// row, all-digit ids included, is masked like the account number it
    /// could be.
    #[test]
    fn random_ids_and_timestamps_are_never_masked() {
        let reads_as_account = |id: &str| {
            let digit_runs = id.split(|c: char| c.is_ascii_alphabetic());
            digit_runs.map(str::len).max() >= Some(13)
        };
        let mut masked_ids = 0;
        let mut random = Random(0x5eed_5e7e_1234_abcd);
        for _ in 0..5_000 {
            let uuid = format!(
                "{}-{}-{}-{}-{}",
                random.hex(8),
                random.hex(4),
                random.hex(4),
                random.hex(4),
                random.hex(12)
            );
            let fraction = random.below(10);
            let timestamp = format!(
                "2026-{:02}-{:02}{}{:02}:{:02}:{:02}{}{}{}",
                1 + random.below(12),
                1 + random.below(28),
                random.pick(&["T", "t", " "]),
                random.below(24),
                random.below(60),
                random.below(60),
                if fraction == 0 { "" } else { "." },
                random.digits(fraction),
                random.pick(&["Z", "z", "-05:00", "+00:00", "+05:30", ""]),
            );
            let hex_ids = [
                random.hex(32),
                random.hex(64),
                random.hex(16),
                random.hex(16).to_ascii_uppercase(),
                random.hex(64).to_ascii_uppercase(),
            ];
            let shaped_ids = [
                uuid.to_ascii_uppercase(),
                uuid,
                format!("00-{}-{}-01", random.hex(32), random.hex(16)),
                timestamp.clone(),
                timestamp,
            ];
            let ids = hex_ids
                .into_iter()
                .map(|id| (reads_as_account(&id), id))
                .chain(shaped_ids.into_iter().map(|id| (false, id)));
            for (is_masked, id) in ids {
                masked_ids += usize::from(is_masked);
                for text in [
                    id.clone(),
                    format!("documento {id} no encontrado"),
                    format!("/v1/{id}/x"),
                    format!("x_{id}"),
                    format!("tp:{id}"),
                    format!("user-{id}"),
                    format!("id={id},"),
                    format!("({id})."),
                ] {
                    assert_eq!(masked(&text) != text, is_masked, "{text}");
                }
            }
        }
        assert!((1..=1_250).contains(&masked_ids), "{masked_ids} of 25,000");
    }

    /// Colombian numbers in every written shape, glued to labels,
    /// separators and punctuation: no digit may survive.
    #[test]
    fn generated_personal_numbers_never_survive() {
        let mut random = Random(0x0c01_0b1a_57a7_e5ed);
        for _ in 0..10_000 {
            let mobile = format!("3{}", random.digits(9));
            let (a, b, c) = (&mobile[..3], &mobile[3..6], &mobile[6..]);
            let len = 5 + random.below(5);
            let id = format!("{}{}", 1 + random.below(9), random.digits(len));
            let grouped = grouped(&id);
            let check = random.below(10);
            let card = random.digits(16);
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
                format!("{id}-{check}"),
                grouped.clone(),
                format!("{grouped}-{check}"),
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
                format!("{a}-{b}-{}-{}", &c[..2], &c[2..]),
                format!("{a}_{b}_{c}"),
                format!("{a}.{b}.{c}"),
                format!("{a}/{b}/{c}"),
                format!("{a} - {b} - {c}"),
                format!("+57({a}){b}{c}"),
                format!("({a}){b}{c}"),
                format!("{}-{}-{}", &card[..4], &card[4..10], &card[10..15]),
                format!("{id}abc"),
                format!("{id}A"),
                format!("{id}COP"),
                format!("c.c.{id}"),
            ];
            let shape = &shapes[random.below(shapes.len())];
            let before = random.pick(&[
                "llamar al ",
                "cédula: ",
                "cuenta=",
                "(",
                "monto/",
                "x\n",
                "",
                "tel:",
                "x:",
                "x.",
                "x_",
                "x-",
                "user_",
                "doc:",
                "x--",
                "x_-",
                "x.-",
                "ñ",
            ]);
            let after = random.pick(&["", " gracias", ".", ",", ";", ")", ":", "/x", "_x", "-x"]);
            let text = masked(&format!("{before}{shape}{after}"));
            assert!(
                !text.bytes().any(|byte| byte.is_ascii_digit()),
                "{before}{shape}{after} -> {text}"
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

    /// Candidates packed into long runs of email, hex and digit characters,
    /// and one long rejected hex token: eight times the text must not take
    /// anywhere near 64 times as long.
    #[test]
    fn masking_time_grows_with_the_text_length() {
        let fastest = |text: &str| {
            (0..3)
                .map(|_| {
                    let started = std::time::Instant::now();
                    let _ = masked(text);
                    started.elapsed()
                })
                .min()
                .expect("three runs")
        };
        let grows_with_length = |name: &str, text: &dyn Fn(usize) -> String| {
            let short = fastest(&text(40_000));
            let long = fastest(&text(320_000));
            assert!(long < short * 24, "{name}: {short:?} -> {long:?}");
        };
        for unit in [
            "1.2.3.4-",
            "wamid.",
            "a@b-",
            "a::1b ",
            "1:",
            "0123456789abcdefg ",
            "2026-11-18x",
            "1-",
        ] {
            grows_with_length(unit, &|len| unit.repeat(len / unit.len()));
        }
        grows_with_length("rejected hex token", &|len| {
            format!("{}g", "0123456789abcdef".repeat(len / 16))
        });
    }

    /// Masking is stable: a second run over arbitrary punctuation and digit
    /// soup changes nothing.
    #[test]
    fn masking_pathological_text_is_idempotent() {
        const ALPHABET: &[u8] =
            b"01234567890123456789012345678901234567890123456789-.:;, ()+abcdefABCDEF$@#/=_";
        let mut random = Random(0x9a7b_01c0_ffee_0001);
        for _ in 0..50_000 {
            let len = 1 + random.below(64);
            let text: String = (0..len)
                .map(|_| char::from(ALPHABET[random.below(ALPHABET.len())]))
                .collect();
            let once = masked(&text);
            assert_eq!(masked(&once), once, "{text}");
        }
    }
}
