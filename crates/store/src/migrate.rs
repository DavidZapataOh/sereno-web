//! Applies [`crate::MIGRATOR`] in a session that gives up rather than queues.
//!
//! A migration that waits for a lock makes every query behind it wait too, so
//! the session waits at most 3 s for any lock (`55P03` after that) and runs no
//! statement past 10 minutes. The migrator's advisory lock is a lock too: a
//! second run started while one is in progress fails after 3 s instead of
//! queueing. <https://www.postgresql.org/docs/18/runtime-config-client.html>

use sqlx::{
    PgConnection, PgPool,
    migrate::{Migrate as _, Migrator},
    postgres::{PgConnectOptions, PgPoolOptions},
};

const SESSION_SETTINGS: [(&str, &str); 2] =
    [("lock_timeout", "3s"), ("statement_timeout", "10min")];

/// Invalid plain indexes this session may drop, oldest first. An index stays
/// invalid when `CREATE INDEX CONCURRENTLY` (or `REINDEX ... CONCURRENTLY`)
/// fails. Partitioned indexes (`relkind = 'I'`) are excluded: one created
/// `ON ONLY` a parent stays invalid by design until every partition's index
/// is attached.
const INVALID_INDEXES: &str = "\
SELECT i.indexrelid::bigint
FROM pg_index i
JOIN pg_class c ON c.oid = i.indexrelid
JOIN pg_namespace n ON n.oid = c.relnamespace
WHERE NOT i.indisvalid
  AND c.relkind = 'i'
  AND n.nspname NOT IN ('pg_catalog', 'pg_toast', 'information_schema')
  AND pg_has_role(c.relowner, 'USAGE')
ORDER BY i.indexrelid";

/// The drop for index `$1`, if it is still invalid and no other session holds
/// or awaits a `ShareUpdateExclusiveLock` on its table. Every concurrent index
/// build holds that lock until it ends, so an index whose build is still
/// running (outside the migrations, which this session has locked out) is
/// left alone. Autovacuum takes the same lock but gives it up to the drop
/// (autovacuum cancels a worker that blocks a lock request), so its workers
/// do not count. `pg_locks` is readable by every role; `backend_type` only
/// with `pg_read_all_stats` (granted by the database bootstrap), and without
/// it every holder counts.
const DROP_IF_LEFTOVER: &str = "\
SELECT format('DROP INDEX CONCURRENTLY IF EXISTS %I.%I', n.nspname, c.relname)
FROM pg_index i
JOIN pg_class c ON c.oid = i.indexrelid
JOIN pg_namespace n ON n.oid = c.relnamespace
WHERE i.indexrelid = $1::bigint::oid
  AND NOT i.indisvalid
  AND NOT EXISTS (
    SELECT FROM pg_locks l
    LEFT JOIN pg_stat_activity a ON a.pid = l.pid
    WHERE l.locktype = 'relation'
      AND l.database = (SELECT oid FROM pg_database WHERE datname = current_database())
      AND l.relation = i.indrelid
      AND l.mode = 'ShareUpdateExclusiveLock'
      AND l.pid <> pg_backend_pid()
      AND a.backend_type IS DISTINCT FROM 'autovacuum worker'
  )";

#[derive(Debug, thiserror::Error)]
pub enum MigrateError {
    #[error("cannot connect to the database: {0}")]
    Connect(sqlx::Error),
    #[error("cannot drop an invalid index left by an interrupted migration: {0}")]
    DropInvalidIndex(sqlx::Error),
    #[error(transparent)]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

/// A pool of one connection whose session waits at most 3 s for a lock and
/// 10 minutes for a statement. The settings travel in the startup packet, so
/// they hold from the connection's first statement.
///
/// # Errors
///
/// Returns the driver's error when the connection cannot be made.
pub async fn session(options: PgConnectOptions) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.options(SESSION_SETTINGS))
        .await
}

/// Applies Sereno's schema migrations as [`apply`] does.
///
/// # Errors
///
/// See [`apply`].
pub async fn run_migrations(options: PgConnectOptions) -> Result<(), MigrateError> {
    apply(&crate::MIGRATOR, options).await
}

/// Applies `migrator`'s pending migrations in a [`session`], after dropping
/// the invalid indexes an interrupted `-- no-transaction` migration left
/// behind, so that its `CREATE INDEX CONCURRENTLY` runs again from scratch.
/// Both happen under the migrator's advisory lock, so a run never touches
/// the indexes another run is building.
///
/// # Errors
///
/// Returns an error when the database cannot be reached, the lock is not
/// granted within 3 s, an invalid index cannot be dropped, or a migration
/// fails.
pub async fn apply(migrator: &Migrator, options: PgConnectOptions) -> Result<(), MigrateError> {
    let pool = session(options).await.map_err(MigrateError::Connect)?;
    let applied = async {
        let mut conn = pool.acquire().await.map_err(MigrateError::Connect)?;
        conn.lock().await?;
        drop_invalid_indexes(&mut conn).await?;
        // Advisory locks nest within a session: the migrator takes the same
        // lock again and releases it once, so this one still holds.
        // `run_direct` is what `run` calls; `run` with a borrowed connection
        // fails a higher-ranked lifetime check once the future is spawned.
        // It is `#[doc(hidden)]` in sqlx 0.9.0, not a documented API: check
        // it again on any sqlx upgrade.
        migrator.run_direct(None, &mut *conn, false).await?;
        conn.unlock().await?;
        Ok(())
    }
    .await;
    // Closing the session also releases the lock after a failure.
    pool.close().await;
    applied
}

async fn drop_invalid_indexes(conn: &mut PgConnection) -> Result<(), MigrateError> {
    let invalid: Vec<i64> = sqlx::query_scalar(INVALID_INDEXES)
        .fetch_all(&mut *conn)
        .await
        .map_err(MigrateError::DropInvalidIndex)?;
    for index in invalid {
        let drop: Option<String> = sqlx::query_scalar(DROP_IF_LEFTOVER)
            .bind(index)
            .fetch_optional(&mut *conn)
            .await
            .map_err(MigrateError::DropInvalidIndex)?;
        let Some(drop) = drop else {
            tracing::warn!(
                index,
                "leaving an invalid index another session is building"
            );
            continue;
        };
        tracing::warn!(statement = %drop, "dropping an invalid index left by an interrupted migration");
        // One statement per query: CONCURRENTLY refuses a transaction block.
        sqlx::raw_sql(sqlx::AssertSqlSafe(drop))
            .execute(&mut *conn)
            .await
            .map_err(MigrateError::DropInvalidIndex)?;
    }
    Ok(())
}
