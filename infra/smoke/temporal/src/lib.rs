//! Smoke worker that proves a Rust worker can run Temporal workflows with encrypted payloads.

pub mod activities;
pub mod codec;
pub mod config;
pub mod workflow;

use activities::SmokeActivities;
use codec::AesGcmCodec;
use config::{CodecKeySource, ConfigError, Deployment, WorkerConfig, load_secret, parse_codec_key};
use serde::{Deserialize, Serialize};
use std::{error::Error, str::FromStr};
use temporalio_client::{
    Client, ClientOptions, Connection, ConnectionOptions, TlsOptions, Url,
    WorkflowGetResultOptions, WorkflowStartOptions,
};
use temporalio_common::data_converters::{
    DataConverter, DefaultFailureConverter, PayloadConverter,
};
use temporalio_common::worker::{
    VersioningBehavior, WorkerDeploymentOptions, WorkerDeploymentVersion,
};
use temporalio_sdk::{WorkerOptions, WorkflowRegistrationError};
use workflow::SmokeWorkflow;
use zeroize::Zeroizing;

pub const TASK_QUEUE: &str = "smoke";
pub const WORKFLOW_TYPE: &str = "SmokeWorkflow";
/// Key id of a codec key read from a local file.
pub const LOCAL_KEY_ID: &str = "smoke-local";

pub type BoxError = Box<dyn Error + Send + Sync>;

const API_KEY_NEEDS_TLS: &str = "an API key is only sent over TLS: the address must use https";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmokeInput {
    pub message: String,
    /// Waits for the `release` signal before echoing.
    #[serde(default)]
    pub hold: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmokeOutput {
    pub echoed: String,
}

/// A completed smoke run, printed by the `start` binary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SmokeRun {
    pub workflow_id: String,
    pub run_id: String,
    pub result: SmokeOutput,
}

/// Connects with `codec` applied to every payload. With an API key the address must be `https`
/// and the connection uses TLS, as
/// <https://docs.temporal.io/develop/rust/client/temporal-client> requires.
///
/// # Errors
/// The address is not a URL, an API key is given for a non-`https` address, or the connection fails.
pub async fn connect(
    address: &str,
    namespace: &str,
    api_key: Option<&str>,
    codec: AesGcmCodec,
) -> Result<Client, BoxError> {
    let url = Url::from_str(address)?;
    if api_key.is_some() && url.scheme() != "https" {
        return Err(API_KEY_NEEDS_TLS.into());
    }
    let connection_options = ConnectionOptions::new(url)
        .maybe_api_key(api_key.map(str::to_owned))
        // An API key does not turn on TLS by itself.
        .maybe_tls_options(api_key.map(|_| TlsOptions::default()))
        .build();
    let connection = Connection::connect(connection_options).await?;
    let data_converter = DataConverter::new(
        PayloadConverter::default(),
        // Moves failure messages and stack traces into an encoded payload, so the codec seals them too.
        DefaultFailureConverter::new(true),
        codec,
    );
    let client_options = ClientOptions::new(namespace)
        .data_converter(data_converter)
        .build();
    Ok(Client::new(connection, client_options)?)
}

/// Loads the codec key (from Secrets Manager or, against the dev server, a local file) and the API key, if
/// configured, and connects.
///
/// # Errors
/// A secret or the key file cannot be read or parsed, or the connection fails.
pub async fn connect_from_config(config: &WorkerConfig) -> Result<Client, BoxError> {
    // AWS is configured only when a secret is read: a drill against the dev server needs no credentials.
    let needs_secrets = matches!(config.codec_key, CodecKeySource::Secret(_))
        || !config.api_key_secret_id.is_empty();
    let secrets = if needs_secrets {
        Some(aws_sdk_secretsmanager::Client::new(
            &aws_config::load_from_env().await,
        ))
    } else {
        None
    };
    let secrets = || secrets.as_ref().ok_or("no Secrets Manager client");
    let codec = match &config.codec_key {
        // The secret id names the key, so a payload sealed under another secret is rejected.
        CodecKeySource::Secret(id) => AesGcmCodec::new(
            parse_codec_key(&load_secret(secrets()?, id).await?)?,
            id.clone(),
        ),
        CodecKeySource::File(path) => {
            let key =
                Zeroizing::new(std::fs::read_to_string(path).map_err(ConfigError::CodecKeyFile)?);
            AesGcmCodec::new(parse_codec_key(&key)?, LOCAL_KEY_ID.to_owned())
        }
    };
    let api_key = if config.api_key_secret_id.is_empty() {
        None
    } else {
        Some(load_secret(secrets()?, &config.api_key_secret_id).await?)
    };
    connect(
        &config.address,
        &config.namespace,
        api_key.as_deref().map(String::as_str),
        codec,
    )
    .await
}

/// With a deployment the worker polls as that Worker Deployment version, with Worker Versioning on, and its
/// workflows are `Pinned` to it.
///
/// # Errors
/// The workflow definition is rejected by the SDK.
pub fn worker_options(
    deployment: Option<&Deployment>,
) -> Result<WorkerOptions, WorkflowRegistrationError> {
    let options = WorkerOptions::new(TASK_QUEUE)
        .register_workflow::<SmokeWorkflow>()?
        .register_activities(SmokeActivities);
    Ok(match deployment {
        Some(Deployment { name, build_id }) => options
            .deployment_options(
                WorkerDeploymentOptions::new(
                    WorkerDeploymentVersion::builder()
                        .deployment_name(name.clone())
                        .build_id(build_id.clone())
                        .build(),
                )
                .use_worker_versioning(true)
                .default_versioning_behavior(VersioningBehavior::Pinned)
                .build(),
            )
            .build(),
        None => options.build(),
    })
}

/// A started smoke run, printed by the `start` binary when it does not wait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StartedRun {
    pub workflow_id: String,
    pub run_id: String,
}

/// A fresh workflow id and the options to start it with.
fn start_options() -> (String, WorkflowStartOptions) {
    let workflow_id = format!("smoke-{}", uuid::Uuid::new_v4());
    let options = WorkflowStartOptions::new(TASK_QUEUE, workflow_id.clone()).build();
    (workflow_id, options)
}

/// Starts `SmokeWorkflow` with a fresh id and returns without waiting.
///
/// # Errors
/// The workflow cannot be started.
pub async fn start(client: &Client, input: SmokeInput) -> Result<StartedRun, BoxError> {
    let (workflow_id, options) = start_options();
    let handle = client
        .start_workflow(SmokeWorkflow::run, input, options)
        .await?;
    let run_id = handle
        .run_id()
        .ok_or("start returned no run id")?
        .to_owned();
    Ok(StartedRun {
        workflow_id,
        run_id,
    })
}

/// Starts `SmokeWorkflow` with a fresh id and waits for its result.
///
/// # Errors
/// The workflow cannot be started or does not complete successfully.
pub async fn run_and_await(client: &Client, input: SmokeInput) -> Result<SmokeRun, BoxError> {
    let (workflow_id, options) = start_options();
    let handle = client
        .start_workflow(SmokeWorkflow::run, input, options)
        .await?;
    let run_id = handle
        .run_id()
        .ok_or("start returned no run id")?
        .to_owned();
    let result = handle
        .get_result(WorkflowGetResultOptions::default())
        .await?;
    Ok(SmokeRun {
        workflow_id,
        run_id,
        result,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn api_key_is_refused_over_plaintext() {
        let codec = AesGcmCodec::new(Zeroizing::new([0; 32]), "smoke/test".to_owned());
        let error = connect("http://localhost:7233", "default", Some("key"), codec)
            .await
            .err()
            .map(|e| e.to_string());
        assert_eq!(error.as_deref(), Some(API_KEY_NEEDS_TLS));
    }
}
