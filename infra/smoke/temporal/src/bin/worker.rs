//! Polls the `smoke` task queue until interrupted.

use smoke_temporal_worker::{BoxError, TASK_QUEUE, config, connect_from_config, worker_options};
use temporalio_sdk::{Runtime, Worker, runtime::RuntimeOptions};

#[tokio::main]
async fn main() -> Result<(), BoxError> {
    let config = config::from_env()?;
    let client = connect_from_config(&config).await?;
    let runtime = Runtime::from_current_tokio(RuntimeOptions::default())?;
    let mut worker = Worker::new(
        &runtime,
        client,
        worker_options(config.deployment.as_ref())?,
    )?;
    let shutdown = worker.shutdown_handle();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            shutdown();
        }
    });
    match &config.deployment {
        Some(d) => eprintln!(
            "worker polling task queue {TASK_QUEUE} as {}:{}",
            d.name, d.build_id
        ),
        None => eprintln!("worker polling task queue {TASK_QUEUE}"),
    }
    worker.run().await?;
    Ok(())
}
