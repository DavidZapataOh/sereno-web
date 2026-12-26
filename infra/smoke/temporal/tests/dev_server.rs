//! Runs against `temporal server start-dev`, the local server Temporal's docs recommend for tests.

use aes_gcm::{Aes256Gcm, Key, aead::Generate};
use prost::Message;
use smoke_temporal_worker::{
    BoxError, SmokeInput, SmokeRun, WORKFLOW_TYPE, codec::AesGcmCodec, connect, run_and_await,
    worker_options,
};
use std::time::Duration;
use temporalio_client::{
    Client, UntypedWorkflow, WorkflowFetchHistoryOptions, WorkflowGetResultOptions,
    WorkflowStartOptions,
};
use temporalio_common::protos::temporal::api::{
    common::v1::{Payload, RetryPolicy},
    failure::v1::Failure,
    history::v1::{HistoryEvent, history_event::Attributes},
};
use temporalio_macros::{activities, workflow, workflow_methods};
use temporalio_sdk::{
    ActivityOptions, ApplicationFailure, Runtime, Worker, WorkerOptions, WorkflowContext,
    WorkflowResult,
    activities::{ActivityContext, ActivityError},
    runtime::RuntimeOptions,
};
use zeroize::Zeroizing;

const DEV_SERVER: &str = "http://localhost:7233";

#[tokio::test(flavor = "multi_thread")]
async fn smoke_workflow_round_trips_on_dev_server() -> Result<(), BoxError> {
    let codec = AesGcmCodec::new(Zeroizing::new(random_key()), "smoke-test".to_owned());
    let client = connect(DEV_SERVER, "default", None, codec).await?;

    let run = run_smoke(&client, "ping").await?;
    assert_eq!(run.result.echoed, "echo: ping");

    let events = client
        .get_workflow_handle::<UntypedWorkflow>(run.workflow_id)
        .fetch_history(WorkflowFetchHistoryOptions::default())
        .into_events()
        .await?;
    let started_type = events
        .iter()
        .find_map(|event| match event.attributes.as_ref()? {
            Attributes::WorkflowExecutionStartedEventAttributes(a) => a.workflow_type.clone(),
            _ => None,
        });
    assert_eq!(started_type.map(|t| t.name).as_deref(), Some(WORKFLOW_TYPE));

    let payloads = recorded_payloads(&events);
    assert_eq!(payloads.len(), 4, "workflow and activity input and result");
    for payload in payloads {
        assert_eq!(payload.metadata["encoding"], b"binary/encrypted");
        assert!(!payload.data.windows(4).any(|w| w == b"ping"));
    }
    Ok(())
}

const FAILURE_QUEUE: &str = "smoke-failure";
const FAILURE_REASON: &str = "balance of account 4417 is 9,302,118";

pub struct FailingActivities;

#[activities]
impl FailingActivities {
    /// # Errors
    /// Always: a non-retryable failure whose message stands in for private data.
    #[activity]
    pub fn reject(_ctx: ActivityContext, _input: String) -> Result<String, ActivityError> {
        Err(ActivityError::application(
            ApplicationFailure::non_retryable(FAILURE_REASON),
        ))
    }
}

#[workflow]
#[derive(Default)]
pub struct FailingWorkflow;

#[workflow_methods]
impl FailingWorkflow {
    /// # Errors
    /// Always, with the activity failure as its cause.
    #[run]
    pub async fn run(ctx: &mut WorkflowContext<Self>, input: String) -> WorkflowResult<String> {
        let options = ActivityOptions::with_start_to_close_timeout(Duration::from_secs(10))
            .retry_policy(RetryPolicy {
                maximum_attempts: 1,
                ..RetryPolicy::default()
            })
            .build();
        Ok(ctx
            .execute_activity(FailingActivities::reject, input, options)
            .await?)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn failure_details_are_not_stored_in_clear() -> Result<(), BoxError> {
    let codec = AesGcmCodec::new(Zeroizing::new(random_key()), "smoke-test".to_owned());
    let client = connect(DEV_SERVER, "default", None, codec).await?;
    let runtime = Runtime::from_current_tokio(RuntimeOptions::default())?;
    let options = WorkerOptions::new(FAILURE_QUEUE)
        .register_workflow::<FailingWorkflow>()?
        .register_activities(FailingActivities)
        .build();
    let mut worker = Worker::new(&runtime, client.clone(), options)?;
    let shutdown = worker.shutdown_handle();
    let workflow_id = format!("smoke-failure-{}", uuid::Uuid::new_v4());
    let start = async {
        let outcome = tokio::time::timeout(Duration::from_secs(30), async {
            let handle = client
                .start_workflow(
                    FailingWorkflow::run,
                    "ping".to_owned(),
                    WorkflowStartOptions::new(FAILURE_QUEUE, workflow_id.clone()).build(),
                )
                .await?;
            Ok::<_, BoxError>(handle.get_result(WorkflowGetResultOptions::default()).await)
        })
        .await;
        shutdown();
        outcome
    };
    let (worker_result, outcome) = tokio::join!(worker.run(), start);
    worker_result?;
    assert!(outcome??.is_err(), "the workflow must fail");

    let events = client
        .get_workflow_handle::<UntypedWorkflow>(workflow_id)
        .fetch_history(WorkflowFetchHistoryOptions::default())
        .into_events()
        .await?;
    let failures: Vec<&Failure> = events
        .iter()
        .filter_map(|event| match event.attributes.as_ref()? {
            Attributes::ActivityTaskFailedEventAttributes(a) => a.failure.as_ref(),
            Attributes::WorkflowExecutionFailedEventAttributes(a) => a.failure.as_ref(),
            _ => None,
        })
        .collect();
    assert_eq!(failures.len(), 2, "activity and workflow failure");
    for failure in failures {
        let encoded = failure
            .encoded_attributes
            .as_ref()
            .ok_or("failure attributes are not encoded")?;
        assert_eq!(encoded.metadata["encoding"], b"binary/encrypted");
    }
    let reason = FAILURE_REASON.as_bytes();
    for event in &events {
        let bytes = event.encode_to_vec();
        assert!(
            !bytes.windows(reason.len()).any(|w| w == reason),
            "event {} stores the failure reason in clear",
            event.event_id
        );
    }
    Ok(())
}

/// Runs a worker in-process until the workflow completes, then shuts it down.
async fn run_smoke(client: &Client, message: &str) -> Result<SmokeRun, BoxError> {
    let runtime = Runtime::from_current_tokio(RuntimeOptions::default())?;
    let mut worker = Worker::new(&runtime, client.clone(), worker_options(None)?)?;
    let shutdown = worker.shutdown_handle();
    let input = SmokeInput {
        message: message.to_owned(),
        hold: false,
    };
    let start = async {
        let run = tokio::time::timeout(Duration::from_secs(30), run_and_await(client, input)).await;
        shutdown();
        run
    };
    let (worker_result, run) = tokio::join!(worker.run(), start);
    worker_result?;
    run?
}

fn recorded_payloads(events: &[HistoryEvent]) -> Vec<Payload> {
    events
        .iter()
        .filter_map(|event| match event.attributes.as_ref()? {
            Attributes::WorkflowExecutionStartedEventAttributes(a) => a.input.clone(),
            Attributes::ActivityTaskScheduledEventAttributes(a) => a.input.clone(),
            Attributes::ActivityTaskCompletedEventAttributes(a) => a.result.clone(),
            Attributes::WorkflowExecutionCompletedEventAttributes(a) => a.result.clone(),
            _ => None,
        })
        .flat_map(|payloads| payloads.payloads)
        .collect()
}

fn random_key() -> [u8; 32] {
    Key::<Aes256Gcm>::generate().into()
}
