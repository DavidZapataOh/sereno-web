use std::process::ExitCode;

use aws_sdk_secretsmanager::error::DisplayErrorContext;
use store::Store;
use telemetry::TelemetryConfig;
use temporalio_sdk::{Runtime, Worker};
use tokio::signal::unix::{SignalKind, signal};
use worker::{
    codec::AesGcmCodec,
    config::{Config, api_key, codec_key, keep_api_key_fresh, secret},
    official_rates::{
        DATOS_ABIERTOS, OfficialRatesActivities, SUPERFINANCIERA, Sources, ensure_schedule,
    },
    temporal::{BoxError, connect, runtime_options, worker_options},
};

/// Per process; two run while a version replaces another.
const DB_CONNECTIONS: u32 = 5;

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("worker: {}", DisplayErrorContext(&*error));
            ExitCode::FAILURE
        }
    }
}

/// Polls until SIGTERM, then lets what is running finish.
async fn run() -> Result<(), BoxError> {
    let config = Config::from_env()?;
    // The alert on a build's failures tells builds apart by this version.
    let build: &'static str = config.deployment.build_id.clone().leak();
    let telemetry = TelemetryConfig::from_env("worker", build)
        .inspect_err(|error| eprintln!("telemetry is off: {error}"))
        .ok();
    let runtime_options = runtime_options(telemetry.as_ref(), telemetry::METRIC_EXPORT_INTERVAL)?;
    // Exports what is left when dropped, after the worker has stopped.
    let _telemetry = telemetry.map(telemetry::init).transpose()?;

    let secrets = aws_sdk_secretsmanager::Client::new(&aws_config::load_from_env().await);
    let codec = AesGcmCodec::new(
        codec_key(&secret(&secrets, &config.codec_key_secret_id).await?)?,
        config.codec_key_secret_id,
    );
    let api_key = api_key(&secret(&secrets, &config.api_key_secret_id).await?)?;
    let client = connect(&config.address, &config.namespace, Some(&api_key), codec).await?;
    tokio::spawn(keep_api_key_fresh(
        secrets,
        config.api_key_secret_id,
        client.clone(),
    ));

    let official_rates = OfficialRatesActivities {
        store: Store::new(store::pool_from_env(DB_CONNECTIONS)?),
        sources: Sources::new(DATOS_ABIERTOS, SUPERFINANCIERA)?,
    };
    ensure_schedule(&client).await?;
    let runtime = Runtime::from_current_tokio(runtime_options)?;
    let mut worker = Worker::new(
        &runtime,
        client,
        worker_options(official_rates, Some(config.deployment))?,
    )?;
    let shutdown = worker.shutdown_handle();
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    tokio::spawn(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        shutdown();
    });
    worker.run().await?;
    Ok(())
}
