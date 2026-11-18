//! The four Secrets Manager rotation steps for a Temporal Cloud service-account API key.
//! <https://docs.aws.amazon.com/secretsmanager/latest/userguide/rotate-secrets_lambda-functions.html>
//!
//! At most two keys stay valid after a rotation: `AWSCURRENT` (new) and `AWSPREVIOUS` (the
//! one it replaces, so a process that re-reads the secret hourly never loses access). Only
//! the key two generations back is revoked, in `finishSecret`, before the labels move.

use std::{collections::HashMap, env, time::Duration};

use aws_sdk_secretsmanager::{
    Client as SecretsManager, error::DisplayErrorContext,
    operation::get_secret_value::GetSecretValueError,
};
use lambda_runtime::{Diagnostic, tracing};
use reqwest::StatusCode;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use zeroize::Zeroizing;

use crate::{
    event::{RotationEvent, RotationStep},
    temporal::{CreateApiKeySpec, OwnerType, STATE_ACTIVATING, STATE_ACTIVE, TemporalCloud},
};

const AWSCURRENT: &str = "AWSCURRENT";
const AWSPENDING: &str = "AWSPENDING";
const AWSPREVIOUS: &str = "AWSPREVIOUS";

const KEY_LIFETIME: time::Duration = time::Duration::days(90);
/// A new key is usually active within a minute (Temporal Cloud API key docs).
const ACTIVATION_POLLS: u32 = 30;
const ACTIVATION_POLL_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, thiserror::Error)]
pub enum RotationError {
    #[error("environment variable {0} is not set")]
    MissingEnv(&'static str),
    #[error("{0}")]
    InvalidState(String),
    #[error("Secrets Manager {operation} failed: {message}")]
    SecretsManager {
        operation: &'static str,
        message: String,
    },
    #[error("Temporal Cloud returned {status}: {message}")]
    Temporal { status: StatusCode, message: String },
    #[error("Temporal Cloud request failed: {0}")]
    Http(#[from] reqwest::Error),
    // Only the position: serde messages can quote the offending value, which may be a token.
    #[error("malformed {what} at line {line}, column {column}")]
    Malformed {
        what: &'static str,
        line: usize,
        column: usize,
    },
}

impl RotationError {
    pub(crate) fn malformed(what: &'static str, error: &serde_json::Error) -> Self {
        Self::Malformed {
            what,
            line: error.line(),
            column: error.column(),
        }
    }

    fn secrets_manager(operation: &'static str, error: &impl std::error::Error) -> Self {
        Self::SecretsManager {
            operation,
            message: DisplayErrorContext(error).to_string(),
        }
    }
}

impl From<RotationError> for Diagnostic {
    fn from(error: RotationError) -> Self {
        Self {
            error_type: "RotationError".to_owned(),
            error_message: error.to_string(),
        }
    }
}

/// The value stored in the API key secret: `{"key_id","token","expires_at"}`.
#[derive(Debug, Deserialize)]
pub struct ApiKeySecret {
    pub key_id: String,
    pub token: SecretString,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

#[derive(Serialize)]
struct StoredApiKey<'a> {
    key_id: &'a str,
    token: &'a str,
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
}

impl ApiKeySecret {
    pub fn to_json(&self) -> Result<Zeroizing<String>, RotationError> {
        let stored = StoredApiKey {
            key_id: &self.key_id,
            token: self.token.expose_secret(),
            expires_at: self.expires_at,
        };
        serde_json::to_string(&stored)
            .map(Zeroizing::new)
            .map_err(|e| RotationError::malformed("API key secret", &e))
    }

    pub fn from_json(json: &str) -> Result<Self, RotationError> {
        serde_json::from_str(json).map_err(|e| RotationError::malformed("API key secret", &e))
    }
}

pub fn key_spec(
    service_account_id: &str,
    stack: &str,
    client_request_token: &str,
    now: OffsetDateTime,
) -> CreateApiKeySpec {
    let version: String = client_request_token.chars().take(8).collect();
    CreateApiKeySpec {
        owner_id: service_account_id.to_owned(),
        owner_type: OwnerType::ServiceAccount,
        display_name: format!("sereno-{stack}-{version}"),
        expiry_time: now + KEY_LIFETIME,
    }
}

/// The key to revoke when finishing: the one in `AWSPREVIOUS`, two generations behind the new key.
pub fn key_to_revoke(previous: Option<&ApiKeySecret>) -> Option<&str> {
    previous.map(|secret| secret.key_id.as_str())
}

/// Which versions `finishSecret` touches. `demote` loses `AWSCURRENT` (and becomes
/// `AWSPREVIOUS`); `revoke` holds `AWSPREVIOUS` and is not in use by any other stage.
#[derive(Debug, PartialEq, Eq)]
pub struct FinishPlan<'a> {
    pub demote: Option<&'a str>,
    pub revoke: Option<&'a str>,
}

pub fn finish_plan<'a>(versions: &'a HashMap<String, Vec<String>>, token: &str) -> FinishPlan<'a> {
    let holder = |stage: &str| {
        versions
            .iter()
            .find(|(_, stages)| stages.iter().any(|s| s == stage))
            .map(|(id, stages)| (id.as_str(), stages))
    };
    let demote = holder(AWSCURRENT)
        .map(|(id, _)| id)
        .filter(|id| *id != token);
    let revoke = holder(AWSPREVIOUS)
        .filter(|(id, stages)| {
            *id != token && !stages.iter().any(|s| s == AWSCURRENT || s == AWSPENDING)
        })
        .map(|(id, _)| id);
    FinishPlan { demote, revoke }
}

pub struct Settings {
    pub service_account_id: String,
    pub admin_secret_id: String,
    pub stack: String,
}

impl Settings {
    pub fn from_env() -> Result<Self, RotationError> {
        let var = |name: &'static str| env::var(name).map_err(|_| RotationError::MissingEnv(name));
        Ok(Self {
            service_account_id: var("TEMPORAL_SERVICE_ACCOUNT_ID")?,
            admin_secret_id: var("TEMPORAL_ADMIN_SECRET_ID")?,
            stack: var("STACK")?,
        })
    }
}

pub struct Rotator {
    secrets: SecretsManager,
    http: reqwest::Client,
    settings: Settings,
}

impl Rotator {
    pub fn new(secrets: SecretsManager, http: reqwest::Client, settings: Settings) -> Self {
        Self {
            secrets,
            http,
            settings,
        }
    }

    pub async fn rotate(&self, event: &RotationEvent) -> Result<(), RotationError> {
        let secret_id = event.secret_id.as_str();
        let token = event.client_request_token.as_str();
        let described = self
            .secrets
            .describe_secret()
            .secret_id(secret_id)
            .send()
            .await
            .map_err(|e| RotationError::secrets_manager("DescribeSecret", &e))?;
        if described.rotation_enabled() != Some(true) {
            return Err(RotationError::InvalidState(format!(
                "rotation is not enabled for {secret_id}"
            )));
        }
        let versions = described
            .version_ids_to_stages()
            .cloned()
            .unwrap_or_default();
        let Some(stages) = versions.get(token) else {
            return Err(RotationError::InvalidState(format!(
                "version {token} has no stage for rotation"
            )));
        };
        if stages.iter().any(|s| s == AWSCURRENT) {
            tracing::info!(step = ?event.step, version = token, "version is already AWSCURRENT");
            return Ok(());
        }
        if !stages.iter().any(|s| s == AWSPENDING) {
            return Err(RotationError::InvalidState(format!(
                "version {token} is not AWSPENDING"
            )));
        }

        tracing::info!(step = ?event.step, version = token, "rotating Temporal Cloud API key");
        match event.step {
            RotationStep::CreateSecret => self.create_secret(secret_id, token).await,
            // Temporal Cloud already holds the key: creating it is what makes it valid.
            RotationStep::SetSecret => Ok(()),
            RotationStep::TestSecret => self.test_secret(secret_id, token).await,
            RotationStep::FinishSecret => self.finish_secret(secret_id, token, &versions).await,
        }
    }

    async fn create_secret(&self, secret_id: &str, token: &str) -> Result<(), RotationError> {
        let pending = self
            .secrets
            .get_secret_value()
            .secret_id(secret_id)
            .version_id(token)
            .version_stage(AWSPENDING)
            .send()
            .await;
        match pending {
            Ok(_) => return Ok(()),
            Err(error)
                if error
                    .as_service_error()
                    .is_some_and(GetSecretValueError::is_resource_not_found_exception) => {}
            Err(error) => return Err(RotationError::secrets_manager("GetSecretValue", &error)),
        }

        let spec = key_spec(
            &self.settings.service_account_id,
            &self.settings.stack,
            token,
            OffsetDateTime::now_utc(),
        );
        let key = self.temporal().await?.create_api_key(&spec).await?;
        tracing::info!(key_id = %key.key_id, display_name = %spec.display_name, "created API key");
        let value = key.to_json()?;
        self.secrets
            .put_secret_value()
            .secret_id(secret_id)
            .client_request_token(token)
            .secret_string(value.as_str())
            .version_stages(AWSPENDING)
            .send()
            .await
            .map_err(|e| RotationError::secrets_manager("PutSecretValue", &e))?;
        Ok(())
    }

    async fn test_secret(&self, secret_id: &str, token: &str) -> Result<(), RotationError> {
        let pending = self.read_version(secret_id, token, AWSPENDING).await?;
        let temporal = self.temporal().await?;
        for _ in 0..ACTIVATION_POLLS {
            let state = temporal.api_key_state(&pending.key_id).await?;
            match state.as_str() {
                STATE_ACTIVE => return Ok(()),
                STATE_ACTIVATING => tokio::time::sleep(ACTIVATION_POLL_INTERVAL).await,
                other => {
                    return Err(RotationError::InvalidState(format!(
                        "API key {} is {other}",
                        pending.key_id
                    )));
                }
            }
        }
        Err(RotationError::InvalidState(format!(
            "API key {} is still activating",
            pending.key_id
        )))
    }

    async fn finish_secret(
        &self,
        secret_id: &str,
        token: &str,
        versions: &HashMap<String, Vec<String>>,
    ) -> Result<(), RotationError> {
        let plan = finish_plan(versions, token);
        let previous = match plan.revoke {
            Some(version) => Some(self.read_version(secret_id, version, AWSPREVIOUS).await?),
            None => None,
        };
        if let Some(key_id) = key_to_revoke(previous.as_ref()) {
            self.temporal().await?.delete_api_key(key_id).await?;
            tracing::info!(key_id, "revoked API key two generations back");
        }

        let mut update = self
            .secrets
            .update_secret_version_stage()
            .secret_id(secret_id)
            .version_stage(AWSCURRENT)
            .move_to_version_id(token);
        if let Some(current) = plan.demote {
            update = update.remove_from_version_id(current);
        }
        update
            .send()
            .await
            .map_err(|e| RotationError::secrets_manager("UpdateSecretVersionStage", &e))?;
        Ok(())
    }

    async fn read_version(
        &self,
        secret_id: &str,
        version_id: &str,
        stage: &str,
    ) -> Result<ApiKeySecret, RotationError> {
        let output = self
            .secrets
            .get_secret_value()
            .secret_id(secret_id)
            .version_id(version_id)
            .version_stage(stage)
            .send()
            .await
            .map_err(|e| RotationError::secrets_manager("GetSecretValue", &e))?;
        ApiKeySecret::from_json(output.secret_string().unwrap_or_default())
    }

    /// Reads the admin key on every invocation, so replacing it never needs a redeploy.
    async fn temporal(&self) -> Result<TemporalCloud, RotationError> {
        let output = self
            .secrets
            .get_secret_value()
            .secret_id(&self.settings.admin_secret_id)
            .send()
            .await
            .map_err(|e| RotationError::secrets_manager("GetSecretValue", &e))?;
        let admin_key = output.secret_string().unwrap_or_default().trim();
        if admin_key.is_empty() {
            return Err(RotationError::InvalidState(
                "the Temporal admin API key secret is empty".to_owned(),
            ));
        }
        Ok(TemporalCloud::new(
            self.http.clone(),
            SecretString::from(admin_key.to_owned()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use time::macros::datetime;

    const TOKEN: &str = "tmprl-not-a-real-token-5f4e3d2c1b0a";

    fn secret(key_id: &str) -> ApiKeySecret {
        ApiKeySecret {
            key_id: key_id.to_owned(),
            token: SecretString::from(format!("{TOKEN}-{key_id}")),
            expires_at: datetime!(2027-02-15 12:00 UTC),
        }
    }

    fn versions(entries: &[(&str, &[&str])]) -> HashMap<String, Vec<String>> {
        entries
            .iter()
            .map(|(id, stages)| {
                (
                    (*id).to_owned(),
                    stages.iter().map(|s| (*s).to_owned()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn debug_never_prints_token() {
        let secret = secret("k1");
        let debug = format!("{secret:?}");
        assert!(!debug.contains(TOKEN));
        assert!(debug.contains("k1"));
    }

    #[test]
    fn key_spec_expires_in_90_days_and_names_by_stack() {
        let now = datetime!(2026-11-17 12:00 UTC);
        let spec = key_spec(
            "sa-123",
            "prod",
            "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0",
            now,
        );
        assert_eq!(spec.expiry_time, datetime!(2027-02-15 12:00 UTC));
        assert_eq!(spec.display_name, "sereno-prod-0f1e2d3c");
        assert_eq!(spec.owner_id, "sa-123");
        assert_eq!(spec.owner_type, OwnerType::ServiceAccount);
    }

    #[test]
    fn revokes_only_the_previous_generation() {
        let k1 = secret("k1");
        assert_eq!(key_to_revoke(Some(&k1)), Some("k1"));
        assert_eq!(key_to_revoke(None), None);
    }

    #[test]
    fn finishing_keeps_the_current_key_and_revokes_two_generations_back() {
        // First rotation of an empty secret: nothing is current, nothing to revoke.
        let first = versions(&[("v1", &["AWSPENDING"])]);
        let first = finish_plan(&first, "v1");
        assert_eq!(
            first,
            FinishPlan {
                demote: None,
                revoke: None
            }
        );

        // Second: v1 stays valid as AWSPREVIOUS, nothing older exists.
        let second = versions(&[("v1", &["AWSCURRENT"]), ("v2", &["AWSPENDING"])]);
        let second = finish_plan(&second, "v2");
        assert_eq!(
            second,
            FinishPlan {
                demote: Some("v1"),
                revoke: None
            }
        );

        // Third: v2 (current) survives as the new AWSPREVIOUS; only v1 is revoked.
        let third = versions(&[
            ("v1", &["AWSPREVIOUS"]),
            ("v2", &["AWSCURRENT"]),
            ("v3", &["AWSPENDING"]),
        ]);
        let third = finish_plan(&third, "v3");
        assert_eq!(
            third,
            FinishPlan {
                demote: Some("v2"),
                revoke: Some("v1")
            }
        );
    }

    #[test]
    fn never_revokes_the_current_or_pending_version() {
        // A version staged both AWSCURRENT and AWSPREVIOUS (manual staging) is still in use.
        let both = versions(&[
            ("v2", &["AWSCURRENT", "AWSPREVIOUS"]),
            ("v3", &["AWSPENDING"]),
        ]);
        assert_eq!(
            finish_plan(&both, "v3"),
            FinishPlan {
                demote: Some("v2"),
                revoke: None
            }
        );

        let pending = versions(&[("v3", &["AWSPENDING", "AWSPREVIOUS"])]);
        assert_eq!(finish_plan(&pending, "v3").revoke, None);
    }

    #[test]
    fn stored_secret_round_trips_with_rfc3339_expiry() {
        let json = secret("k1").to_json().unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["key_id"], "k1");
        assert_eq!(value["expires_at"], "2027-02-15T12:00:00Z");
        assert_eq!(value["token"], format!("{TOKEN}-k1"));

        let parsed = ApiKeySecret::from_json(&json).unwrap();
        assert_eq!(parsed.key_id, "k1");
        assert_eq!(parsed.token.expose_secret(), format!("{TOKEN}-k1"));
        assert_eq!(parsed.expires_at, datetime!(2027-02-15 12:00 UTC));
    }

    #[test]
    fn malformed_secret_errors_without_echoing_the_value() {
        // A bare token where the JSON object belongs: serde would quote it in its message.
        let error = ApiKeySecret::from_json(&format!(r#""{TOKEN}""#)).unwrap_err();
        assert!(!error.to_string().contains(TOKEN));
    }
}
