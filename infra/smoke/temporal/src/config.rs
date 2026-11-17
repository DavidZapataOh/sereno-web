//! Worker configuration: endpoints from the environment, secrets from AWS Secrets Manager.

use aws_sdk_secretsmanager::{error::SdkError, operation::get_secret_value::GetSecretValueError};
use base64::{Engine, engine::general_purpose::STANDARD};
use zeroize::Zeroizing;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerConfig {
    /// Full URL, e.g. `http://localhost:7233` or `https://<namespace>.<account>.tmprl.cloud:7233`.
    pub address: String,
    pub namespace: String,
    /// Empty only against the local dev server: no API key and no TLS.
    pub api_key_secret_id: String,
    pub codec_key_secret_id: String,
}

/// Messages never include secret material.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("environment variable {0} is not set")]
    MissingVar(&'static str),
    #[error("environment variable {0} must not be empty")]
    EmptyVar(&'static str),
    #[error("codec key must be 32 bytes of standard base64")]
    InvalidCodecKey,
    #[error("could not read secret {id}")]
    SecretUnavailable {
        id: String,
        #[source]
        source: Box<SdkError<GetSecretValueError>>,
    },
    #[error("secret {0} has no string value")]
    EmptySecret(String),
}

/// Reads `TEMPORAL_ADDRESS`, `TEMPORAL_NAMESPACE`, `TEMPORAL_API_KEY_SECRET_ID` (may be empty)
/// and `SMOKE_CODEC_KEY_SECRET_ID`.
///
/// # Errors
/// A variable is missing, or a required one is empty.
pub fn from_env() -> Result<WorkerConfig, ConfigError> {
    let var = |name: &'static str| {
        std::env::var(name)
            .map(|value| value.trim().to_owned())
            .map_err(|_| ConfigError::MissingVar(name))
    };
    let required = |name: &'static str| {
        var(name).and_then(|value| {
            if value.is_empty() {
                Err(ConfigError::EmptyVar(name))
            } else {
                Ok(value)
            }
        })
    };
    Ok(WorkerConfig {
        address: required("TEMPORAL_ADDRESS")?,
        namespace: required("TEMPORAL_NAMESPACE")?,
        api_key_secret_id: var("TEMPORAL_API_KEY_SECRET_ID")?,
        codec_key_secret_id: required("SMOKE_CODEC_KEY_SECRET_ID")?,
    })
}

/// Decodes a base64 AES-256 key, ignoring surrounding whitespace such as a trailing newline.
///
/// # Errors
/// The input is not standard base64 or does not decode to exactly 32 bytes.
pub fn parse_codec_key(base64: &str) -> Result<Zeroizing<[u8; 32]>, ConfigError> {
    // The decode error is dropped on purpose: it would quote an offending key byte.
    let bytes = Zeroizing::new(
        STANDARD
            .decode(base64.trim())
            .map_err(|_| ConfigError::InvalidCodecKey)?,
    );
    let mut key = Zeroizing::new([0; 32]);
    if bytes.len() != key.len() {
        return Err(ConfigError::InvalidCodecKey);
    }
    key.copy_from_slice(&bytes);
    Ok(key)
}

/// Fetches a secret string and trims surrounding whitespace.
///
/// # Errors
/// The secret cannot be read or has no string value.
pub async fn load_secret(
    client: &aws_sdk_secretsmanager::Client,
    id: &str,
) -> Result<Zeroizing<String>, ConfigError> {
    let mut output = client
        .get_secret_value()
        .secret_id(id)
        .send()
        .await
        .map_err(|source| ConfigError::SecretUnavailable {
            id: id.to_owned(),
            source: Box::new(source),
        })?;
    let raw = Zeroizing::new(
        output
            .secret_string
            .take()
            .ok_or_else(|| ConfigError::EmptySecret(id.to_owned()))?,
    );
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ConfigError::EmptySecret(id.to_owned()));
    }
    Ok(Zeroizing::new(trimmed.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};

    #[test]
    fn codec_key_must_be_32_bytes() {
        assert!(parse_codec_key(&STANDARD.encode([0; 31])).is_err());
        assert!(parse_codec_key(&STANDARD.encode([0; 32])).is_ok());
        assert!(parse_codec_key(&format!("{}\n", STANDARD.encode([0; 32]))).is_ok());
    }
}
