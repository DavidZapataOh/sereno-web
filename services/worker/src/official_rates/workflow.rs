//! The load as a Temporal workflow, started every hour by a schedule.

use std::{sync::Arc, time::Duration};

use common::Currency;
use store::{Store, StoreError};
use telemetry::metrics;
use temporalio_client::{
    Client, RpcOptions,
    schedules::{
        CreateScheduleOptions, ScheduleAction, ScheduleError, ScheduleIntervalSpec,
        ScheduleOverlapPolicy, ScheduleSpec,
    },
    tonic::Code,
};
use temporalio_common::{
    error::ApplicationErrorCategory, protos::temporal::api::common::v1::RetryPolicy,
};
use temporalio_macros::{activities, workflow, workflow_methods};
use temporalio_sdk::{
    ActivityOptions, ApplicationFailure, WorkflowContext, WorkflowResult,
    activities::{ActivityContext, ActivityError},
};
use time::{Date, OffsetDateTime, UtcOffset, macros::offset};

use super::{FIRST_DAY, LoadError, SourceError, Sources, load};
use crate::temporal::TASK_QUEUE;

pub const SCHEDULE_ID: &str = "official-rates";
const OVERLAP: ScheduleOverlapPolicy = ScheduleOverlapPolicy::TerminateOther;
/// Colombia has no daylight saving time.
const COLOMBIA: UtcOffset = offset!(-5);

/// Loads the official rates that are missing.
#[workflow]
#[derive(Default)]
pub struct OfficialRates;

#[workflow_methods]
impl OfficialRates {
    /// # Errors
    /// Fails when the load does; the next hour starts another.
    #[run]
    pub async fn run(ctx: &mut WorkflowContext<Self>) -> WorkflowResult<()> {
        let options = ActivityOptions::with_start_to_close_timeout(Duration::from_mins(10))
            .retry_policy(RetryPolicy {
                initial_interval: Duration::from_mins(1).try_into().ok(),
                maximum_attempts: 3,
                ..RetryPolicy::default()
            })
            .build();
        Ok(ctx
            .execute_activity(OfficialRatesActivities::load_official_rates, (), options)
            .await?)
    }
}

pub struct OfficialRatesActivities {
    pub store: Store,
    pub sources: Sources,
}

#[activities]
impl OfficialRatesActivities {
    /// # Errors
    /// Fails when the load does, after reporting until when there are rates.
    #[activity]
    pub async fn load_official_rates(
        self: Arc<Self>,
        _ctx: ActivityContext,
        (): (),
    ) -> Result<(), ActivityError> {
        let today = OffsetDateTime::now_utc().to_offset(COLOMBIA).date();
        let loaded = load(&self.store, &self.sources, today).await;
        let complete = self
            .store
            .official_rates_complete_until(Currency::USD, Currency::COP, FIRST_DAY)
            .await
            .map_err(|error| failure(error.into()))?;
        if let Some(day) = complete {
            metrics::official_rate_ends().record(end_of(day), &[]);
        }
        loaded.map_err(failure)
    }
}

/// The Unix time at which `day` ends in Colombia.
#[allow(clippy::cast_precision_loss, reason = "exact below 2^53 seconds")]
fn end_of(day: Date) -> f64 {
    let next = day.next_day().unwrap_or(day);
    next.midnight().assume_offset(COLOMBIA).unix_timestamp() as f64
}

/// What the sources do is not a fault of this build: those failures stay out
/// of its failure rate, and the ones a person must look at are logged as
/// errors.
fn failure(error: LoadError) -> ActivityError {
    let (retry, benign) = match &error {
        LoadError::Source(SourceError::Unreachable { .. } | SourceError::Refused { .. }) => {
            tracing::warn!(%error, "official rates not loaded");
            (true, true)
        }
        // Tomorrow's rate can reach the list before the authority's service.
        LoadError::Uncertified { .. } => {
            tracing::warn!(%error, "official rates not loaded");
            (false, true)
        }
        LoadError::Store(StoreError::RateConflict { .. }) => {
            tracing::error!(%error, "official rates not loaded");
            (false, true)
        }
        LoadError::Store(_) => {
            tracing::error!(%error, "official rates not loaded");
            (true, false)
        }
        _ => {
            tracing::error!(%error, "official rates not loaded");
            (false, true)
        }
    };
    let category = if benign {
        ApplicationErrorCategory::Benign
    } else {
        ApplicationErrorCategory::Unspecified
    };
    ActivityError::application(
        ApplicationFailure::builder(error)
            .non_retryable(!retry)
            .category(category)
            .build(),
    )
}

/// Creates the hourly schedule, or brings the one there is up to date. A run
/// still open an hour later is replaced: it may be waiting for a build that
/// no longer runs, and loading again does no harm.
///
/// # Errors
/// Returns an error when Temporal refuses it.
pub async fn ensure_schedule(client: &Client) -> Result<(), ScheduleError> {
    let spec = ScheduleSpec::builder()
        .intervals(vec![ScheduleIntervalSpec::new(
            Duration::from_hours(1),
            Some(Duration::from_mins(7)),
        )])
        .build();
    let action = ScheduleAction::start_workflow(OfficialRates::run, (), TASK_QUEUE, SCHEDULE_ID);
    let created = client
        .create_schedule(
            SCHEDULE_ID,
            CreateScheduleOptions::builder()
                .action(action.clone())
                .spec(spec.clone())
                .overlap_policy(OVERLAP)
                .trigger_immediately(true)
                .build(),
        )
        .await;
    match created {
        Err(ScheduleError::Rpc(status)) if status.code() == Code::AlreadyExists => {
            let schedule = client.get_schedule_handle(SCHEDULE_ID);
            let mut attempts = 0;
            loop {
                let (spec, action) = (spec.clone(), action.clone());
                let updated = schedule
                    .update(
                        |schedule| {
                            schedule
                                .set_spec(spec)
                                .set_action(action)
                                .set_overlap_policy(OVERLAP);
                        },
                        RpcOptions::default(),
                    )
                    .await;
                attempts += 1;
                match updated {
                    // Another process updated it since it was read.
                    Err(ScheduleError::Rpc(status))
                        if status.code() == Code::FailedPrecondition && attempts < 5 => {}
                    updated => return updated,
                }
            }
        }
        created => created.map(drop),
    }
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    #[test]
    #[allow(clippy::float_cmp, reason = "whole seconds")]
    fn a_rate_ends_at_midnight_in_colombia() {
        // 2026-12-29 05:00 UTC.
        assert_eq!(end_of(date!(2026 - 12 - 28)), 1_798_520_400.0);
    }
}
