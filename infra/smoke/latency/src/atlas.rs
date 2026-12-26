//! RIPE Atlas REST API v2 client: <https://atlas.ripe.net/docs/apis/rest-api-manual/>

use std::path::PathBuf;
use std::time::Duration;

use reqwest::Url;
use reqwest::blocking::{Client, RequestBuilder};
use reqwest::header::{AUTHORIZATION, HeaderValue};
use serde::Deserialize;

use crate::LatencyError;
use crate::probes::{Probe, parse_probes};

const API: &str = "https://atlas.ripe.net/api/v2/";
const KEY_FILE_ENV: &str = "RIPE_ATLAS_KEY_FILE";
const DEFAULT_KEY_FILE: &str = ".config/sereno/ripe-atlas-api-key";

/// Measurement status ids that still run or will run.
const ACTIVE_STATUS: [u32; 3] = [0, 1, 2];

pub struct Atlas {
    http: Client,
    key: Option<HeaderValue>,
}

#[derive(Deserialize)]
struct PageLink {
    next: Option<String>,
}

#[derive(Deserialize)]
struct Created {
    measurements: Vec<u64>,
}

#[derive(Deserialize)]
struct MeasurementStatus {
    status: Status,
}

#[derive(Deserialize)]
pub struct Status {
    pub id: u32,
    pub name: String,
}

impl Status {
    pub fn is_active(&self) -> bool {
        ACTIVE_STATUS.contains(&self.id)
    }
}

impl Atlas {
    /// Client for public endpoints; sends no key.
    ///
    /// # Errors
    /// [`LatencyError::Http`] if the TLS client cannot be built.
    pub fn public() -> Result<Self, LatencyError> {
        Ok(Self {
            http: Client::builder()
                .user_agent(concat!("smoke-latency/", env!("CARGO_PKG_VERSION")))
                .timeout(Duration::from_mins(5))
                .build()?,
            key: None,
        })
    }

    /// Client that sends `Authorization: Key …`, read from `$RIPE_ATLAS_KEY_FILE` or
    /// `~/.config/sereno/ripe-atlas-api-key`.
    ///
    /// # Errors
    /// [`LatencyError::Key`] if the key file is missing or empty.
    pub fn authenticated() -> Result<Self, LatencyError> {
        let path = match std::env::var_os(KEY_FILE_ENV) {
            Some(p) => PathBuf::from(p),
            None => std::env::home_dir()
                .ok_or_else(|| LatencyError::Key("no home directory".into()))?
                .join(DEFAULT_KEY_FILE),
        };
        let key = std::fs::read_to_string(&path)
            .map_err(|e| LatencyError::Key(format!("{}: {e}", path.display())))?;
        let key = key.trim();
        if key.is_empty() {
            return Err(LatencyError::Key(format!("{} is empty", path.display())));
        }
        let mut header = HeaderValue::from_str(&format!("Key {key}"))
            .map_err(|_| LatencyError::Key(format!("{} is not a valid key", path.display())))?;
        header.set_sensitive(true);
        Ok(Self {
            key: Some(header),
            ..Self::public()?
        })
    }

    /// Connected probes in `country` on `asn` carrying `tag`, across all pages.
    ///
    /// # Errors
    /// Transport, HTTP status or JSON errors.
    pub fn probes(&self, country: &str, asn: u32, tag: &str) -> Result<Vec<Probe>, LatencyError> {
        let mut url = endpoint("probes/")?;
        url.query_pairs_mut()
            .append_pair("country_code", country)
            .append_pair("asn_v4", &asn.to_string())
            .append_pair("status", "1")
            .append_pair("tags", tag)
            .append_pair("page_size", "500");
        let mut probes = Vec::new();
        let mut next = Some(url);
        while let Some(url) = next {
            let body = send(self.http.get(url))?;
            probes.extend(parse_probes(&body)?);
            next = serde_json::from_str::<PageLink>(&body)?
                .next
                .as_deref()
                .map(Url::parse)
                .transpose()
                .map_err(invalid_url)?;
        }
        Ok(probes)
    }

    /// `POST /measurements/`; ids come back in definition order.
    ///
    /// # Errors
    /// [`LatencyError::Key`] without a key; transport, HTTP status or JSON errors.
    pub fn create(&self, body: &serde_json::Value) -> Result<Vec<u64>, LatencyError> {
        let req = self.authorized(self.http.post(endpoint("measurements/")?).json(body))?;
        Ok(serde_json::from_str::<Created>(&send(req)?)?.measurements)
    }

    /// Raw body of `GET /measurements/{id}/results/`.
    ///
    /// # Errors
    /// Transport or HTTP status errors.
    pub fn results(&self, id: u64) -> Result<String, LatencyError> {
        let mut url = endpoint(&format!("measurements/{id}/results/"))?;
        url.query_pairs_mut().append_pair("format", "json");
        send(self.http.get(url))
    }

    /// # Errors
    /// Transport, HTTP status or JSON errors.
    pub fn status(&self, id: u64) -> Result<Status, LatencyError> {
        let mut url = endpoint(&format!("measurements/{id}/"))?;
        url.query_pairs_mut().append_pair("fields", "status");
        Ok(serde_json::from_str::<MeasurementStatus>(&send(self.http.get(url))?)?.status)
    }

    /// `DELETE /measurements/{id}/` stops a measurement.
    ///
    /// # Errors
    /// [`LatencyError::Key`] without a key; transport or HTTP status errors.
    pub fn stop(&self, id: u64) -> Result<(), LatencyError> {
        let req = self.authorized(self.http.delete(endpoint(&format!("measurements/{id}/"))?))?;
        send(req).map(drop)
    }

    fn authorized(&self, req: RequestBuilder) -> Result<RequestBuilder, LatencyError> {
        let key = self
            .key
            .clone()
            .ok_or_else(|| LatencyError::Key("not loaded".into()))?;
        Ok(req.header(AUTHORIZATION, key))
    }
}

fn endpoint(path: &str) -> Result<Url, LatencyError> {
    Url::parse(API)
        .and_then(|base| base.join(path))
        .map_err(invalid_url)
}

fn invalid_url(e: impl std::fmt::Display) -> LatencyError {
    LatencyError::Config(format!("invalid RIPE Atlas URL: {e}"))
}

fn send(req: RequestBuilder) -> Result<String, LatencyError> {
    let resp = req.send()?;
    let status = resp.status();
    let body = resp.text()?;
    if status.is_success() {
        Ok(body)
    } else {
        Err(LatencyError::Api {
            status: status.as_u16(),
            body,
        })
    }
}
