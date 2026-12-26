//! The Collector deletes forbidden keys and masks personal data in free text
//! before anything leaves the host, behind the services' own scrubbers. Every
//! case comes from `fixtures/pii-canaries.json`, the contract the Rust and web
//! scrubbers follow too. The container tests need a Docker daemon.

mod collector;

use std::collections::BTreeMap;

use collector::{BEARER_TOKEN, Collector, Signal, attribute_values, fixture, strings, visit};
use opentelemetry::{
    InstrumentationScope, KeyValue, global,
    logs::{AnyValue, LogRecord as _, Logger as _, LoggerProvider as _},
    metrics::MeterProvider as _,
    trace::{Span as _, SpanKind, Status, Tracer as _, TracerProvider as _},
};
use opentelemetry_otlp::WithExportConfig as _;
use opentelemetry_sdk::{
    Resource, logs::SdkLoggerProvider, metrics::SdkMeterProvider, trace::SdkTracerProvider,
};
use regex::Regex;
use serde_json::Value;
use telemetry::attributes::FORBIDDEN_KEYS;

const FLOW: &str = "sereno.flow";
const FLOW_VALUE: &str = "statement_ingest";
const KEPT: &str = "kept";

/// Free-text cases the Collector leaves as they are and the services mask:
/// the last two segments of a Rust path, over-masked on purpose by the
/// services, need the fixture's token scan, which OTTL cannot express. Other
/// rules the services alone apply: forbidden keys inside nested maps (OTTL
/// deletes top-level keys only), numbers of six or more digits stored as
/// numbers, and free text in attributes other than `exception.message`.
/// Contrib 0.164 has no span link context and masks only string log bodies,
/// so the services put no attributes on span links and send string bodies.
const DELEGATED: &[&str] = &["a1::b2::c3 y x::f64::add"];

/// Every forbidden key of the fixture holding every canary, every allowed
/// key, and `sereno.flow`, so an export is recognisable once scrubbed.
fn canary_attributes() -> Vec<KeyValue> {
    let fixture = fixture();
    let canaries = strings(&fixture["canaries"])
        .into_iter()
        .chain(strings(&fixture["key_only_canaries"]))
        .collect::<Vec<_>>()
        .join(" | ");
    strings(&fixture["keys"]["forbidden"])
        .into_iter()
        .map(|key| KeyValue::new(key.to_owned(), canaries.clone()))
        .chain(
            strings(&fixture["keys"]["allowed"])
                .into_iter()
                .map(|key| KeyValue::new(key.to_owned(), KEPT)),
        )
        .chain([KeyValue::new(FLOW, FLOW_VALUE)])
        .collect()
}

/// Attribute keys, string values, names and bodies: everything that could
/// carry personal data, without ids and timestamps.
fn exported_text(exported: &[Value]) -> String {
    let mut text = String::new();
    for value in exported {
        visit(value, &mut |object| {
            for field in ["key", "stringValue", "name"] {
                if let Some(found) = object.get(field).and_then(Value::as_str) {
                    text.push_str(found);
                    text.push('\n');
                }
            }
        });
    }
    text
}

/// Sends the canaries through `telemetry::init` (span, span event, scope,
/// metric data point and `tracing` log) and through the SDK with the same
/// keys on the resource and on a log record.
async fn send_canaries(collector: &Collector) {
    let attributes = canary_attributes();
    let config = collector.telemetry_config().await;
    let endpoint = config.otlp_endpoint.to_string();
    let guard = telemetry::init(config).expect("install telemetry");

    let scope = InstrumentationScope::builder("collector-test")
        .with_attributes(attributes.clone())
        .build();
    let tracer = global::tracer_provider().tracer_with_scope(scope.clone());
    let mut span = tracer
        .span_builder("statement_ingest")
        .with_kind(SpanKind::Server)
        .with_attributes(attributes.clone())
        .start(&tracer);
    span.add_event("exception", attributes.clone());
    span.end();
    global::meter_with_scope(scope)
        .u64_counter("canary_events")
        .build()
        .add(1, &attributes);
    tracing::info!(
        message_text = "CANARY-MESSAGE-TEXT",
        phone = "3001234567",
        sereno.flow = FLOW_VALUE,
        "registro"
    );
    tokio::task::spawn_blocking(move || drop(guard))
        .await
        .expect("flush telemetry");

    let resource = Resource::builder_empty()
        .with_service_name("collector-test")
        .with_attributes(attributes.clone())
        .build();
    let tracer_provider = SdkTracerProvider::builder()
        .with_resource(resource.clone())
        .with_batch_exporter(
            opentelemetry_otlp::SpanExporter::builder()
                .with_tonic()
                .with_endpoint(endpoint.clone())
                .build()
                .expect("span exporter"),
        )
        .build();
    let meter_provider = SdkMeterProvider::builder()
        .with_resource(resource.clone())
        .with_periodic_exporter(
            opentelemetry_otlp::MetricExporter::builder()
                .with_tonic()
                .with_endpoint(endpoint.clone())
                .build()
                .expect("metric exporter"),
        )
        .build();
    let logger_provider = SdkLoggerProvider::builder()
        .with_resource(resource)
        .with_batch_exporter(
            opentelemetry_otlp::LogExporter::builder()
                .with_tonic()
                .with_endpoint(endpoint)
                .build()
                .expect("log exporter"),
        )
        .build();
    tracer_provider
        .tracer("collector-test")
        .start("resource_canary")
        .end();
    meter_provider
        .meter("collector-test")
        .u64_counter("resource_canary")
        .build()
        .add(1, &[KeyValue::new(FLOW, FLOW_VALUE)]);
    let logger = logger_provider.logger("collector-test");
    let mut record = logger.create_log_record();
    record.set_body(AnyValue::from("resource_canary"));
    record.add_attributes(
        attributes
            .into_iter()
            .map(|kv| (kv.key, AnyValue::from(kv.value.to_string()))),
    );
    logger.emit(record);
    tokio::task::spawn_blocking(move || {
        tracer_provider.shutdown().expect("flush spans");
        meter_provider.shutdown().expect("flush metrics");
        logger_provider.shutdown().expect("flush logs");
    })
    .await
    .expect("flush the SDK providers");
}

fn service_names(exported: &[Value]) -> Vec<&str> {
    let mut names: Vec<_> = attribute_values(exported, "service.name")
        .into_iter()
        .filter_map(|value| value["stringValue"].as_str())
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

#[tokio::test(flavor = "multi_thread")]
async fn forbidden_keys_never_leave_the_collector() {
    let collector = Collector::start("100", "2000").await;
    send_canaries(&collector).await;

    let fixture = fixture();
    let canaries: Vec<&str> = strings(&fixture["canaries"])
        .into_iter()
        .chain(strings(&fixture["key_only_canaries"]))
        .collect();
    for signal in [Signal::Traces, Signal::Metrics, Signal::Logs] {
        let exported = collector
            .wait_for(signal, |exported| {
                service_names(exported).starts_with(&["api", "collector-test"])
            })
            .await;

        for key in strings(&fixture["keys"]["forbidden"]) {
            assert!(
                attribute_values(&exported, key).is_empty(),
                "{signal:?} kept the forbidden key {key}"
            );
        }
        for key in strings(&fixture["keys"]["allowed"]) {
            assert!(
                !attribute_values(&exported, key).is_empty(),
                "{signal:?} lost the allowed key {key}"
            );
        }
        let text = exported_text(&exported);
        for canary in &canaries {
            assert!(!text.contains(canary), "{signal:?} leaked {canary}");
        }
        assert!(text.contains(FLOW_VALUE), "{signal:?} exported the flow");
    }
}

/// Where the Collector masks free text, keyed by the case number each record carries.
#[derive(Default)]
struct Masked {
    span_names: BTreeMap<usize, String>,
    span_status_messages: BTreeMap<usize, String>,
    span_event_messages: BTreeMap<usize, String>,
    log_bodies: BTreeMap<usize, String>,
    log_exception_messages: BTreeMap<usize, String>,
}

fn case_number(object: &serde_json::Map<String, Value>, key: &str) -> Option<usize> {
    let attributes = object.get("attributes")?.as_array()?;
    attributes
        .iter()
        .find(|attribute| attribute["key"] == key)
        .and_then(|attribute| attribute["value"]["intValue"].as_str())
        .map(|n| n.parse().expect("integer case number"))
}

fn attribute_text(object: &serde_json::Map<String, Value>, key: &str) -> String {
    object["attributes"]
        .as_array()
        .and_then(|attributes| attributes.iter().find(|attribute| attribute["key"] == key))
        .and_then(|attribute| attribute["value"]["stringValue"].as_str())
        .expect("string attribute")
        .to_owned()
}

fn collect_masked(traces: &[Value], logs: &[Value]) -> Masked {
    let mut masked = Masked::default();
    for value in traces {
        visit(value, &mut |object| {
            let Some(case) = case_number(object, "case") else {
                return;
            };
            if object.contains_key("spanId") {
                masked
                    .span_names
                    .insert(case, object["name"].as_str().expect("name").to_owned());
                let status = object["status"]["message"]
                    .as_str()
                    .expect("status message");
                masked.span_status_messages.insert(case, status.to_owned());
            } else {
                masked
                    .span_event_messages
                    .insert(case, attribute_text(object, "exception.message"));
            }
        });
    }
    for value in logs {
        visit(value, &mut |object| {
            if let Some(case) = case_number(object, "case") {
                let body = object["body"]["stringValue"].as_str().expect("string body");
                masked.log_bodies.insert(case, body.to_owned());
            }
            if let Some(case) = case_number(object, "exception_case") {
                masked
                    .log_exception_messages
                    .insert(case, attribute_text(object, "exception.message"));
            }
        });
    }
    masked
}

#[tokio::test(flavor = "multi_thread")]
async fn free_text_canaries_are_masked() {
    let fixture = fixture();
    let mut cases: Vec<(String, Option<String>)> = fixture["free_text"]
        .as_array()
        .expect("free_text cases")
        .iter()
        .map(|case| {
            let text = |field: &str| case[field].as_str().expect(field).to_owned();
            (text("input"), Some(text("masked")))
        })
        .chain(
            strings(&fixture["unchanged"])
                .into_iter()
                .map(|text| (text.to_owned(), Some(text.to_owned()))),
        )
        .collect();
    let canaries = strings(&fixture["canaries"]);
    // A canary embedded in free text must vanish; the fixture pins how, not where.
    cases.extend(
        canaries
            .iter()
            .map(|canary| (format!("dato {canary} fin"), None)),
    );

    let collector = Collector::start("100", "2000").await;
    let guard = telemetry::init(collector.telemetry_config().await).expect("install telemetry");
    let case_tracer = global::tracer("collector-test");
    for (case, (input, _)) in cases.iter().enumerate() {
        let number = i64::try_from(case).expect("case number");
        let mut span = case_tracer
            .span_builder(input.clone())
            .with_attributes([KeyValue::new("case", number)])
            .start(&case_tracer);
        span.add_event(
            "exception",
            vec![
                KeyValue::new("case", number),
                KeyValue::new("exception.message", input.clone()),
            ],
        );
        span.set_status(Status::error(input.clone()));
        span.end();
        tracing::info!(case = number, "{input}");
        tracing::info!(
            exception_case = number,
            exception.message = input.as_str(),
            "exception"
        );
    }
    tokio::task::spawn_blocking(move || drop(guard))
        .await
        .expect("flush telemetry");

    let count = cases.len();
    let traces = collector
        .wait_for(Signal::Traces, |traces| {
            let masked = collect_masked(traces, &[]);
            masked.span_names.len() == count
                && masked.span_status_messages.len() == count
                && masked.span_event_messages.len() == count
        })
        .await;
    let logs = collector
        .wait_for(Signal::Logs, |logs| {
            let masked = collect_masked(&[], logs);
            masked.log_bodies.len() == count && masked.log_exception_messages.len() == count
        })
        .await;
    let masked = collect_masked(&traces, &logs);

    let mut placeholders = String::new();
    for (target, outputs) in [
        ("span name", &masked.span_names),
        ("span status message", &masked.span_status_messages),
        ("span event exception.message", &masked.span_event_messages),
        ("log body", &masked.log_bodies),
        ("log exception.message", &masked.log_exception_messages),
    ] {
        for (case, (input, expected)) in cases.iter().enumerate() {
            let output = &outputs[&case];
            placeholders.push_str(output);
            match expected {
                Some(expected) if DELEGATED.contains(&input.as_str()) => assert_ne!(
                    output, expected,
                    "{target}: {input:?} is masked now; take it off DELEGATED"
                ),
                Some(expected) => assert_eq!(output, expected, "{target}: {input:?}"),
                None => {
                    for canary in &canaries {
                        assert!(
                            !output.contains(canary),
                            "{target}: {input:?} -> {output:?}"
                        );
                    }
                }
            }
        }
    }
    for placeholder in ["<email>", "<number>", "<amount>", "<ip>", "<wamid>"] {
        assert!(placeholders.contains(placeholder), "no {placeholder}");
    }
}

/// Spans of `url_personal_data_never_leaves_the_collector`, by case number.
fn url_cases(traces: &[Value]) -> BTreeMap<usize, serde_json::Map<String, Value>> {
    let mut spans = BTreeMap::new();
    for value in traces {
        visit(value, &mut |object| {
            if let Some(case) = case_number(object, "url_case") {
                spans.insert(case, object.clone());
            }
        });
    }
    spans
}

/// One span per `url_case`, with personal data in the URLs of its name,
/// attributes or status.
fn emit_url_cases() {
    const QUERY: &str = "?phone=3001234567#x";
    let url_tracer = global::tracer("collector-test");
    url_tracer
        .span_builder(format!("GET /medidor{QUERY}"))
        .with_attributes([
            KeyValue::new("url_case", 1_i64),
            KeyValue::new("http.url", format!("https://sereno.finance/medidor{QUERY}")),
            KeyValue::new("http.target", format!("/medidor{QUERY}")),
            KeyValue::new("url.full", format!("https://sereno.finance/medidor{QUERY}")),
            KeyValue::new("url.query", "phone=3001234567"),
            KeyValue::new("http.user_agent", "Mozilla/5.0 (iPhone)"),
            KeyValue::new("user_agent.original", "Mozilla/5.0 (iPhone)"),
            KeyValue::new(
                "http.referer",
                "https://sereno.finance/medidor?phone=3001234567",
            ),
        ])
        .start(&url_tracer)
        .end();
    url_tracer
        .span_builder("fetch GET https://ana:s3cr3t@2026@api.sereno.finance/v1/me")
        .with_attributes([
            KeyValue::new("url_case", 4_i64),
            KeyValue::new(
                "http.url",
                "https://ana:s3cr3t@2026@api.sereno.finance/v1/me",
            ),
        ])
        .start(&url_tracer)
        .end();
    url_tracer
        .span_builder("C# build")
        .with_attributes([KeyValue::new("url_case", 5_i64)])
        .start(&url_tracer)
        .end();
    url_tracer
        .span_builder("fetch GET https://api.sereno.finance/v1/me#3001234567")
        .with_attributes([
            KeyValue::new("url_case", 2_i64),
            KeyValue::new("http.url", "https://api.sereno.finance/v1/me#3001234567"),
        ])
        .start(&url_tracer)
        .end();
    url_tracer
        .span_builder("is ready?")
        .with_attributes([KeyValue::new("url_case", 3_i64)])
        .start(&url_tracer)
        .end();
    let mut failed = url_tracer
        .span_builder("upstream call")
        .with_attributes([KeyValue::new("url_case", 6_i64)])
        .start(&url_tracer);
    failed.set_status(Status::error(format!(
        "GET https://ana:s3cr3t@api.sereno.finance/v1/me{QUERY} failed"
    )));
    failed.end();
    let mut unready = url_tracer
        .span_builder("readiness")
        .with_attributes([KeyValue::new("url_case", 7_i64)])
        .start(&url_tracer);
    unready.set_status(Status::error("is ready? no"));
    unready.end();
}

#[tokio::test(flavor = "multi_thread")]
async fn url_personal_data_never_leaves_the_collector() {
    let collector = Collector::start("100", "2000").await;
    let guard = telemetry::init(collector.telemetry_config().await).expect("install telemetry");
    emit_url_cases();
    tokio::task::spawn_blocking(move || drop(guard))
        .await
        .expect("flush telemetry");

    let traces = collector
        .wait_for(Signal::Traces, |traces| url_cases(traces).len() == 7)
        .await;
    let spans = url_cases(&traces);

    let page = &spans[&1];
    assert_eq!(page["name"], "GET /medidor");
    assert_eq!(
        attribute_text(page, "http.url"),
        "https://sereno.finance/medidor"
    );
    assert_eq!(attribute_text(page, "http.target"), "/medidor");
    let fetch = &spans[&2];
    assert_eq!(fetch["name"], "fetch GET https://api.sereno.finance/v1/me");
    assert_eq!(
        attribute_text(fetch, "http.url"),
        "https://api.sereno.finance/v1/me"
    );
    assert_eq!(
        spans[&3]["name"], "is ready?",
        "a name without a URL path keeps its '?'"
    );
    let credentials = &spans[&4];
    assert_eq!(
        credentials["name"],
        "fetch GET https://api.sereno.finance/v1/me"
    );
    assert_eq!(
        attribute_text(credentials, "http.url"),
        "https://api.sereno.finance/v1/me"
    );
    assert_eq!(spans[&5]["name"], "C# build");
    assert_eq!(
        spans[&6]["status"]["message"], "GET https://api.sereno.finance/v1/me",
        "a status message loses the query, fragment and credentials of its URL"
    );
    assert_eq!(
        spans[&7]["status"]["message"], "is ready? no",
        "a status message without a URL path keeps its '?'"
    );
    for key in [
        "url.full",
        "url.query",
        "http.user_agent",
        "user_agent.original",
        "http.referer",
    ] {
        assert!(attribute_values(&traces, key).is_empty(), "kept {key}");
    }
    let text = exported_text(&traces);
    for leak in ["3001234567", "s3cr3t", "2026@", "iPhone"] {
        assert!(!text.contains(leak), "leaked {leak}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn http_receiver_requires_bearer_token() {
    let collector = Collector::start("100", "2000").await;
    let url = format!("{}/v1/traces", collector.http_url().await);
    let client = reqwest::Client::new();
    let post = |token: Option<&str>| {
        let request = client
            .post(&url)
            .header("Content-Type", "application/json")
            .body("{}");
        match token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
        .send()
    };

    let anonymous = post(None).await.expect("POST without a token");
    assert_eq!(anonymous.status(), reqwest::StatusCode::UNAUTHORIZED);
    let wrong = post(Some("not-the-token"))
        .await
        .expect("POST with a wrong token");
    assert_eq!(wrong.status(), reqwest::StatusCode::UNAUTHORIZED);
    let authorized = post(Some(BEARER_TOKEN)).await.expect("POST with the token");
    assert_eq!(authorized.status(), reqwest::StatusCode::OK);
}

/// The two key patterns of every `delete_matching_keys` in `collector.yaml`,
/// unescaped from YAML (`$$` is a literal `$` for the Collector's
/// configuration resolver) and from the OTTL string literal.
fn collector_key_patterns() -> BTreeMap<String, Vec<String>> {
    let config = include_str!("../../../infra/collector/collector.yaml");
    let statement = Regex::new(r#"delete_matching_keys\((\w+)\.attributes, "((?:[^"\\]|\\.)*)"\)"#)
        .expect("valid regex");
    let mut patterns = BTreeMap::<String, Vec<String>>::new();
    for found in statement.captures_iter(config) {
        let mut pattern = String::new();
        let mut chars = found[2]
            .replace("$$", "$")
            .chars()
            .collect::<Vec<_>>()
            .into_iter();
        while let Some(c) = chars.next() {
            pattern.push(if c == '\\' {
                chars.next().expect("complete escape")
            } else {
                c
            });
        }
        patterns
            .entry(found[1].to_owned())
            .or_default()
            .push(pattern);
    }
    patterns
}

/// The fixture's `rules.keys` normalization: `phoneNumber` → `phone_number`.
fn normalized(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let previous = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1);
        let starts_word = c.is_ascii_uppercase()
            && previous.is_some_and(|p| {
                p.is_ascii_lowercase()
                    || p.is_ascii_digit()
                    || (p.is_ascii_uppercase() && next.is_some_and(char::is_ascii_lowercase))
            });
        if starts_word {
            out.push('_');
        }
        out.push(if c == '-' {
            '_'
        } else {
            c.to_ascii_lowercase()
        });
    }
    out
}

/// Keys built from the fixture's words in every casing and separator style,
/// with prefixes and suffixes, from a fixed seed.
fn generated_keys(words: &[&str]) -> Vec<String> {
    const PREFIXES: [&str; 10] = [
        "",
        "user.",
        "client.",
        "x_",
        "data-",
        "my",
        "XML",
        "a1",
        "Ab",
        "http.request.header.",
    ];
    const SUFFIXES: [&str; 18] = [
        "",
        "s",
        "es",
        "2",
        "_2",
        "-10",
        "_number",
        "Number",
        "_addr",
        "Address",
        "Cop",
        "_COP",
        "_ciudadania",
        "_verified",
        "x",
        "_hash",
        "Bucket",
        "S",
    ];
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state % bound as u64).expect("small bound")
    };
    (0..50_000)
        .map(|_| {
            let word = words[next(words.len())];
            let styled: String = match next(5) {
                0 => word.to_owned(),
                1 => word.to_ascii_uppercase(),
                2 => word.replace('_', "-"),
                3 => {
                    let mut upper = next(2) == 0;
                    word.chars()
                        .filter_map(|c| {
                            if c == '_' {
                                upper = true;
                                return None;
                            }
                            let c = if upper { c.to_ascii_uppercase() } else { c };
                            upper = false;
                            Some(c)
                        })
                        .collect()
                }
                _ => word
                    .chars()
                    .map(|c| {
                        if next(3) == 0 {
                            c.to_ascii_uppercase()
                        } else {
                            c
                        }
                    })
                    .collect(),
            };
            format!(
                "{}{styled}{}",
                PREFIXES[next(PREFIXES.len())],
                SUFFIXES[next(SUFFIXES.len())]
            )
        })
        .collect()
}

#[test]
fn collector_regex_covers_rust_forbidden_keys() {
    let by_map = collector_key_patterns();
    let maps: Vec<_> = by_map.keys().map(String::as_str).collect();
    assert_eq!(
        maps,
        ["datapoint", "log", "resource", "scope", "span", "spanevent"],
        "every attribute map of every signal"
    );
    let patterns = &by_map["span"];
    assert_eq!(
        patterns.len(),
        2,
        "the word rule and the semantic-convention rule"
    );
    for (map, found) in &by_map {
        let copies = if ["resource", "scope"].contains(&map.as_str()) {
            3
        } else {
            1
        };
        let expected: Vec<_> = std::iter::repeat_n(patterns, copies)
            .flatten()
            .cloned()
            .collect();
        assert_eq!(found, &expected, "{map} uses the same patterns");
    }
    let collector: Vec<Regex> = patterns
        .iter()
        .map(|pattern| Regex::new(pattern).expect("RE2-compatible pattern"))
        .collect();
    let deleted = |key: &str| collector.iter().any(|pattern| pattern.is_match(key));

    let fixture = fixture();
    for key in FORBIDDEN_KEYS.iter().copied().chain(["user.phone"]) {
        assert!(deleted(key), "kept {key}");
    }
    for key in strings(&fixture["keys"]["forbidden"]) {
        assert!(deleted(key), "kept {key}");
    }
    for key in strings(&fixture["keys"]["allowed"]) {
        assert!(!deleted(key), "deleted {key}");
    }

    // Normalizing is out of OTTL's reach, so the Collector matches raw keys:
    // whatever the fixture forbids after normalizing, the Collector deletes.
    let rules: Vec<Regex> = strings(&fixture["forbidden_key_patterns"])
        .into_iter()
        .map(|pattern| Regex::new(pattern).expect("fixture pattern"))
        .collect();
    let word_rule = rules[0].as_str();
    let words: Vec<&str> = word_rule[word_rule.find("])(").expect("word group") + 3..]
        .split(")(e?s)")
        .next()
        .expect("word list")
        .split('|')
        .chain([
            "user.email",
            "user.full_name",
            "user.name",
            "enduser.id",
            "client.address",
            "url.query",
            "url.full",
            "db.query.parameter.x",
        ])
        .collect();
    let mut forbidden = 0;
    for key in generated_keys(&words) {
        let normal = normalized(&key);
        if rules.iter().any(|rule| rule.is_match(&normal)) {
            forbidden += 1;
            assert!(deleted(&key), "kept {key} ({normal})");
        }
    }
    assert!(
        forbidden > 10_000,
        "only {forbidden} forbidden keys generated"
    );
}
