//! Runs on the parent instance: hands the enclave its request, and checks the
//! two controls around it (a direct call is denied, the bench outside the
//! enclave).

use std::process::ExitCode;

use aws_sdk_kms::config::{BehaviorVersion, Region};
use aws_sdk_kms::error::ProvideErrorMetadata;
use aws_sdk_kms::operation::RequestId;
use aws_sdk_kms::types::DataKeySpec;
use clap::{Parser, Subcommand, ValueEnum};
use smoke_enclave_kms::bench::{ITERATIONS, bench_decrypt};
use smoke_enclave_kms::outcome::{Outcome, SmokeReport, classify_kms_error};

const RECORD_BYTES: u32 = 256;

#[derive(Parser)]
#[command(about = "Parent-side driver of the enclave key release smoke test")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the enclave over vsock and check the outcome it reports.
    #[cfg(target_os = "linux")]
    Serve {
        /// ARN of the attestation-bound KMS key.
        #[arg(long)]
        key_id: String,
        #[arg(long, value_enum)]
        expect: Expectation,
        #[arg(long, default_value_t = 10_000)]
        bench_records: u32,
        /// Seconds to wait for the enclave to connect, and again for its report.
        #[arg(long, default_value_t = 120)]
        timeout_secs: u64,
    },
    /// Call `GenerateDataKey` from the parent without attestation; succeeds only if denied.
    Direct {
        /// ARN of the attestation-bound KMS key.
        #[arg(long)]
        key_id: String,
    },
    /// Run the record decryption benchmark outside the enclave.
    Bench {
        #[arg(long, default_value_t = 10_000)]
        records: u32,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Expectation {
    KeyReleased,
    AccessDenied,
}

impl Expectation {
    fn matches(self, outcome: &Outcome) -> bool {
        matches!(
            (self, outcome),
            (Self::KeyReleased, Outcome::KeyReleased)
                | (Self::AccessDenied, Outcome::AccessDenied { .. })
        )
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match Cli::parse().command {
        #[cfg(target_os = "linux")]
        Command::Serve {
            key_id,
            expect,
            bench_records,
            timeout_secs,
        } => match serve::run(
            key_id,
            bench_records,
            std::time::Duration::from_secs(timeout_secs),
        )
        .await
        {
            Ok(report) => print_and_check(&report, expect),
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        Command::Direct { key_id } => direct(&key_id).await,
        Command::Bench { records } => {
            let mut data_key = [0_u8; 32];
            if aws_lc_rs::rand::fill(&mut data_key).is_err() {
                eprintln!("cannot draw a random key");
                return ExitCode::FAILURE;
            }
            print_json(&bench_decrypt(&data_key, records, RECORD_BYTES, ITERATIONS));
            ExitCode::SUCCESS
        }
    }
}

async fn direct(key_id: &str) -> ExitCode {
    let Some(region) = region_of(key_id) else {
        eprintln!("--key-id must be a KMS key ARN");
        return ExitCode::FAILURE;
    };
    let config = aws_config::defaults(BehaviorVersion::latest())
        .region(Region::new(region))
        .load()
        .await;
    let started = std::time::Instant::now();
    let result = aws_sdk_kms::Client::new(&config)
        .generate_data_key()
        .key_id(key_id)
        .key_spec(DataKeySpec::Aes256)
        .send()
        .await;
    let kms_elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let report = match result {
        Ok(output) => SmokeReport {
            outcome: Outcome::KeyReleased,
            kms_request_id: output.request_id().map(str::to_owned),
            kms_elapsed_ms,
            bench: None,
        },
        Err(error) => SmokeReport {
            outcome: classify_kms_error(error.code(), error.message()),
            kms_request_id: error.request_id().map(str::to_owned),
            kms_elapsed_ms,
            bench: None,
        },
    };
    print_and_check(&report, Expectation::AccessDenied)
}

/// Region field of `arn:aws:kms:<region>:<account>:key/<id>`.
fn region_of(key_arn: &str) -> Option<String> {
    match key_arn.split(':').collect::<Vec<_>>().as_slice() {
        ["arn", _, "kms", region, _, resource] if resource.starts_with("key/") => {
            Some((*region).to_owned())
        }
        _ => None,
    }
}

fn print_and_check(report: &SmokeReport, expect: Expectation) -> ExitCode {
    print_json(report);
    if expect.matches(&report.outcome) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn print_json(value: &impl serde::Serialize) {
    match serde_json::to_string_pretty(value) {
        Ok(json) => println!("{json}"),
        Err(error) => eprintln!("cannot render the result: {error}"),
    }
}

#[cfg(target_os = "linux")]
mod serve {
    use std::time::Duration;

    use aws_config::imds::credentials::ImdsCredentialsProvider;
    use aws_sdk_kms::config::ProvideCredentials;
    use smoke_enclave_kms::SmokeError;
    use smoke_enclave_kms::outcome::SmokeReport;
    use smoke_enclave_kms::protocol::{
        CONTROL_PORT, EnclaveRequest, TransferredCredentials, read_frame, write_frame,
    };
    use tokio_vsock::{VMADDR_CID_ANY, VsockAddr, VsockListener};
    use zeroize::Zeroizing;

    /// Waits for the enclave, lends it the instance role credentials (`IMDSv2`)
    /// and returns the report it sends back.
    pub async fn run(
        key_id: String,
        bench_records: u32,
        timeout: Duration,
    ) -> Result<SmokeReport, SmokeError> {
        let region = super::region_of(&key_id)
            .ok_or_else(|| SmokeError::Setup("--key-id must be a KMS key ARN".to_owned()))?;
        let listener = VsockListener::bind(VsockAddr::new(VMADDR_CID_ANY, CONTROL_PORT))?;
        let (mut stream, _) = tokio::time::timeout(timeout, listener.accept())
            .await
            .map_err(|_| SmokeError::Setup(format!("no enclave connected within {timeout:?}")))??;

        let credentials = ImdsCredentialsProvider::builder()
            .build()
            .provide_credentials()
            .await
            .map_err(|error| SmokeError::Setup(format!("instance role credentials: {error}")))?;
        let request = EnclaveRequest {
            region,
            key_id,
            credentials: TransferredCredentials {
                access_key_id: credentials.access_key_id().to_owned(),
                secret_access_key: Zeroizing::new(credentials.secret_access_key().to_owned()),
                session_token: Zeroizing::new(
                    credentials.session_token().unwrap_or_default().to_owned(),
                ),
            },
            bench_records,
        };
        write_frame(&mut stream, &request).await?;
        tokio::time::timeout(timeout, read_frame(&mut stream))
            .await
            .map_err(|_| {
                SmokeError::Setup(format!("no report from the enclave within {timeout:?}"))
            })?
    }
}
