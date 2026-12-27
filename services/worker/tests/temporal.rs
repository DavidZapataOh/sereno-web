//! The worker against Temporal's development server. Needs a Docker daemon.

mod fake_sources;
mod temporal_server;

use std::{env, fs, time::Duration};

use common::Currency::{COP, USD};
use prost::Message as _;
use store::{
    Store,
    testing::{database, pool_as},
};
use temporalio_client::{
    Client, RpcOptions, UntypedWorkflow, WorkflowFetchHistoryOptions, WorkflowHistory,
    schedules::ScheduleOverlapPolicy,
};
use temporalio_common::protos::temporal::api::{
    enums::v1::ScheduleOverlapPolicy as OverlapPolicy,
    history::v1::{History, HistoryEvent, history_event::Attributes},
};
use temporalio_sdk::{Runtime, Worker, runtime::RuntimeOptions};
use time::{Date, OffsetDateTime, macros::date};
use tokio::time::{sleep, timeout};
use worker::{
    official_rates::{FIRST_DAY, OfficialRatesActivities, SCHEDULE_ID, ensure_schedule},
    temporal::worker_options,
};

use fake_sources::{Periods, serve};
use temporal_server::temporal_server;

/// Lets the schedule start the workflow with `listed` and `certified`
/// published, and returns the last day saved and the closed run's events.
async fn scheduled_run(listed: Periods, certified: Periods) -> (Option<Date>, Vec<HistoryEvent>) {
    let ((_temporal, client), (_postgres, admin), (sources, world)) =
        tokio::join!(temporal_server(), database(1), serve());
    {
        let mut world = world.lock().expect("not poisoned");
        (world.listed, world.certified) = (Some(listed), Some(certified));
    }
    let store = Store::new(pool_as(&admin, "app_worker", 2).await);
    // A worker that starts again finds the schedule there.
    ensure_schedule(&client).await.expect("create");
    ensure_schedule(&client).await.expect("update");

    let runtime = Runtime::from_current_tokio(RuntimeOptions::default()).expect("runtime");
    let activities = OfficialRatesActivities {
        store: store.clone(),
        sources,
    };
    let mut worker = Worker::new(
        &runtime,
        client.clone(),
        worker_options(activities, None).expect("options"),
    )
    .expect("worker");
    let shutdown = worker.shutdown_handle();
    let events = async {
        let events = timeout(Duration::from_secs(60), closed_run(&client)).await;
        shutdown();
        events.expect("the scheduled run closes")
    };
    let (ran, events) = tokio::join!(worker.run(), events);
    ran.expect("worker run");
    let last = store
        .official_rates_complete_until(USD, COP, FIRST_DAY)
        .await
        .expect("read");
    (last, events)
}

/// The events of the schedule's first run once it closes.
async fn closed_run(client: &Client) -> Vec<HistoryEvent> {
    let schedule = client.get_schedule_handle(SCHEDULE_ID);
    loop {
        let description = schedule
            .describe(RpcOptions::default())
            .await
            .expect("describe");
        if let Some(run) = description.recent_actions().first() {
            let events = client
                .get_workflow_handle::<UntypedWorkflow>(&run.workflow_id)
                .fetch_history(WorkflowFetchHistoryOptions::default())
                .into_events()
                .await
                .expect("history");
            if matches!(
                events.last().and_then(|event| event.attributes.as_ref()),
                Some(
                    Attributes::WorkflowExecutionCompletedEventAttributes(_)
                        | Attributes::WorkflowExecutionFailedEventAttributes(_)
                )
            ) {
                return events;
            }
        }
        sleep(Duration::from_millis(200)).await;
    }
}

/// With `RECORD_HISTORIES` set, keeps the run for `tests/replay.rs`.
async fn record(name: &str, events: &[HistoryEvent]) {
    if env::var_os("RECORD_HISTORIES").is_some() {
        let history = WorkflowHistory::from(History {
            events: events.to_vec(),
        });
        let json = history.to_json().await.expect("encode");
        let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/temporal-histories");
        fs::write(format!("{directory}/{name}.json"), json).expect("write");
    }
}

const FIRST: Date = date!(1991 - 12 - 02);

fn today() -> Date {
    OffsetDateTime::now_utc().date()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_schedule_loads_the_rates() {
    let published: Periods = vec![(FIRST, today(), "3386.6")];
    let (last, events) = scheduled_run(published.clone(), published).await;
    record("official-rates-loaded", &events).await;
    assert!(matches!(
        events.last().and_then(|event| event.attributes.as_ref()),
        Some(Attributes::WorkflowExecutionCompletedEventAttributes(_))
    ));
    assert_eq!(last, Some(today()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disagreement_fails_once_and_its_details_are_sealed() {
    let (last, events) = scheduled_run(
        vec![(FIRST, today(), "3386.6")],
        vec![(FIRST, today(), "3386.7")],
    )
    .await;
    record("official-rates-disagreement", &events).await;
    let failures: Vec<_> = events
        .iter()
        .filter_map(|event| match event.attributes.as_ref()? {
            Attributes::ActivityTaskFailedEventAttributes(failed) => failed.failure.as_ref(),
            Attributes::WorkflowExecutionFailedEventAttributes(failed) => failed.failure.as_ref(),
            _ => None,
        })
        .collect();
    assert_eq!(failures.len(), 2, "one attempt, and the workflow");
    for failure in failures {
        let sealed = failure.encoded_attributes.as_ref().expect("sealed");
        assert_eq!(sealed.metadata["encoding"], b"binary/encrypted");
    }
    for event in &events {
        let bytes = event.encode_to_vec();
        assert!(
            !bytes.windows(8).any(|text| text == b"disagree"),
            "event {} tells it in clear",
            event.event_id
        );
    }
    assert_eq!(last, None);
}

/// Under the default policy, a run pinned to a build that was rolled back
/// would keep every later one from starting.
#[tokio::test(flavor = "multi_thread")]
async fn a_schedule_from_an_older_build_replaces_a_stranded_run_too() {
    let (_temporal, client) = temporal_server().await;
    ensure_schedule(&client).await.expect("create");
    let schedule = client.get_schedule_handle(SCHEDULE_ID);
    let policy = async || {
        let description = schedule.describe(RpcOptions::default()).await;
        let update = description.expect("describe").into_update();
        let policies = update.raw().policies.expect("policies");
        policies.overlap_policy()
    };
    assert_eq!(policy().await, OverlapPolicy::TerminateOther);
    schedule
        .update(
            |schedule| {
                schedule.set_overlap_policy(ScheduleOverlapPolicy::Skip);
            },
            RpcOptions::default(),
        )
        .await
        .expect("an older build's policy");
    assert_eq!(policy().await, OverlapPolicy::Skip);
    ensure_schedule(&client).await.expect("update");
    assert_eq!(policy().await, OverlapPolicy::TerminateOther);
}
