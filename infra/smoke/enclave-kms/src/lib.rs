//! Smoke test for attestation-bound key release from AWS KMS to a Nitro Enclave.

pub mod bench;
#[cfg(target_os = "linux")]
pub mod enclave;
pub mod outcome;
pub mod protocol;
pub mod recipient;

/// Errors raised by the smoke application.
#[derive(Debug, thiserror::Error)]
pub enum SmokeError {
    #[error("frame: {0}")]
    Frame(String),
    #[error("i/o: {0}")]
    Io(#[from] std::io::Error),
    #[error("CMS envelope: {0}")]
    Envelope(String),
    #[error("cryptographic operation failed")]
    Crypto,
    #[error("host setup: {0}")]
    Setup(String),
    #[error("Nitro Secure Module: {0}")]
    Nsm(String),
    #[error("KMS {}: {}", code.as_deref().unwrap_or("error"), message.as_deref().unwrap_or("no message"))]
    Kms {
        code: Option<String>,
        message: Option<String>,
        request_id: Option<String>,
    },
}

impl From<aws_lc_rs::error::Unspecified> for SmokeError {
    fn from(_: aws_lc_rs::error::Unspecified) -> Self {
        Self::Crypto
    }
}
