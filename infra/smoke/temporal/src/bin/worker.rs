//! Polls the `smoke` task queue until interrupted.

use smoke_temporal_worker::{BoxError, TASK_QUEUE, config, connect_from_config, worker_options};
use temporalio_sdk::{Runtime, Worker, runtime::RuntimeOptions};

#[tokio::main]
async fn main() -> Result<(), BoxError> {
    let client = connect_from_config(&config::from_env()?).await?;
    let runtime = Runtime::from_current_tokio(RuntimeOptions::default())?;
    let mut worker = Worker::new(&runtime, client, worker_options()?)?;
    let shutdown = worker.shutdown_handle();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            shutdown();
        }
    });
    eprintln!("worker polling task queue {TASK_QUEUE}");
    worker.run().await?;
    Ok(())
}
