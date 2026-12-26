use crate::{SmokeInput, SmokeOutput};
use temporalio_macros::activities;
use temporalio_sdk::activities::{ActivityContext, ActivityError};

pub struct SmokeActivities;

#[activities]
impl SmokeActivities {
    /// # Errors
    /// Never fails; the signature is the SDK's activity contract.
    #[activity]
    pub fn echo(
        _ctx: ActivityContext,
        SmokeInput { message, .. }: SmokeInput,
    ) -> Result<SmokeOutput, ActivityError> {
        Ok(SmokeOutput {
            echoed: format!("echo: {message}"),
        })
    }
}
