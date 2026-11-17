use serde::{Deserialize, Serialize};

use crate::bench::BenchResult;

/// What KMS did with the attested `GenerateDataKey` request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Outcome {
    KeyReleased,
    AccessDenied { kms_message: String },
    Failed { error: String },
}

/// Result the enclave sends back to the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmokeReport {
    pub outcome: Outcome,
    pub kms_request_id: Option<String>,
    pub kms_elapsed_ms: u64,
    pub bench: Option<BenchResult>,
}

/// Maps a KMS error code and message to an [`Outcome`].
#[must_use]
pub fn classify_kms_error(code: Option<&str>, message: Option<&str>) -> Outcome {
    match code {
        Some("AccessDeniedException") => Outcome::AccessDenied {
            kms_message: message.unwrap_or_default().to_owned(),
        },
        _ => Outcome::Failed {
            error: format!(
                "{}: {}",
                code.unwrap_or("unknown error"),
                message.unwrap_or("no message")
            ),
        },
    }
}
