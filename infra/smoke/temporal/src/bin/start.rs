//! Starts one `SmokeWorkflow` and prints `{"workflow_id", "run_id", "result"}` as JSON. With `--hold` the
//! workflow waits for its `release` signal, and this prints `{"workflow_id", "run_id"}` without waiting.

use clap::Parser;
use smoke_temporal_worker::{
    BoxError, SmokeInput, config, connect_from_config, run_and_await, start,
};

#[derive(Parser)]
struct Args {
    #[arg(long)]
    message: String,
    #[arg(long)]
    hold: bool,
}

#[tokio::main]
async fn main() -> Result<(), BoxError> {
    let args = Args::parse();
    let client = connect_from_config(&config::from_env()?).await?;
    let input = SmokeInput {
        message: args.message,
        hold: args.hold,
    };
    let output = if args.hold {
        serde_json::to_string(&start(&client, input).await?)?
    } else {
        serde_json::to_string(&run_and_await(&client, input).await?)?
    };
    println!("{output}");
    Ok(())
}
