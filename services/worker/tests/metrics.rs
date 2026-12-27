//! The metrics the alerts `worker-activity-failure-rate` and
//! `official-rate-missing` read (`infra/modules/observability/alerting.tf`),
//! as the Collector exports them. Needs a Docker daemon.

#[path = "../../../crates/telemetry/tests/collector/mod.rs"]
mod collector;
mod fake_sources;
mod temporal_server;

use std::time::Duration;

use common::Currency::{COP, USD};
use ledger::{Rate, RateSource};
use serde_json::Value;
use store::{
    RateResponse, Store,
    testing::{database, pool_as},
};
use telemetry::TelemetryConfig;
use temporalio_client::{Client, RpcOptions, UntypedWorkflow, WorkflowDescribeOptions};
use temporalio_sdk::{Runtime, Worker};
use time::{OffsetDateTime, macros::date};
use tokio::time::{sleep, timeout};
use worker::{
    official_rates::{OfficialRatesActivities, SCHEDULE_ID, ensure_schedule},
    temporal::{runtime_options, worker_options},
};

use collector::{Collector, Signal, visit};

/// Every exported metric with its unit, and the resource it came from.
fn metrics(exported: &[Value]) -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    for line in exported {
        visit(line, &mut |object| {
            let Some(resource) = object.get("resource") else {
                return;
            };
            let resource = resource.to_string();
            visit(&object["scopeMetrics"], &mut |metric| {
                if let (Some(Value::String(name)), Some(unit)) = (
                    metric.get("name"),
                    metric.get("unit").map_or(Some(""), Value::as_str),
                ) {
                    found.push((name.clone(), unit.to_owned(), resource.clone()));
                }
            });
        });
    }
    found
}

/// Returns once the scheduled run's activity waits for another attempt.
async fn first_failure(client: &Client) {
    let schedule = client.get_schedule_handle(SCHEDULE_ID);
    loop {
        let description = schedule
            .describe(RpcOptions::default())
            .await
            .expect("describe");
        if let Some(run) = description.recent_actions().first() {
            let run = client
                .get_workflow_handle::<UntypedWorkflow>(&run.workflow_id)
                .describe(WorkflowDescribeOptions::default())
                .await
                .expect("describe");
            let mut pending = run.raw().pending_activities.iter();
            if pending.any(|activity| activity.attempt > 1) {
                return;
            }
        }
        sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failing_build_and_the_last_rate_reach_the_collector() {
    let ((_temporal, client), (_postgres, admin), (sources, world), collector) = tokio::join!(
        temporal_server::temporal_server(),
        database(1),
        fake_sources::serve(),
        Collector::start("100", "2000"),
    );
    let telemetry = TelemetryConfig {
        service_name: "worker",
        service_version: "b1ef157",
        ..collector.telemetry_config().await
    };
    let options =
        runtime_options(Some(&telemetry), Duration::from_secs(1)).expect("runtime options");
    let guard = telemetry::init(telemetry).expect("telemetry");

    // One rate saved, and an activity whose user may not save the next.
    let day = date!(1991 - 12 - 02);
    let rate = Rate {
        base: USD,
        quote: COP,
        day,
        value: "643.42".parse().expect("a rate"),
    };
    let response = RateResponse {
        source: RateSource::Superfinanciera,
        url: "https://example.com".to_owned(),
        body: "643.42".to_owned(),
        fetched_at: OffsetDateTime::now_utc(),
    };
    Store::new(pool_as(&admin, "app_worker", 1).await)
        .record_official_rates(&[rate], &response)
        .await
        .expect("save");
    world.lock().expect("not poisoned").listed =
        Some(vec![(day, OffsetDateTime::now_utc().date(), "643.42")]);
    let activities = OfficialRatesActivities {
        store: Store::new(pool_as(&admin, "app_api", 1).await),
        sources,
    };

    ensure_schedule(&client).await.expect("schedule");
    let runtime = Runtime::from_current_tokio(options).expect("runtime");
    let mut worker = Worker::new(
        &runtime,
        client.clone(),
        worker_options(activities, None).expect("options"),
    )
    .expect("worker");
    let shutdown = worker.shutdown_handle();
    let failed = async {
        let failed = timeout(Duration::from_secs(60), first_failure(&client)).await;
        shutdown();
        failed.expect("the first attempt fails");
    };
    let (ran, ()) = tokio::join!(worker.run(), failed);
    ran.expect("worker run");
    // The service's own metrics leave when it is dropped.
    drop(guard);

    let expected = [
        ("temporal_activity_execution_failed", ""),
        ("temporal_activity_execution_latency", "s"),
        ("official_rate_ends", "s"),
    ];
    let exported = collector
        .wait_for(Signal::Metrics, |exported| {
            let found = metrics(exported);
            expected
                .iter()
                .all(|(name, _)| found.iter().any(|(found, ..)| found == name))
        })
        .await;
    for (name, unit) in expected {
        let (_, found, resource) = metrics(&exported)
            .into_iter()
            .find(|(found, ..)| found == name)
            .expect("exported");
        assert_eq!(found, unit, "{name}");
        for value in ["worker", "b1ef157", "deployment.environment.name", "local"] {
            assert!(resource.contains(value), "{name}: {resource}");
        }
    }
}
