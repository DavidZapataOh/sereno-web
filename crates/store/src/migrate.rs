//! Applies [`crate::MIGRATOR`] in a session that gives up rather than queues.
//!
//! A migration that waits for a lock makes every query behind it wait too, so
//! the session waits at most 3 s for any lock (`55P03` after that) and runs no
//! statement past 10 minutes. The migrator's advisory lock is a lock too: a
//! second run started while one is in progress fails after 3 s instead of
//! queueing. <https://www.postgresql.org/docs/18/runtime-config-client.html>

use sqlx::{
    PgPool,
    migrate::Migrator,
    postgres::{PgConnectOptions, PgPoolOptions},
};

const SESSION_SETTINGS: [(&str, &str); 2] =
    [("lock_timeout", "3s"), ("statement_timeout", "10min")];

/// Invalid plain indexes this session may drop. An index stays invalid when
/// `CREATE INDEX CONCURRENTLY` (or `REINDEX ... CONCURRENTLY`) fails; one being
/// built right now is invalid too, but its build holds a lock that makes the
/// drop wait, so the drop fails on the lock timeout and leaves it be.
/// Partitioned indexes (`relkind = 'I'`) are excluded: one created `ON ONLY`
/// a parent stays invalid by design until every partition's index is attached.
const INVALID_INDEXES: &str = "\
SELECT format('DROP INDEX CONCURRENTLY IF EXISTS %I.%I', n.nspname, c.relname)
FROM pg_index i
JOIN pg_class c ON c.oid = i.indexrelid
JOIN pg_namespace n ON n.oid = c.relnamespace
WHERE NOT i.indisvalid
  AND c.relkind = 'i'
  AND n.nspname NOT IN ('pg_catalog', 'pg_toast', 'information_schema')
  AND pg_has_role(c.relowner, 'USAGE')";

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
///
/// # Errors
///
/// Returns an error when the database cannot be reached, an invalid index
/// cannot be dropped, or a migration fails.
pub async fn apply(migrator: &Migrator, options: PgConnectOptions) -> Result<(), MigrateError> {
    let pool = session(options).await.map_err(MigrateError::Connect)?;
    let applied = async {
        drop_invalid_indexes(&pool).await?;
        migrator.run(&pool).await?;
        Ok(())
    }
    .await;
    pool.close().await;
    applied
}

async fn drop_invalid_indexes(pool: &PgPool) -> Result<(), MigrateError> {
    let drops: Vec<String> = sqlx::query_scalar(INVALID_INDEXES)
        .fetch_all(pool)
        .await
        .map_err(MigrateError::DropInvalidIndex)?;
    for drop in drops {
        tracing::warn!(statement = %drop, "dropping an invalid index left by an interrupted migration");
        // One statement per query: CONCURRENTLY refuses a transaction block.
        sqlx::raw_sql(sqlx::AssertSqlSafe(drop))
            .execute(pool)
            .await
            .map_err(MigrateError::DropInvalidIndex)?;
    }
    Ok(())
}
