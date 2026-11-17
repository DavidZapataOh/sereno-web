//! Runs against `temporal server start-dev`, the local server Temporal's docs recommend for tests.

use aes_gcm::{Aes256Gcm, Key, aead::Generate};
use smoke_temporal_worker::{
    BoxError, SmokeInput, SmokeRun, WORKFLOW_TYPE, codec::AesGcmCodec, connect, run_and_await,
    worker_options,
};
use std::time::Duration;
use temporalio_client::{Client, UntypedWorkflow, WorkflowFetchHistoryOptions};
use temporalio_common::protos::temporal::api::{
    common::v1::Payload,
    history::v1::{HistoryEvent, history_event::Attributes},
};
use temporalio_sdk::{Runtime, Worker, runtime::RuntimeOptions};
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

/// Runs a worker in-process until the workflow completes, then shuts it down.
async fn run_smoke(client: &Client, message: &str) -> Result<SmokeRun, BoxError> {
    let runtime = Runtime::from_current_tokio(RuntimeOptions::default())?;
    let mut worker = Worker::new(&runtime, client.clone(), worker_options()?)?;
    let shutdown = worker.shutdown_handle();
    let input = SmokeInput {
        message: message.to_owned(),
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
