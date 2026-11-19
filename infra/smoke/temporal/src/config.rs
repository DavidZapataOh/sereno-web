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
    pub codec_key: CodecKeySource,
    /// Set when the worker runs as a version of a Worker Deployment.
    pub deployment: Option<Deployment>,
}

/// Where the payload codec key comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecKeySource {
    /// A Secrets Manager secret name, which doubles as the key id.
    Secret(String),
    /// A local file holding the base64 key: only against the local dev server, for drills.
    File(String),
}

/// The Worker Deployment version a worker polls as, with Worker Versioning on.
/// <https://docs.temporal.io/production-deployment/worker-deployments/worker-versioning>
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deployment {
    pub name: String,
    pub build_id: String,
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
    #[error("SMOKE_CODEC_KEY_SECRET_ID must be a secret name, not an ARN")]
    CodecKeyIdIsArn,
    #[error("set exactly one of SMOKE_CODEC_KEY_SECRET_ID and SMOKE_CODEC_KEY_FILE")]
    CodecKeySource,
    #[error("SMOKE_CODEC_KEY_FILE is only for a local dev server reached over http")]
    CodecKeyFileNeedsDevServer,
    #[error("could not read the codec key file")]
    CodecKeyFile(#[source] std::io::Error),
    #[error("set both TEMPORAL_DEPLOYMENT_NAME and TEMPORAL_BUILD_ID, or neither")]
    PartialDeployment,
}

/// Reads `TEMPORAL_ADDRESS`, `TEMPORAL_NAMESPACE`, `TEMPORAL_API_KEY_SECRET_ID` (may be empty), one of
/// `SMOKE_CODEC_KEY_SECRET_ID` and `SMOKE_CODEC_KEY_FILE`, and optionally `TEMPORAL_DEPLOYMENT_NAME` with
/// `TEMPORAL_BUILD_ID`.
///
/// # Errors
/// A variable is missing, a required one is empty, or the settings contradict each other.
pub fn from_env() -> Result<WorkerConfig, ConfigError> {
    from_lookup(|name| std::env::var(name).ok())
}

/// [`from_env`] over any source of variables.
///
/// # Errors
/// As [`from_env`].
pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<WorkerConfig, ConfigError> {
    let optional = |name: &'static str| {
        lookup(name)
            .map(|value| value.trim().to_owned())
            .unwrap_or_default()
    };
    let var = |name: &'static str| {
        lookup(name)
            .map(|value| value.trim().to_owned())
            .ok_or(ConfigError::MissingVar(name))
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
    let address = required("TEMPORAL_ADDRESS")?;
    let codec_key = match (
        optional("SMOKE_CODEC_KEY_SECRET_ID"),
        optional("SMOKE_CODEC_KEY_FILE"),
    ) {
        (id, file) if file.is_empty() && !id.is_empty() => {
            CodecKeySource::Secret(codec_key_id(&id)?.to_owned())
        }
        (id, file) if id.is_empty() && !file.is_empty() => {
            if !address.starts_with("http://") {
                return Err(ConfigError::CodecKeyFileNeedsDevServer);
            }
            CodecKeySource::File(file)
        }
        _ => return Err(ConfigError::CodecKeySource),
    };
    let deployment = match (
        optional("TEMPORAL_DEPLOYMENT_NAME"),
        optional("TEMPORAL_BUILD_ID"),
    ) {
        (name, build_id) if name.is_empty() && build_id.is_empty() => None,
        (name, build_id) if !name.is_empty() && !build_id.is_empty() => {
            Some(Deployment { name, build_id })
        }
        _ => return Err(ConfigError::PartialDeployment),
    };
    Ok(WorkerConfig {
        address,
        namespace: required("TEMPORAL_NAMESPACE")?,
        api_key_secret_id: var("TEMPORAL_API_KEY_SECRET_ID")?,
        codec_key,
        deployment,
    })
}

/// Accepts the codec secret id only as a name: it doubles as the key id that every encrypted
/// payload carries in clear, and an ARN would put the account ID into the workflow history.
///
/// # Errors
/// The id is an ARN.
pub fn codec_key_id(secret_id: &str) -> Result<&str, ConfigError> {
    if secret_id.starts_with("arn:") {
        return Err(ConfigError::CodecKeyIdIsArn);
    }
    Ok(secret_id)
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

    fn lookup<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    const DEV: [(&str, &str); 3] = [
        ("TEMPORAL_ADDRESS", "http://localhost:7233"),
        ("TEMPORAL_NAMESPACE", "default"),
        ("TEMPORAL_API_KEY_SECRET_ID", ""),
    ];

    #[test]
    fn deployment_needs_both_name_and_build_id() {
        let with = |extra: &[(&'static str, &'static str)]| {
            let vars = [&DEV[..], &[("SMOKE_CODEC_KEY_FILE", "/tmp/key")], extra].concat();
            from_lookup(lookup(&vars)).map(|config| config.deployment)
        };
        assert_eq!(with(&[]).ok(), Some(None));
        assert_eq!(
            with(&[
                ("TEMPORAL_DEPLOYMENT_NAME", "sereno-worker"),
                ("TEMPORAL_BUILD_ID", "v1")
            ])
            .ok(),
            Some(Some(Deployment {
                name: "sereno-worker".to_owned(),
                build_id: "v1".to_owned()
            }))
        );
        assert!(matches!(
            with(&[("TEMPORAL_BUILD_ID", "v1")]),
            Err(ConfigError::PartialDeployment)
        ));
        assert!(matches!(
            with(&[("TEMPORAL_DEPLOYMENT_NAME", "sereno-worker")]),
            Err(ConfigError::PartialDeployment)
        ));
    }

    #[test]
    fn codec_key_comes_from_exactly_one_source_and_a_file_only_on_the_dev_server() {
        let with = |vars: &[(&'static str, &'static str)]| {
            from_lookup(lookup(&[&DEV[..], vars].concat())).map(|config| config.codec_key)
        };
        assert_eq!(
            with(&[("SMOKE_CODEC_KEY_SECRET_ID", "smoke/k")]).ok(),
            Some(CodecKeySource::Secret("smoke/k".to_owned()))
        );
        assert_eq!(
            with(&[("SMOKE_CODEC_KEY_FILE", "/tmp/key")]).ok(),
            Some(CodecKeySource::File("/tmp/key".to_owned()))
        );
        assert!(matches!(with(&[]), Err(ConfigError::CodecKeySource)));
        assert!(matches!(
            with(&[
                ("SMOKE_CODEC_KEY_SECRET_ID", "smoke/k"),
                ("SMOKE_CODEC_KEY_FILE", "/tmp/key")
            ]),
            Err(ConfigError::CodecKeySource)
        ));
        let cloud = [
            ("TEMPORAL_ADDRESS", "https://ns.acct.tmprl.cloud:7233"),
            ("TEMPORAL_NAMESPACE", "ns.acct"),
            ("TEMPORAL_API_KEY_SECRET_ID", "k"),
            ("SMOKE_CODEC_KEY_FILE", "/tmp/key"),
        ];
        assert!(matches!(
            from_lookup(lookup(&cloud)),
            Err(ConfigError::CodecKeyFileNeedsDevServer)
        ));
    }

    #[test]
    fn codec_key_id_must_be_a_secret_name() {
        assert!(
            codec_key_id("arn:aws:secretsmanager:us-east-1:111111111111:secret:smoke/k-AbCdEf")
                .is_err()
        );
        assert_eq!(
            codec_key_id("smoke/temporal-codec-key").ok(),
            Some("smoke/temporal-codec-key")
        );
    }
}
