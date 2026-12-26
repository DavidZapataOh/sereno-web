//! Starts one `SmokeWorkflow` and prints `{"workflow_id", "run_id", "result"}` as JSON.

use clap::Parser;
use smoke_temporal_worker::{BoxError, SmokeInput, config, connect_from_config, run_and_await};

#[derive(Parser)]
struct Args {
    #[arg(long)]
    message: String,
}

#[tokio::main]
async fn main() -> Result<(), BoxError> {
    let args = Args::parse();
    let client = connect_from_config(&config::from_env()?).await?;
    let run = run_and_await(
        &client,
        SmokeInput {
            message: args.message,
        },
    )
    .await?;
    println!("{}", serde_json::to_string(&run)?);
    Ok(())
}
