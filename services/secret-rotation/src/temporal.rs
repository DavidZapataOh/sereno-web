//! The Temporal Cloud Ops API calls rotation needs, over its HTTP gateway.
//! Paths and JSON follow `temporalio/api-cloud` `cloudservice/v1/service.proto`.
//! <https://docs.temporal.io/ops>

use std::time::Duration;

use reqwest::{Client, Method, StatusCode, Url};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use zeroize::Zeroizing;

use crate::rotation::{ApiKeySecret, RotationError};

const BASE_URL: &str = "https://saas-api.tmprl.cloud";
/// The current version named in the `temporalio/api-cloud` README.
const API_VERSION: &str = "v0.27.0";
const API_VERSION_HEADER: &str = "temporal-cloud-api-version";

pub const STATE_ACTIVE: &str = "RESOURCE_STATE_ACTIVE";
pub const STATE_ACTIVATING: &str = "RESOURCE_STATE_ACTIVATING";
pub const STATE_DELETING: &str = "RESOURCE_STATE_DELETING";
pub const STATE_DELETED: &str = "RESOURCE_STATE_DELETED";
const LIST_PAGE_SIZE: &str = "100";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum OwnerType {
    #[serde(rename = "OWNER_TYPE_SERVICE_ACCOUNT")]
    ServiceAccount,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateApiKeySpec {
    pub owner_id: String,
    pub owner_type: OwnerType,
    pub display_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub expiry_time: OffsetDateTime,
}

#[derive(Serialize)]
struct CreateApiKeyRequest<'a> {
    spec: &'a CreateApiKeySpec,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateApiKeyResponse {
    key_id: String,
    token: SecretString,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GetApiKeyResponse {
    api_key: ApiKey,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ListApiKeysResponse {
    #[serde(default)]
    pub api_keys: Vec<ApiKey>,
    #[serde(default)]
    pub next_page_token: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiKey {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    resource_version: String,
    #[serde(default)]
    spec: ApiKeyNames,
    #[serde(default)]
    pub state: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiKeyNames {
    #[serde(default)]
    display_name: String,
}

impl ApiKey {
    pub fn display_name(&self) -> &str {
        &self.spec.display_name
    }
}

/// The `rpcStatus` body the gateway returns on errors.
#[derive(Deserialize)]
struct Status {
    #[serde(default)]
    message: String,
}

pub(crate) fn create_request_body(spec: &CreateApiKeySpec) -> Result<Vec<u8>, RotationError> {
    serde_json::to_vec(&CreateApiKeyRequest { spec })
        .map_err(|e| RotationError::malformed("API key request", &e))
}

/// A client authenticated with a Temporal Cloud API key allowed to manage the target service
/// account's keys (Namespace Admin of its namespace).
pub struct TemporalCloud {
    http: Client,
    rotator_key: SecretString,
}

impl TemporalCloud {
    pub fn http_client() -> Result<Client, RotationError> {
        Ok(Client::builder()
            .https_only(true)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()?)
    }

    pub fn new(http: Client, rotator_key: SecretString) -> Self {
        Self { http, rotator_key }
    }

    pub async fn create_api_key(
        &self,
        spec: &CreateApiKeySpec,
    ) -> Result<ApiKeySecret, RotationError> {
        let body = self
            .send(
                Method::POST,
                api_keys_url(None),
                Some(create_request_body(spec)?),
            )
            .await?;
        let created: CreateApiKeyResponse = serde_json::from_slice(&body)
            .map_err(|e| RotationError::malformed("API key creation response", &e))?;
        Ok(ApiKeySecret {
            key_id: created.key_id,
            token: created.token,
            expires_at: spec.expiry_time,
        })
    }

    pub async fn api_key_state(&self, key_id: &str) -> Result<String, RotationError> {
        Ok(self.get_api_key(key_id).await?.state)
    }

    /// Revokes a key. A key that is already gone or being deleted counts as revoked, so a
    /// retried `finishSecret` succeeds.
    pub async fn delete_api_key(&self, key_id: &str) -> Result<(), RotationError> {
        let key = match self.get_api_key(key_id).await {
            Ok(key) => key,
            Err(error) if error.is_not_found() => return Ok(()),
            Err(error) => return Err(error),
        };
        if key.state == STATE_DELETING || key.state == STATE_DELETED {
            return Ok(());
        }
        let mut url = api_keys_url(Some(key_id));
        url.query_pairs_mut()
            .append_pair("resourceVersion", &key.resource_version);
        match self.send(Method::DELETE, url, None).await {
            Ok(_) => Ok(()),
            Err(error) if error.is_not_found() => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Every key of a service account, following `nextPageToken`.
    pub async fn list_api_keys(&self, owner_id: &str) -> Result<Vec<ApiKey>, RotationError> {
        let mut keys = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let body = self
                .send(
                    Method::GET,
                    list_api_keys_url(owner_id, page_token.as_deref()),
                    None,
                )
                .await?;
            let page: ListApiKeysResponse = serde_json::from_slice(&body)
                .map_err(|e| RotationError::malformed("API key list", &e))?;
            keys.extend(page.api_keys);
            if page.next_page_token.is_empty() {
                return Ok(keys);
            }
            page_token = Some(page.next_page_token);
        }
    }

    async fn get_api_key(&self, key_id: &str) -> Result<ApiKey, RotationError> {
        let body = self
            .send(Method::GET, api_keys_url(Some(key_id)), None)
            .await?;
        let response: GetApiKeyResponse = serde_json::from_slice(&body)
            .map_err(|e| RotationError::malformed("API key response", &e))?;
        Ok(response.api_key)
    }

    async fn send(
        &self,
        method: Method,
        url: Url,
        body: Option<Vec<u8>>,
    ) -> Result<Zeroizing<Vec<u8>>, RotationError> {
        let mut request = self
            .http
            .request(method, url)
            .bearer_auth(self.rotator_key.expose_secret())
            .header(API_VERSION_HEADER, API_VERSION);
        if let Some(body) = body {
            request = request
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body);
        }
        let response = request.send().await?;
        let status = response.status();
        // The creation response carries the new token: keep the buffer zeroized on drop.
        let body = Zeroizing::new(response.bytes().await?.to_vec());
        if status.is_success() {
            return Ok(body);
        }
        Err(RotationError::Temporal {
            status,
            message: serde_json::from_slice::<Status>(&body).map_or_else(
                |_| status.canonical_reason().unwrap_or_default().to_owned(),
                |s| s.message,
            ),
        })
    }
}

fn api_keys_url(key_id: Option<&str>) -> Url {
    let mut url = Url::parse(BASE_URL).expect("BASE_URL is an absolute https URL");
    {
        let mut segments = url.path_segments_mut().expect("an https URL can be a base");
        segments.extend(["cloud", "api-keys"]);
        // Percent-encoded as one segment, so an id can never change the path or query.
        if let Some(key_id) = key_id {
            segments.push(key_id);
        }
    }
    url
}

fn list_api_keys_url(owner_id: &str, page_token: Option<&str>) -> Url {
    let mut url = api_keys_url(None);
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("ownerId", owner_id)
            .append_pair("ownerType", "OWNER_TYPE_SERVICE_ACCOUNT")
            .append_pair("pageSize", LIST_PAGE_SIZE);
        if let Some(page_token) = page_token {
            query.append_pair("pageToken", page_token);
        }
    }
    url
}

impl RotationError {
    fn is_not_found(&self) -> bool {
        matches!(self, Self::Temporal { status, .. } if *status == StatusCode::NOT_FOUND)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn create_request_matches_the_ops_api_json() {
        let spec = CreateApiKeySpec {
            owner_id: "sa-123".to_owned(),
            owner_type: OwnerType::ServiceAccount,
            display_name: "sereno-prod-0f1e2d3c".to_owned(),
            expiry_time: datetime!(2027-02-15 12:00 UTC),
        };
        let body: serde_json::Value =
            serde_json::from_slice(&create_request_body(&spec).unwrap()).unwrap();
        assert_eq!(
            body,
            serde_json::json!({"spec": {
                "ownerId": "sa-123",
                "ownerType": "OWNER_TYPE_SERVICE_ACCOUNT",
                "displayName": "sereno-prod-0f1e2d3c",
                "expiryTime": "2027-02-15T12:00:00Z"
            }})
        );
    }

    #[test]
    fn key_id_stays_one_path_segment() {
        assert_eq!(
            api_keys_url(None).as_str(),
            "https://saas-api.tmprl.cloud/cloud/api-keys"
        );
        assert_eq!(
            api_keys_url(Some("../users?x=1")).as_str(),
            "https://saas-api.tmprl.cloud/cloud/api-keys/..%2Fusers%3Fx=1"
        );
    }

    #[test]
    fn lists_the_service_account_keys_page_by_page() {
        assert_eq!(
            list_api_keys_url("sa-123", None).as_str(),
            "https://saas-api.tmprl.cloud/cloud/api-keys?ownerId=sa-123&ownerType=OWNER_TYPE_SERVICE_ACCOUNT&pageSize=100"
        );
        assert_eq!(
            list_api_keys_url("sa-123", Some("p2")).as_str(),
            "https://saas-api.tmprl.cloud/cloud/api-keys?ownerId=sa-123&ownerType=OWNER_TYPE_SERVICE_ACCOUNT&pageSize=100&pageToken=p2"
        );

        let page: ListApiKeysResponse = serde_json::from_str(
            r#"{"apiKeys":[{"id":"k1","resourceVersion":"7","state":"RESOURCE_STATE_ACTIVE",
                "spec":{"ownerId":"sa-123","ownerType":"OWNER_TYPE_SERVICE_ACCOUNT","displayName":"sereno-prod-0f1e2d3c"}}],
                "nextPageToken":"p2"}"#,
        )
        .unwrap();
        assert_eq!(page.next_page_token, "p2");
        assert_eq!(page.api_keys[0].id, "k1");
        assert_eq!(page.api_keys[0].display_name(), "sereno-prod-0f1e2d3c");
        assert_eq!(page.api_keys[0].state, STATE_ACTIVE);
    }
}
