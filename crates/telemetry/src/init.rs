use std::{fmt, str::FromStr, time::Duration};

use opentelemetry::{KeyValue, global, trace::TracerProvider as _};
use opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge;
use opentelemetry_otlp::WithExportConfig as _;
use opentelemetry_sdk::{
    Resource,
    logs::{LogExporter, SdkLoggerProvider},
    metrics::{PeriodicReader, SdkMeterProvider, exporter::PushMetricExporter},
    propagation::TraceContextPropagator,
    trace::{Sampler, SdkTracerProvider, SpanExporter},
};
#[cfg(feature = "testing")]
use opentelemetry_sdk::{
    logs::InMemoryLogExporter, metrics::InMemoryMetricExporter, trace::InMemorySpanExporter,
};
use tracing_subscriber::{
    EnvFilter, Layer as _,
    filter::{LevelFilter, Targets},
    layer::SubscriberExt as _,
    util::{SubscriberInitExt as _, TryInitError},
};
use url::Url;

/// Upper bound of one OTLP export, so a stalled Collector costs a dropped batch, never a stalled app.
const EXPORT_TIMEOUT: Duration = Duration::from_secs(10);
/// How often metrics are exported.
pub const METRIC_EXPORT_INTERVAL: Duration = Duration::from_secs(60);
const DEFAULT_FILTER: &str = "info,sqlx=warn";
/// Targets that never reach telemetry, whatever `RUST_LOG` says: the
/// exporter's own transport must not feed back into it
/// (<https://github.com/open-telemetry/opentelemetry-rust/issues/2877>), and
/// sqlx's statement log (`sqlx::query`) carries the SQL text.
const ALWAYS_OFF: [&str; 4] = ["h2", "hyper", "tonic", "sqlx::query"];
/// Target prefix of the Temporal SDK, kept out of the trace exporter (its
/// events still reach logs through the log bridge): it opens its workflow span
/// again on every replay and a new trace on every poll. [`crate::temporal`]
/// traces workflows and activities instead.
const SDK_SPANS_OFF: &str = "temporalio_";
/// Target prefix of the OpenTelemetry SDK and exporters, kept out of Sentry:
/// with the Collector down they log an export error per batch, which would
/// spend the Sentry event quota on one known condition.
const OTEL_SDK: &str = "opentelemetry";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Environment {
    Local,
    Staging,
    Prod,
}

impl Environment {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Staging => "staging",
            Self::Prod => "prod",
        }
    }
}

impl FromStr for Environment {
    type Err = TelemetryError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "local" => Ok(Self::Local),
            "staging" => Ok(Self::Staging),
            "prod" => Ok(Self::Prod),
            other => Err(TelemetryError::InvalidEnvironment(other.to_owned())),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TelemetryConfig {
    pub service_name: &'static str,
    pub service_version: &'static str,
    pub environment: Environment,
    /// OTLP/gRPC endpoint of the Collector.
    pub otlp_endpoint: Url,
    pub sentry_dsn: Option<String>,
}

impl TelemetryConfig {
    /// Reads `SERENO_ENV`, `OTEL_EXPORTER_OTLP_ENDPOINT` and `SENTRY_DSN_<SERVICE>`
    /// (for example `SENTRY_DSN_API`); an empty DSN leaves Sentry off.
    ///
    /// # Errors
    ///
    /// Fails when `SERENO_ENV` or `OTEL_EXPORTER_OTLP_ENDPOINT` is missing or invalid.
    pub fn from_env(
        service_name: &'static str,
        service_version: &'static str,
    ) -> Result<Self, TelemetryError> {
        Self::from_vars(service_name, service_version, |name| {
            std::env::var(name).ok()
        })
    }

    fn from_vars(
        service_name: &'static str,
        service_version: &'static str,
        var: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, TelemetryError> {
        let required = |name: &'static str| var(name).ok_or(TelemetryError::MissingVar(name));
        let sentry_dsn_var = format!(
            "SENTRY_DSN_{}",
            service_name.to_ascii_uppercase().replace('-', "_")
        );
        Ok(Self {
            service_name,
            service_version,
            environment: required("SERENO_ENV")?.parse()?,
            otlp_endpoint: required("OTEL_EXPORTER_OTLP_ENDPOINT")?
                .parse()
                .map_err(TelemetryError::InvalidEndpoint)?,
            sentry_dsn: var(&sentry_dsn_var).filter(|dsn| !dsn.is_empty()),
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TelemetryError {
    #[error("environment variable {0} is not set")]
    MissingVar(&'static str),
    #[error("SERENO_ENV must be local, staging or prod, not {0:?}")]
    InvalidEnvironment(String),
    #[error("OTEL_EXPORTER_OTLP_ENDPOINT is not a valid URL")]
    InvalidEndpoint(#[source] url::ParseError),
    #[error("cannot build the OTLP exporter")]
    Exporter(#[from] opentelemetry_otlp::ExporterBuildError),
    #[error("a global tracing subscriber is already installed")]
    Subscriber(#[from] TryInitError),
}

/// Keeps the tracer, meter and logger providers and the Sentry client alive;
/// dropping it exports what is still queued and shuts them down.
#[must_use = "dropping the guard shuts telemetry down"]
pub struct TelemetryGuard {
    tracer: SdkTracerProvider,
    meter: SdkMeterProvider,
    logger: SdkLoggerProvider,
    /// Flushes the Sentry queue and closes the client when dropped, after the
    /// providers have shut down.
    sentry: Option<::sentry::ClientInitGuard>,
}

impl fmt::Debug for TelemetryGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TelemetryGuard")
            .field("tracer", &self.tracer)
            .field("meter", &self.meter)
            .field("logger", &self.logger)
            .field("sentry", &self.sentry.is_some())
            .finish()
    }
}

impl Drop for TelemetryGuard {
    fn drop(&mut self) {
        // Order from the SDK's examples: the meter goes last because the
        // logger's batch processor may still record metrics while shutting down.
        let results = [
            ("tracer", self.tracer.shutdown()),
            ("logger", self.logger.shutdown()),
            ("meter", self.meter.shutdown()),
        ];
        for (provider, result) in results {
            if let Err(error) = result {
                eprintln!("telemetry: {provider} provider shutdown failed: {error}");
            }
        }
    }
}

/// Installs traces, metrics and logs over OTLP/gRPC to `config.otlp_endpoint`,
/// the W3C trace-context propagator and the global `tracing` subscriber.
///
/// With a Sentry DSN, `ERROR` events and panics also go to Sentry, scrubbed of
/// personal data and linked to their trace (see [`crate::sentry`]). Without a
/// DSN, or with an invalid one, Sentry stays off and the rest still starts.
///
/// Must run inside a Tokio runtime: the gRPC exporters are built on it.
/// Every signal goes through a bounded queue that drops when full, so an
/// unreachable Collector never slows the application down.
///
/// # Errors
///
/// Fails when an exporter cannot be built or a global subscriber already exists.
pub fn init(config: TelemetryConfig) -> Result<TelemetryGuard, TelemetryError> {
    let resource = resource(&config);
    let sentry = config
        .sentry_dsn
        .as_deref()
        .and_then(|dsn| start_sentry(&config, dsn));
    let endpoint = String::from(config.otlp_endpoint);
    let spans = opentelemetry_otlp::SpanExporter::builder()
        .with_tonic()
        .with_endpoint(endpoint.clone())
        .with_timeout(EXPORT_TIMEOUT)
        .build()?;
    let metrics = opentelemetry_otlp::MetricExporter::builder()
        .with_tonic()
        .with_endpoint(endpoint.clone())
        .with_timeout(EXPORT_TIMEOUT)
        .build()?;
    let logs = opentelemetry_otlp::LogExporter::builder()
        .with_tonic()
        .with_endpoint(endpoint)
        .with_timeout(EXPORT_TIMEOUT)
        .build()?;
    let capture_errors = sentry.is_some();
    let mut guard = providers(resource, spans, metrics, logs);
    guard.sentry = sentry;
    guard.install(config.service_name, capture_errors)
}

fn start_sentry(config: &TelemetryConfig, dsn: &str) -> Option<::sentry::ClientInitGuard> {
    let Ok(dsn) = dsn.parse() else {
        eprintln!(
            "telemetry: the Sentry DSN of {} is invalid; Sentry stays off",
            config.service_name
        );
        return None;
    };
    let mut options = crate::sentry::client_options(config);
    options.dsn = Some(dsn);
    Some(::sentry::init(options))
}

/// Same pipeline as [`init`], exporting to in-memory exporters. `ERROR`
/// events reach whichever Sentry client the current hub holds, such as the
/// one `sentry::test` binds.
#[cfg(feature = "testing")]
pub struct TestTelemetry {
    pub spans: InMemorySpanExporter,
    pub metrics: InMemoryMetricExporter,
    pub logs: InMemoryLogExporter,
    guard: TelemetryGuard,
}

#[cfg(feature = "testing")]
impl TestTelemetry {
    /// Exports everything recorded so far to the in-memory exporters.
    ///
    /// # Panics
    ///
    /// Panics when a provider fails to flush.
    pub fn flush(&self) {
        self.guard.tracer.force_flush().expect("flush spans");
        self.guard.meter.force_flush().expect("flush metrics");
        self.guard.logger.force_flush().expect("flush logs");
    }
}

/// # Panics
///
/// Panics when the process already has a global `tracing` subscriber.
#[cfg(feature = "testing")]
#[must_use]
#[expect(clippy::needless_pass_by_value, reason = "same signature as `init`")]
pub fn init_for_test(config: TelemetryConfig) -> TestTelemetry {
    let spans = InMemorySpanExporter::default();
    let metrics = InMemoryMetricExporter::default();
    let logs = InMemoryLogExporter::default();
    let guard = providers(
        resource(&config),
        spans.clone(),
        metrics.clone(),
        logs.clone(),
    )
    .install(config.service_name, true)
    .expect("install telemetry once per test process");
    TestTelemetry {
        spans,
        metrics,
        logs,
        guard,
    }
}

fn resource(config: &TelemetryConfig) -> Resource {
    Resource::builder()
        .with_service_name(config.service_name)
        .with_attributes([
            KeyValue::new("service.version", config.service_version),
            KeyValue::new("deployment.environment.name", config.environment.as_str()),
        ])
        .build()
}

/// The one place where the three providers are built, for [`init`] and its
/// in-memory twin alike: both get the same processors and sampler, and every
/// metric view registered here applies to both.
fn providers(
    resource: Resource,
    spans: impl SpanExporter + 'static,
    metrics: impl PushMetricExporter,
    logs: impl LogExporter + 'static,
) -> TelemetryGuard {
    TelemetryGuard {
        // Sampling is decided at the Collector (tail sampling); the SDK keeps every trace.
        tracer: SdkTracerProvider::builder()
            .with_resource(resource.clone())
            .with_sampler(Sampler::ParentBased(Box::new(Sampler::AlwaysOn)))
            .with_batch_exporter(spans)
            .build(),
        meter: SdkMeterProvider::builder()
            .with_resource(resource.clone())
            .with_view(crate::metrics::slo_buckets)
            .with_reader(
                PeriodicReader::builder(metrics)
                    .with_interval(METRIC_EXPORT_INTERVAL)
                    .build(),
            )
            .build(),
        logger: SdkLoggerProvider::builder()
            .with_resource(resource)
            .with_batch_exporter(logs)
            .build(),
        sentry: None,
    }
}

impl TelemetryGuard {
    fn install(
        self,
        service_name: &'static str,
        capture_errors: bool,
    ) -> Result<Self, TelemetryError> {
        tracing_subscriber::registry()
            .with(env_filter())
            .with(
                tracing_opentelemetry::layer()
                    .with_tracer(self.tracer.tracer(service_name))
                    // Source location, thread, target and busy/idle time on
                    // every span cost CPU per request and trace bytes in the
                    // quota, and say nothing a span name and route do not.
                    .with_location(false)
                    .with_threads(false)
                    .with_tracked_inactivity(false)
                    .with_target(false)
                    .with_filter(
                        Targets::new()
                            .with_default(LevelFilter::TRACE)
                            .with_target(SDK_SPANS_OFF, LevelFilter::OFF),
                    ),
            )
            .with(OpenTelemetryTracingBridge::new(&self.logger))
            .with(capture_errors.then(|| {
                ::sentry::integrations::tracing::ErrorLayer::new().with_filter(
                    Targets::new()
                        .with_default(LevelFilter::ERROR)
                        .with_target(OTEL_SDK, LevelFilter::OFF),
                )
            }))
            .try_init()?;
        global::set_text_map_propagator(TraceContextPropagator::new());
        global::set_tracer_provider(self.tracer.clone());
        global::set_meter_provider(self.meter.clone());
        Ok(self)
    }
}

/// `RUST_LOG` when set, `info,sqlx=warn` otherwise; [`ALWAYS_OFF`] is off in both.
fn env_filter() -> EnvFilter {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    ALWAYS_OFF.into_iter().fold(filter, |filter, target| {
        filter.add_directive(format!("{target}=off").parse().expect("valid directive"))
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn config_from(vars: &[(&str, &str)]) -> Result<TelemetryConfig, TelemetryError> {
        let vars: HashMap<_, _> = vars.iter().copied().collect();
        TelemetryConfig::from_vars("api", "1.2.3", |name| {
            vars.get(name).map(ToString::to_string)
        })
    }

    #[test]
    fn from_env_reads_the_service_sentry_dsn() {
        let config = config_from(&[
            ("SERENO_ENV", "prod"),
            ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://127.0.0.1:4317"),
            ("SENTRY_DSN_API", "https://key@o1.ingest.sentry.io/1"),
            ("SENTRY_DSN_WORKER", "https://other@o1.ingest.sentry.io/2"),
        ])
        .unwrap();
        assert_eq!(config.environment, Environment::Prod);
        assert_eq!(config.otlp_endpoint.as_str(), "http://127.0.0.1:4317/");
        assert_eq!(
            config.sentry_dsn.as_deref(),
            Some("https://key@o1.ingest.sentry.io/1")
        );
    }

    #[test]
    fn from_env_treats_an_empty_dsn_as_no_sentry() {
        let config = config_from(&[
            ("SERENO_ENV", "local"),
            ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://127.0.0.1:4317"),
            ("SENTRY_DSN_API", ""),
        ])
        .unwrap();
        assert_eq!(config.sentry_dsn, None);
    }

    #[test]
    fn from_env_rejects_unknown_environments() {
        let error = config_from(&[
            ("SERENO_ENV", "dev"),
            ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://127.0.0.1:4317"),
        ])
        .unwrap_err();
        assert!(matches!(error, TelemetryError::InvalidEnvironment(env) if env == "dev"));
    }

    #[test]
    fn from_env_requires_the_collector_endpoint() {
        let error = config_from(&[("SERENO_ENV", "staging")]).unwrap_err();
        assert!(matches!(
            error,
            TelemetryError::MissingVar("OTEL_EXPORTER_OTLP_ENDPOINT")
        ));
    }

    #[test]
    fn environment_names_round_trip() {
        for environment in [Environment::Local, Environment::Staging, Environment::Prod] {
            assert_eq!(
                environment.as_str().parse::<Environment>().unwrap(),
                environment
            );
        }
    }
}
