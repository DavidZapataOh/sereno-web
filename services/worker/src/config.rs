//! Where Temporal is and the secrets that open it.

use std::{env, time::Duration};

use aws_sdk_secretsmanager::{
    Client, error::SdkError, operation::get_secret_value::GetSecretValueError,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Deserialize;
use temporalio_client::Client as TemporalClient;
use tokio::time::sleep;
use zeroize::Zeroizing;

/// The key is replaced every 30 days and the old one works for 30 more.
const API_KEY_REFRESH: Duration = Duration::from_hours(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// As Temporal Cloud gives it, without a scheme: `us-east-1.aws.api.temporal.io:7233`.
    pub address: String,
    pub namespace: String,
    pub api_key_secret_id: String,
    /// The secret's name, which every payload carries in clear as its key id.
    pub codec_key_secret_id: String,
    pub deployment: Deployment,
}

/// The version of the Worker Deployment this process polls as.
/// <https://docs.temporal.io/production-deployment/worker-deployments/worker-versioning>
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deployment {
    pub name: String,
    pub build_id: String,
}

/// No message carries secret material.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("environment variable {0} is not set")]
    MissingVar(&'static str),
    #[error("TEMPORAL_CODEC_KEY_SECRET_ID must be a secret name, not an ARN")]
    CodecKeyIdIsArn,
    #[error("the codec key must be 32 bytes in standard base64")]
    InvalidCodecKey,
    #[error("the API key secret must be the JSON the rotation stores, with its token")]
    InvalidApiKey,
    #[error("cannot read the secret {id}")]
    Secret {
        id: String,
        #[source]
        source: Box<SdkError<GetSecretValueError>>,
    },
    #[error("the secret {0} is empty")]
    EmptySecret(String),
}

impl Config {
    /// # Errors
    /// Returns an error when a variable is missing or empty.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_vars(|name| env::var(name).ok())
    }

    fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let required = |name: &'static str| {
            var(name)
                .filter(|value| !value.is_empty())
                .ok_or(ConfigError::MissingVar(name))
        };
        let codec_key_secret_id = required("TEMPORAL_CODEC_KEY_SECRET_ID")?;
        // An ARN would put the AWS account id into every workflow's history.
        if codec_key_secret_id.starts_with("arn:") {
            return Err(ConfigError::CodecKeyIdIsArn);
        }
        Ok(Self {
            address: required("TEMPORAL_ADDRESS")?,
            namespace: required("TEMPORAL_NAMESPACE")?,
            api_key_secret_id: required("TEMPORAL_API_KEY_SECRET_ID")?,
            codec_key_secret_id,
            deployment: Deployment {
                name: required("TEMPORAL_DEPLOYMENT_NAME")?,
                build_id: required("TEMPORAL_BUILD_ID")?,
            },
        })
    }
}

/// # Errors
/// Returns an error when the secret cannot be read or is empty.
pub async fn secret(client: &Client, id: &str) -> Result<Zeroizing<String>, ConfigError> {
    let output = client
        .get_secret_value()
        .secret_id(id)
        .send()
        .await
        .map_err(|source| ConfigError::Secret {
            id: id.to_owned(),
            source: Box::new(source),
        })?;
    let value = Zeroizing::new(output.secret_string.unwrap_or_default());
    let value = Zeroizing::new(value.trim().to_owned());
    if value.is_empty() {
        return Err(ConfigError::EmptySecret(id.to_owned()));
    }
    Ok(value)
}

/// The token inside the JSON that the rotation function stores.
///
/// # Errors
/// Returns an error when `stored` is not that JSON or its token is empty.
pub fn api_key(stored: &str) -> Result<Zeroizing<String>, ConfigError> {
    #[derive(Deserialize)]
    struct Stored {
        token: String,
    }
    // The parser's error is dropped: it could quote the secret.
    serde_json::from_str::<Stored>(stored)
        .ok()
        .map(|stored| Zeroizing::new(stored.token))
        .filter(|token| !token.is_empty())
        .ok_or(ConfigError::InvalidApiKey)
}

/// # Errors
/// Returns an error when `base64` does not hold exactly 32 bytes.
pub fn codec_key(base64: &str) -> Result<Zeroizing<[u8; 32]>, ConfigError> {
    // The decoder's error is dropped: it would quote a byte of the key.
    let bytes = Zeroizing::new(
        STANDARD
            .decode(base64)
            .map_err(|_| ConfigError::InvalidCodecKey)?,
    );
    let mut key = Zeroizing::new([0; 32]);
    if bytes.len() != key.len() {
        return Err(ConfigError::InvalidCodecKey);
    }
    key.copy_from_slice(&bytes);
    Ok(key)
}

/// Reads the API key again every hour, so a rotated one arrives without a
/// restart. Never returns.
pub async fn keep_api_key_fresh(secrets: Client, id: String, temporal: TemporalClient) {
    loop {
        sleep(API_KEY_REFRESH).await;
        match secret(&secrets, &id)
            .await
            .and_then(|stored| api_key(&stored))
        {
            Ok(key) => temporal.connection().set_api_key(Some(key.to_string())),
            Err(error) => tracing::warn!(%error, "keeping the Temporal API key in use"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(change: (&str, Option<&str>)) -> Result<Config, ConfigError> {
        Config::from_vars(|name| {
            if name == change.0 {
                return change.1.map(str::to_owned);
            }
            Some(
                match name {
                    "TEMPORAL_ADDRESS" => "us-east-1.aws.api.temporal.io:7233",
                    "TEMPORAL_NAMESPACE" => "sereno-test.a1b2c",
                    "TEMPORAL_API_KEY_SECRET_ID" => "sereno/test/temporal/api-key",
                    "TEMPORAL_CODEC_KEY_SECRET_ID" => "sereno/test/temporal/codec-key",
                    "TEMPORAL_DEPLOYMENT_NAME" => "sereno-worker",
                    "TEMPORAL_BUILD_ID" => "b1ef157",
                    _ => return None,
                }
                .to_owned(),
            )
        })
    }

    #[test]
    fn needs_every_variable_and_a_key_name_that_hides_the_account() {
        let config = with(("", None)).expect("complete");
        assert_eq!(config.deployment.build_id, "b1ef157");
        for name in [
            "TEMPORAL_ADDRESS",
            "TEMPORAL_API_KEY_SECRET_ID",
            "TEMPORAL_BUILD_ID",
        ] {
            for value in [None, Some("")] {
                assert!(
                    matches!(with((name, value)), Err(ConfigError::MissingVar(missing)) if missing == name)
                );
            }
        }
        let arn = "arn:aws:secretsmanager:us-east-1:111111111111:secret:codec-key-AbCdEf";
        assert!(matches!(
            with(("TEMPORAL_CODEC_KEY_SECRET_ID", Some(arn))),
            Err(ConfigError::CodecKeyIdIsArn)
        ));
    }

    #[test]
    fn the_api_key_is_the_token_the_rotation_stores() {
        let stored = r#"{"key_id":"k1","token":"head.payload.signature","expires_at":"2027-01-26T00:00:00Z"}"#;
        assert_eq!(
            *api_key(stored).expect("the rotation's format"),
            "head.payload.signature"
        );
        for other in [
            "head.payload.signature",
            r#"{"key_id":"k1"}"#,
            r#"{"token":""}"#,
        ] {
            let error = api_key(other).expect_err("no token");
            assert!(!error.to_string().contains("payload"));
        }
    }

    #[test]
    fn a_codec_key_is_32_bytes() {
        assert!(codec_key(&STANDARD.encode([7; 32])).is_ok());
        assert!(codec_key(&STANDARD.encode([7; 31])).is_err());
        assert!(codec_key("not base64").is_err());
    }
}
