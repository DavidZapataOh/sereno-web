mod event;
mod rotation;
mod temporal;

use lambda_runtime::{Error, LambdaEvent, service_fn};

use crate::{
    event::RotationEvent,
    rotation::{Rotator, Settings},
    temporal::TemporalCloud,
};

#[tokio::main]
async fn main() -> Result<(), Error> {
    lambda_runtime::tracing::init_default_subscriber();
    let settings = Settings::from_env()?;
    let aws = aws_config::load_from_env().await;
    let rotator = Rotator::new(
        aws_sdk_secretsmanager::Client::new(&aws),
        TemporalCloud::http_client()?,
        settings,
    );
    let rotator = &rotator;
    lambda_runtime::run(service_fn(
        move |event: LambdaEvent<RotationEvent>| async move {
            rotator.rotate(&event.payload).await
        },
    ))
    .await
}
