//! The connection to Temporal and what this worker runs on it.

use std::{
    cell::RefCell, collections::HashMap, error::Error, str::FromStr as _, sync::Arc, time::Duration,
};

use opentelemetry::Context;
use telemetry::{TelemetryConfig, temporal};
use temporalio_client::{Client, ClientOptions, Connection, ConnectionOptions, TlsOptions};
use temporalio_common::{
    data_converters::{DataConverter, DefaultFailureConverter, PayloadConverter},
    telemetry::{OtelCollectorOptions, TelemetryOptions, build_otlp_metric_exporter},
    worker::{VersioningBehavior, WorkerDeploymentOptions, WorkerDeploymentVersion},
};
use temporalio_sdk::{
    WorkerOptions, WorkflowRegistrationError,
    interceptors::{ActivityInboundInterceptor, ExecuteActivityInput, ExecuteActivityOutput, Next},
    runtime::RuntimeOptions,
    workflow_interceptors::{
        CancellableWorkflowOutboundFuture, ExecuteWorkflowInput, ExecuteWorkflowResult,
        ScheduleActivityInput, ScheduleActivityResult, WorkflowInterceptor,
        WorkflowInterceptorConstructor, WorkflowInterceptorContext, WorkflowInterceptorFuture,
        WorkflowNext,
    },
};
use tracing::Instrument as _;
use url::Url;

use crate::{
    codec::AesGcmCodec,
    config::Deployment,
    official_rates::{OfficialRates, OfficialRatesActivities},
};

pub const TASK_QUEUE: &str = "sereno";

pub type BoxError = Box<dyn Error + Send + Sync>;

/// Connects with every payload and failure sealed by `codec`.
///
/// # Errors
/// Returns an error when an API key would travel without TLS or Temporal
/// cannot be reached.
pub async fn connect(
    address: &str,
    namespace: &str,
    api_key: Option<&str>,
    codec: AesGcmCodec,
) -> Result<Client, BoxError> {
    // Temporal Cloud gives its addresses without a scheme.
    let url = if address.contains("://") {
        Url::from_str(address)?
    } else {
        Url::from_str(&format!("https://{address}"))?
    };
    if api_key.is_some() && url.scheme() != "https" {
        return Err("an API key only travels over TLS: the address must use https".into());
    }
    // https://docs.temporal.io/develop/rust/client/temporal-client
    let connection = Connection::connect(
        ConnectionOptions::new(url)
            .maybe_api_key(api_key.map(str::to_owned))
            // An API key does not turn TLS on by itself.
            .maybe_tls_options(api_key.map(|_| TlsOptions::default()))
            .build(),
    )
    .await?;
    let converter = DataConverter::new(
        PayloadConverter::default(),
        // Moves messages and stack traces into a payload, for the codec to seal.
        DefaultFailureConverter::new(true),
        codec,
    );
    Ok(Client::new(
        connection,
        ClientOptions::new(namespace)
            .data_converter(converter)
            .build(),
    )?)
}

/// Every workflow and activity of this worker. With a `deployment` its
/// workflows stay on the version that started them.
///
/// # Errors
/// Returns an error when the SDK rejects a workflow's definition.
pub fn worker_options(
    official_rates: OfficialRatesActivities,
    deployment: Option<Deployment>,
) -> Result<WorkerOptions, WorkflowRegistrationError> {
    Ok(WorkerOptions::new(TASK_QUEUE)
        .register_workflow::<OfficialRates>()?
        .register_activities(official_rates)
        .workflow_interceptor(workflow_tracing())
        .activity_inbound_interceptor(ActivityTracing)
        .maybe_deployment_options(deployment.map(|Deployment { name, build_id }| {
            WorkerDeploymentOptions::new(
                WorkerDeploymentVersion::builder()
                    .deployment_name(name)
                    .build_id(build_id)
                    .build(),
            )
            .use_worker_versioning(true)
            .default_versioning_behavior(VersioningBehavior::Pinned)
            .build()
        }))
        .build())
}

/// The SDK's own metrics, sent to the Collector `every` so often beside the
/// service's. The
/// alert `worker-activity-failure-rate` reads them by build.
///
/// # Errors
/// Returns an error when the exporter cannot be built.
pub fn runtime_options(
    telemetry: Option<&TelemetryConfig>,
    every: Duration,
) -> Result<RuntimeOptions, BoxError> {
    let Some(config) = telemetry else {
        return Ok(RuntimeOptions::default());
    };
    let resource = [
        ("service.name", config.service_name),
        ("service.version", config.service_version),
        ("deployment.environment.name", config.environment.as_str()),
    ];
    let meter = build_otlp_metric_exporter(
        OtelCollectorOptions::builder()
            .url(config.otlp_endpoint.clone())
            .metric_periodicity(every)
            .use_seconds_for_durations(true)
            .global_tags(HashMap::from(
                resource.map(|(key, value)| (key.to_owned(), value.to_owned())),
            ))
            .build(),
    )?;
    Ok(RuntimeOptions::builder()
        .telemetry_options(
            TelemetryOptions::builder()
                .metrics(Arc::new(meter) as Arc<_>)
                // The resource already names the service.
                .attach_service_name(false)
                .build(),
        )
        .build()?)
}

fn workflow_tracing() -> WorkflowInterceptorConstructor {
    WorkflowInterceptorConstructor::new(|_| WorkflowTracing::default())
}

/// Hands the trace a workflow started with to the activities it schedules.
#[derive(Default)]
struct WorkflowTracing {
    context: RefCell<Context>,
}

impl WorkflowInterceptor for WorkflowTracing {
    fn execute<'a>(
        &'a self,
        ctx: WorkflowInterceptorContext,
        input: ExecuteWorkflowInput,
        next: WorkflowNext<
            'a,
            ExecuteWorkflowInput,
            WorkflowInterceptorFuture<'a, ExecuteWorkflowResult>,
        >,
    ) -> WorkflowInterceptorFuture<'a, ExecuteWorkflowResult> {
        *self.context.borrow_mut() = temporal::workflow_context(
            ctx.workflow_type(),
            input.headers(),
            ctx.is_replaying_history_events(),
        );
        next.run(input)
    }

    fn schedule_activity(
        &self,
        _ctx: WorkflowInterceptorContext,
        mut input: ScheduleActivityInput,
        next: WorkflowNext<
            'static,
            ScheduleActivityInput,
            CancellableWorkflowOutboundFuture<ScheduleActivityResult>,
        >,
    ) -> CancellableWorkflowOutboundFuture<ScheduleActivityResult> {
        input
            .headers_mut()
            .extend(temporal::inject_headers(&self.context.borrow()));
        next.run(input)
    }
}

struct ActivityTracing;

impl ActivityInboundInterceptor for ActivityTracing {
    fn execute_activity<'a>(
        &'a self,
        input: ExecuteActivityInput,
        next: Next<'a, ExecuteActivityInput, ExecuteActivityOutput<'a>>,
    ) -> ExecuteActivityOutput<'a> {
        let span = temporal::activity_span(&input.activity_info().activity_type, input.headers());
        Box::pin(next.run(input).instrument(span))
    }
}

#[cfg(test)]
mod tests {
    use zeroize::Zeroizing;

    use super::*;

    #[tokio::test]
    async fn an_api_key_is_not_sent_in_clear() {
        let codec = AesGcmCodec::new(Zeroizing::new([0; 32]), "sereno/test/codec-key".to_owned());
        let refused = connect("http://localhost:7233", "default", Some("key"), codec).await;
        assert!(refused.is_err_and(|error| error.to_string().contains("TLS")));
    }
}
