//! The recovery marker: a row the API rewrites every 30 s, so that a
//! restored copy of the database shows how recent it is.

use std::time::Duration;

use sqlx::PgPool;
use tokio::{
    task::JoinHandle,
    time::{MissedTickBehavior, interval},
};

use crate::readiness::failure_kind;

/// How often the API writes the marker.
pub const INTERVAL: Duration = Duration::from_secs(30);

const UPSERT: &str = "INSERT INTO recovery_marker (id, written_at) VALUES (1, now()) \
                      ON CONFLICT (id) DO UPDATE SET written_at = now()";

/// Writes the marker now and every `every` after, until `pool` closes. A
/// failed write is logged by kind and tried again at the next tick.
#[must_use]
pub fn spawn_recovery_marker(pool: PgPool, every: Duration) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticks = interval(every);
        // A slow write delays the next instead of bunching the missed ones.
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        while !pool.is_closed() {
            ticks.tick().await;
            if let Err(error) = sqlx::query(UPSERT).execute(&pool).await {
                tracing::warn!(
                    failure = failure_kind(&error),
                    "cannot write the recovery marker"
                );
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sqlx::{PgPool, postgres::PgPoolOptions};
    use tokio::time::{sleep, timeout};

    use super::*;

    /// Rows, and the latest `written_at` in microseconds since the epoch.
    async fn marker(pool: &PgPool) -> (i64, Option<i64>) {
        sqlx::query_as(
            "SELECT count(*), (extract(epoch FROM max(written_at)) * 1e6)::bigint FROM recovery_marker",
        )
            .fetch_one(pool)
            .await
            .expect("read the marker")
    }

    #[tokio::test]
    async fn recovery_marker_upserts_single_row() {
        let (_container, migrated) = store::testing::database(1).await;
        // The API signs in as app_api: the marker must work with its grants.
        let as_api = PgPoolOptions::new()
            .max_connections(1)
            .after_connect(|conn, _| {
                Box::pin(async move {
                    sqlx::query("SET ROLE app_api").execute(conn).await?;
                    Ok(())
                })
            })
            .connect_with((*migrated.connect_options()).clone())
            .await
            .expect("connect");
        let writer = spawn_recovery_marker(as_api, Duration::from_millis(100));

        let ticks = async {
            let mut seen = Vec::new();
            while seen.len() < 2 {
                if let (_, Some(at)) = marker(&migrated).await
                    && seen.last() != Some(&at)
                {
                    seen.push(at);
                }
                sleep(Duration::from_millis(20)).await;
            }
            seen
        };
        let seen = timeout(Duration::from_secs(5), ticks)
            .await
            .expect("two ticks within 5 s");
        writer.abort();

        assert!(seen[1] > seen[0], "written_at advances: {seen:?}");
        assert_eq!(marker(&migrated).await.0, 1, "one row, overwritten");
    }
}
