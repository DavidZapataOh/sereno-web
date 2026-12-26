use crate::{SmokeInput, SmokeOutput, activities::SmokeActivities};
use std::time::Duration;
use temporalio_common::protos::temporal::api::common::v1::RetryPolicy;
use temporalio_macros::{workflow, workflow_methods};
use temporalio_sdk::{ActivityOptions, SyncWorkflowContext, WorkflowContext, WorkflowResult};

#[workflow]
#[derive(Default)]
pub struct SmokeWorkflow {
    released: bool,
}

#[workflow_methods]
impl SmokeWorkflow {
    /// With `hold` set, waits for the `release` signal first: a long-lived run, as worker
    /// versioning drills need.
    ///
    /// # Errors
    /// The `echo` activity fails after its last attempt.
    #[run]
    pub async fn run(
        ctx: &mut WorkflowContext<Self>,
        input: SmokeInput,
    ) -> WorkflowResult<SmokeOutput> {
        if input.hold {
            ctx.wait_condition(|workflow| workflow.released).await?;
        }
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

    #[signal]
    pub fn release(&mut self, _ctx: &mut SyncWorkflowContext<Self>) {
        self.released = true;
    }
}
