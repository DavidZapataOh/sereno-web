//! `GET /readyz`: whether this instance can serve, as Caddy and the synthetic
//! check see it. `/healthz` only says the process is up.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use axum::{Json, extract::State, http::StatusCode};
use serde::Serialize;
use sqlx::PgPool;
use tokio::time::timeout;

/// The longest a probe waits on the database before calling it down.
const DB_TIMEOUT: Duration = Duration::from_secs(1);
const LOG_INTERVAL: Duration = Duration::from_secs(30);

/// What the probe checks.
#[derive(Clone, Debug)]
pub struct Readiness {
    pool: PgPool,
    failures_logged: Arc<LogLimiter>,
}

impl Readiness {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            failures_logged: Arc::default(),
        }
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

/// Why the database did not answer, in one word safe to log: the driver's
/// error text can carry connection details. The pool retries a refused
/// connection until its deadline, so a database that is down, unreachable
/// or hung reports `timeout`; a rejected sign-in or certificate fails at once.
pub(crate) fn failure_kind(error: &sqlx::Error) -> &'static str {
    match error {
        sqlx::Error::PoolTimedOut => "timeout",
        sqlx::Error::Tls(_) => "tls",
        // invalid_authorization_specification, invalid_password
        sqlx::Error::Database(db) if matches!(db.code().as_deref(), Some("28000" | "28P01")) => {
            "auth"
        }
        _ => "other",
    }
}

/// Lets one log line through per [`LOG_INTERVAL`]: Caddy probes every 5 s
/// per instance, and one line says as much as a hundred.
#[derive(Debug, Default)]
struct LogLimiter(Mutex<Option<Instant>>);

impl LogLimiter {
    fn allow(&self, now: Instant) -> bool {
        // An Option<Instant> holds no invariant a panic could break.
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if last.is_some_and(|last| now.duration_since(last) < LOG_INTERVAL) {
            return false;
        }
        *last = Some(now);
        true
    }
}

/// Takes the connection in a task of its own: a probe that gives up on one
/// still being opened leaves it to the pool. Dropped half-open instead, under
/// traffic, every one is abandoned and the pool never fills.
async fn select_one(pool: PgPool) -> Result<(), sqlx::Error> {
    let mut connection = tokio::spawn(async move { pool.acquire().await })
        .await
        .map_err(|_| sqlx::Error::WorkerCrashed)??;
    sqlx::query("SELECT 1").execute(&mut *connection).await?;
    Ok(())
}

/// `200` when every dependency answers, `503` otherwise; the body names each.
pub async fn readyz(State(readiness): State<Readiness>) -> (StatusCode, Json<ReadinessReport>) {
    let failure = match timeout(DB_TIMEOUT, select_one(readiness.pool.clone())).await {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(failure_kind(&error)),
        Err(_) => Some("timeout"),
    };
    if let Some(kind) = failure
        && readiness.failures_logged.allow(Instant::now())
    {
        tracing::warn!(failure = kind, "the database is not ready");
    }
    let db = if failure.is_none() {
        Check::Ok
    } else {
        Check::Unavailable
    };
    let status = if db == Check::Ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(ReadinessReport { db }))
}

#[cfg(test)]
mod tests {
    use std::{io, time::Instant};

    use super::*;

    #[test]
    fn failures_are_named_by_kind() {
        assert_eq!(
            failure_kind(&sqlx::Error::Tls("bad certificate".into())),
            "tls"
        );
        assert_eq!(failure_kind(&sqlx::Error::PoolTimedOut), "timeout");
        assert_eq!(failure_kind(&sqlx::Error::PoolClosed), "other");
        assert_eq!(
            failure_kind(&sqlx::Error::Io(io::ErrorKind::BrokenPipe.into())),
            "other"
        );
    }

    #[test]
    fn logs_at_most_once_every_30_seconds() {
        let limiter = LogLimiter::default();
        let start = Instant::now();
        assert!(limiter.allow(start));
        assert!(!limiter.allow(start + Duration::from_secs(29)));
        assert!(limiter.allow(start + Duration::from_secs(30)));
        assert!(!limiter.allow(start + Duration::from_secs(31)));
    }
}
