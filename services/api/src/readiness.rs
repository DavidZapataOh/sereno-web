//! `GET /readyz`: whether this instance can serve, as the canary and the
//! synthetic check see it. `/healthz`, which Caddy probes, only says the
//! process is up.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use axum::{Json, extract::State, http::StatusCode};
use serde::Serialize;
use sqlx::PgPool;
use tokio::{sync::Semaphore, time::timeout};

/// The longest a probe waits on the database before calling it down.
const DB_TIMEOUT: Duration = Duration::from_secs(1);
const LOG_INTERVAL: Duration = Duration::from_secs(30);

/// What the probe checks.
#[derive(Clone, Debug)]
pub struct Readiness {
    pool: PgPool,
    /// One permit per pool connection a probe may be waiting for.
    acquiring: Arc<Semaphore>,
    failures_logged: Arc<LogLimiter>,
}

impl Readiness {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        let connections = pool.options().get_max_connections() as usize;
        Self {
            pool,
            acquiring: Arc::new(Semaphore::new(connections)),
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

/// Lets one log line through per [`LOG_INTERVAL`]: anyone can probe, and one
/// line says as much as a hundred.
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
/// traffic, every one is abandoned and the pool never fills. The task keeps
/// its permit, so probes of a hung database do not pile up behind the pool.
async fn select_one(readiness: Readiness) -> Result<(), sqlx::Error> {
    let permit = readiness
        .acquiring
        .acquire_owned()
        .await
        .map_err(|_| sqlx::Error::PoolClosed)?;
    let mut connection = tokio::spawn(async move {
        let _permit = permit;
        readiness.pool.acquire().await
    })
    .await
    .map_err(|_| sqlx::Error::WorkerCrashed)??;
    sqlx::query("SELECT 1").execute(&mut *connection).await?;
    Ok(())
}

/// `200` when every dependency answers, `503` otherwise; the body names each.
pub async fn readyz(State(readiness): State<Readiness>) -> (StatusCode, Json<ReadinessReport>) {
    let failure = match timeout(DB_TIMEOUT, select_one(readiness.clone())).await {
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

    use sqlx::postgres::PgPoolOptions;
    use tokio::{net::TcpListener, runtime::Handle, task::JoinSet};

    use super::*;

    #[tokio::test]
    async fn probes_of_a_hung_database_leave_no_more_tasks_than_connections() {
        // Accepts connections in its backlog and never answers them.
        let hung = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = hung.local_addr().expect("address").port();
        let pool = PgPoolOptions::new()
            .max_connections(3)
            .connect_lazy(&format!("postgres://sereno@127.0.0.1:{port}/sereno"))
            .expect("valid url");
        let readiness = Readiness::new(pool);
        let before = Handle::current().metrics().num_alive_tasks();

        let mut probes = JoinSet::new();
        for _ in 0..50 {
            let readiness = readiness.clone();
            probes.spawn(async move {
                timeout(Duration::from_millis(100), select_one(readiness)).await
            });
        }
        let answers = probes.join_all().await;

        assert!(answers.iter().all(Result::is_err), "every probe times out");
        let left = Handle::current().metrics().num_alive_tasks() - before;
        assert!(left <= 3, "{left} tasks still wait for a connection");
    }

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
