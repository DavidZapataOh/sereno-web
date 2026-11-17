//! Code that runs inside the Nitro Enclave.

mod kms;
mod nsm;

use std::time::Instant;

use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::rsa::{KeySize, PrivateDecryptingKey};
use aws_nitro_enclaves_nsm_api::driver::{nsm_exit, nsm_init};
use aws_sdk_kms::config::{BehaviorVersion, Credentials, Region};

pub use self::kms::DataKeyForRecipient;
use self::kms::{request_data_key, vsock_http_client};
use self::nsm::attestation_document;
use crate::SmokeError;
use crate::bench::{ITERATIONS, bench_decrypt};
use crate::outcome::{Outcome, SmokeReport, classify_kms_error};
use crate::protocol::{EnclaveRequest, KMS_PROXY_PORT};
use crate::recipient::decrypt_ciphertext_for_recipient;

const RECORD_BYTES: u32 = 256;

/// Attests, asks KMS for a data key bound to the attestation and, if it is
/// released, decrypts it and benchmarks record decryption with it.
pub async fn run(request: &EnclaveRequest) -> SmokeReport {
    let mut report = SmokeReport {
        outcome: Outcome::KeyReleased,
        kms_request_id: None,
        kms_elapsed_ms: 0,
        bench: None,
    };
    if let Err(error) = release_and_bench(request, &mut report).await {
        report.outcome = match error {
            SmokeError::Kms {
                code,
                message,
                request_id,
            } => {
                report.kms_request_id = request_id;
                classify_kms_error(code.as_deref(), message.as_deref())
            }
            other => Outcome::Failed {
                error: other.to_string(),
            },
        };
    }
    report
}

async fn release_and_bench(
    request: &EnclaveRequest,
    report: &mut SmokeReport,
) -> Result<(), SmokeError> {
    let private_key = PrivateDecryptingKey::generate(KeySize::Rsa2048)?;
    let public_key = private_key.public_key().as_der()?;
    let nsm_fd = nsm_init();
    if nsm_fd < 0 {
        return Err(SmokeError::Nsm("cannot open /dev/nsm".to_owned()));
    }
    let attestation = attestation_document(nsm_fd, public_key.as_ref());
    nsm_exit(nsm_fd);
    let attestation = attestation?;

    let kms = kms_client(request);
    let started = Instant::now();
    let data_key = request_data_key(&kms, &request.key_id, attestation).await;
    report.kms_elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let data_key = data_key?;
    report.kms_request_id.clone_from(&data_key.request_id);

    let plaintext_key =
        decrypt_ciphertext_for_recipient(&data_key.ciphertext_for_recipient, &private_key)?;
    report.bench = Some(bench_decrypt(
        &plaintext_key,
        request.bench_records,
        RECORD_BYTES,
        ITERATIONS,
    ));
    Ok(())
}

fn kms_client(request: &EnclaveRequest) -> aws_sdk_kms::Client {
    let credentials = &request.credentials;
    let config = aws_sdk_kms::Config::builder()
        .behavior_version(BehaviorVersion::latest())
        .region(Region::new(request.region.clone()))
        .credentials_provider(Credentials::new(
            credentials.access_key_id.clone(),
            credentials.secret_access_key.to_string(),
            Some(credentials.session_token.to_string()),
            None,
            "smoke-host-role",
        ))
        .http_client(vsock_http_client(
            KMS_PROXY_PORT,
            &format!("kms.{}.amazonaws.com", request.region),
        ))
        .build();
    aws_sdk_kms::Client::from_conf(config)
}
