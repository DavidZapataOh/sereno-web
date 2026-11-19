//! `GET /readyz`: whether this instance can serve, as Caddy and the synthetic
//! check see it. `/healthz` only says the process is up.

use std::time::Duration;

use axum::{Json, extract::State, http::StatusCode};
use serde::Serialize;
use sqlx::PgPool;
use tokio::time::timeout;

/// The longest a probe waits on the database before calling it down.
const DB_TIMEOUT: Duration = Duration::from_secs(1);

/// What the probe checks.
#[derive(Clone, Debug)]
pub struct Readiness {
    pool: PgPool,
}

impl Readiness {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// One entry per dependency.
#[derive(Debug, Serialize)]
pub struct ReadinessReport {
    pub db: Check,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Check {
    Ok,
    Unavailable,
}

/// `200` when every dependency answers, `503` otherwise; the body names each.
pub async fn readyz(State(readiness): State<Readiness>) -> (StatusCode, Json<ReadinessReport>) {
    let db = match timeout(DB_TIMEOUT, sqlx::query("SELECT 1").execute(&readiness.pool)).await {
        Ok(Ok(_)) => Check::Ok,
        Ok(Err(_)) | Err(_) => Check::Unavailable,
    };
    let status = if db == Check::Ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(ReadinessReport { db }))
}
