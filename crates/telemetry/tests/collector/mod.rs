//! The production Collector configuration (`infra/collector/collector.yaml`)
//! running in a container, with its exporters swapped for files by
//! `infra/collector/test/to-file.yaml`. Needs a Docker daemon.

#![allow(dead_code, reason = "each test crate uses part of it")]

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use serde_json::Value;
use telemetry::{Environment, TelemetryConfig};
use testcontainers::{
    ContainerAsync, CopyTargetOptions, GenericImage, ImageExt as _,
    core::{IntoContainerPort as _, WaitFor},
    runners::AsyncRunner as _,
};

/// The release installed on the host, pinned by digest.
const IMAGE: &str = "otel/opentelemetry-collector-contrib";
const TAG: &str = "0.164.0@sha256:340c9ca6a36617084c6661bdc4f0fe92b7cda5a805d61673ec8db375fddc522b";
const CONFIG_DIR: &str = "/etc/otelcol-contrib";
const OUT_DIR: &str = "/out";
const READY: &str = "Everything is ready. Begin running and processing data.";
/// The release the host module installs (`infra/modules/host`), pinned by digest.
const CADDY_TAG: &str =
    "2.11.7@sha256:36c24ad91a7ff7bc4c87fe22bfa8df3c4b18da0773d73fc12ee2c52b98c0bb7e";
const CADDY_SITE_PORT: u16 = 8080;

pub const BEARER_TOKEN: &str = "collector-test-token";

#[derive(Debug, Clone, Copy)]
pub enum Signal {
    Traces,
    Metrics,
    Logs,
}

impl Signal {
    const ALL: [Self; 3] = [Self::Traces, Self::Metrics, Self::Logs];

    fn path(self) -> String {
        let name = match self {
            Self::Traces => "traces",
            Self::Metrics => "metrics",
            Self::Logs => "logs",
        };
        format!("{OUT_DIR}/{name}.json")
    }
}

pub struct Collector {
    // Dropped first: it lives in the Collector's network namespace.
    caddy: Option<ContainerAsync<GenericImage>>,
    container: ContainerAsync<GenericImage>,
}

impl Collector {
    /// Starts the Collector with the tail-sampling knobs the host's unit sets.
    pub async fn start(sampling_percentage: &str, slow_trace_ms: &str) -> Self {
        let config = config_dir();
        // The file exporter appends to existing files; the image runs as a
        // non-root user that cannot create them.
        let request = Signal::ALL.into_iter().fold(
            GenericImage::new(IMAGE, TAG)
                .with_exposed_port(4317.tcp())
                .with_exposed_port(4318.tcp())
                .with_exposed_port(CADDY_SITE_PORT.tcp())
                .with_wait_for(WaitFor::message_on_stderr(READY))
                .with_copy_to(
                    format!("{CONFIG_DIR}/collector.yaml"),
                    config.join("collector.yaml"),
                )
                .with_copy_to(
                    format!("{CONFIG_DIR}/to-file.yaml"),
                    config.join("test/to-file.yaml"),
                )
                .with_cmd([
                    format!("--config={CONFIG_DIR}/collector.yaml"),
                    format!("--config={CONFIG_DIR}/to-file.yaml"),
                ])
                .with_env_var("SERENO_ENV", "local")
                .with_env_var("SAMPLING_PERCENTAGE", sampling_percentage)
                .with_env_var("SLOW_TRACE_MS", slow_trace_ms)
                .with_env_var("OTLP_BEARER_TOKEN", BEARER_TOKEN),
            |request, signal| {
                request.with_copy_to(
                    CopyTargetOptions::new(signal.path()).with_mode(0o666),
                    Vec::new(),
                )
            },
        );
        Self {
            caddy: None,
            container: request.start().await.expect("start the Collector"),
        }
    }

    /// Starts Caddy (`infra/collector/test/Caddyfile`) in the Collector's
    /// network namespace, where the Collector scrapes `127.0.0.1:2019`; returns
    /// the URL of its site, which answers for the host `api.test`.
    pub async fn start_caddy(&mut self) -> String {
        let caddy = GenericImage::new("caddy", CADDY_TAG)
            .with_wait_for(WaitFor::message_on_stderr("serving initial configuration"))
            .with_copy_to("/etc/caddy/Caddyfile", config_dir().join("test/Caddyfile"))
            .with_network(format!("container:{}", self.container.id()))
            .start()
            .await
            .expect("start Caddy");
        self.caddy = Some(caddy);
        self.url(CADDY_SITE_PORT).await
    }

    async fn url(&self, port: u16) -> String {
        format!(
            "http://{}:{}",
            self.container.get_host().await.expect("host"),
            self.container
                .get_host_port_ipv4(port)
                .await
                .expect("mapped port"),
        )
    }

    /// OTLP/HTTP base URL, the receiver the web reaches through Caddy.
    pub async fn http_url(&self) -> String {
        self.url(4318).await
    }

    /// Telemetry configured as a Rust service on the host: OTLP/gRPC to the Collector.
    pub async fn telemetry_config(&self) -> TelemetryConfig {
        TelemetryConfig {
            service_name: "api",
            service_version: "1.2.3",
            environment: Environment::Local,
            otlp_endpoint: self.url(4317).await.parse().expect("endpoint URL"),
            sentry_dsn: None,
        }
    }

    /// Every OTLP/JSON line the Collector exported for `signal` so far.
    pub async fn exported(&self, signal: Signal) -> Vec<Value> {
        let bytes = self
            .container
            .copy_file_from(signal.path(), Vec::new())
            .await
            .expect("read the exported file");
        String::from_utf8(bytes)
            .expect("UTF-8 output")
            .lines()
            .map(|line| serde_json::from_str(line).expect("OTLP/JSON line"))
            .collect()
    }

    /// Polls the exported `signal` until `done` holds, for up to a minute.
    pub async fn wait_for(&self, signal: Signal, done: impl Fn(&[Value]) -> bool) -> Vec<Value> {
        self.wait_for_within(signal, Duration::from_secs(60), done)
            .await
    }

    /// Polls the exported `signal` until `done` holds, for up to `limit`.
    pub async fn wait_for_within(
        &self,
        signal: Signal,
        limit: Duration,
        done: impl Fn(&[Value]) -> bool,
    ) -> Vec<Value> {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            let exported = self.exported(signal).await;
            if done(&exported) {
                return exported;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        panic!("the Collector did not export the expected {signal:?} within {limit:?}");
    }
}

fn config_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../infra/collector")
}

/// Values of every attribute named `key` anywhere in `exported`.
pub fn attribute_values<'a>(exported: &'a [Value], key: &str) -> Vec<&'a Value> {
    let mut found = Vec::new();
    for value in exported {
        visit(value, &mut |object| {
            if object.get("key").and_then(Value::as_str) == Some(key) {
                found.extend(object.get("value"));
            }
        });
    }
    found
}

/// Calls `f` on every JSON object in `value`, depth first.
pub fn visit<'a>(value: &'a Value, f: &mut impl FnMut(&'a serde_json::Map<String, Value>)) {
    match value {
        Value::Object(object) => {
            f(object);
            object.values().for_each(|value| visit(value, f));
        }
        Value::Array(items) => items.iter().for_each(|value| visit(value, f)),
        _ => {}
    }
}

/// Loads the behaviour contract shared with the service-side scrubbers.
pub fn fixture() -> Value {
    serde_json::from_str(include_str!("../fixtures/pii-canaries.json")).expect("valid fixture")
}

pub fn strings(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .expect("array")
        .iter()
        .map(|item| item.as_str().expect("string"))
        .collect()
}
