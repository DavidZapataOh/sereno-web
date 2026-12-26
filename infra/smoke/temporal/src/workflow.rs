use crate::{SmokeInput, SmokeOutput, activities::SmokeActivities};
use std::time::Duration;
use temporalio_common::protos::temporal::api::common::v1::RetryPolicy;
use temporalio_macros::{workflow, workflow_methods};
use temporalio_sdk::{ActivityOptions, WorkflowContext, WorkflowResult};

#[workflow]
#[derive(Default)]
pub struct SmokeWorkflow;

#[workflow_methods]
impl SmokeWorkflow {
    /// # Errors
    /// The `echo` activity fails after its last attempt.
    #[run]
    pub async fn run(
        ctx: &mut WorkflowContext<Self>,
        input: SmokeInput,
    ) -> WorkflowResult<SmokeOutput> {
        let options = ActivityOptions::with_start_to_close_timeout(Duration::from_secs(10))
            .retry_policy(RetryPolicy {
                maximum_attempts: 3,
                ..RetryPolicy::default()
            })
            .build();
        Ok(ctx
            .execute_activity(SmokeActivities::echo, input, options)
            .await?)
    }
}
