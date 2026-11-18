//! Client spans for Postgres, following the stable OpenTelemetry database
//! semantic conventions (<https://opentelemetry.io/docs/specs/semconv/database/postgresql/>).
//!
//! A span names the operation and the table, never the query text or its
//! parameters, and an error keeps only its SQLSTATE and constraint name:
//! Postgres messages and details quote the offending values.

use std::{borrow::Cow, fmt};

use tracing::{Span, field::Empty};

/// Client span for one query, named `"{operation} {collection}"` (its
/// `db.query.summary`), e.g. `db::span("SELECT", "users")`.
///
/// Wrap the query future with `.instrument(db::span(..))`; it nests under the
/// current span.
#[must_use]
pub fn span(operation: &'static str, collection: &'static str) -> Span {
    let summary = format!("{operation} {collection}");
    tracing::info_span!(
        "db.query",
        otel.name = summary.as_str(),
        otel.kind = "client",
        otel.status_code = Empty,
        db.system.name = "postgresql",
        db.operation.name = operation,
        db.collection.name = collection,
        db.query.summary = summary.as_str(),
        db.response.status_code = Empty,
        error.type = Empty,
    )
}

/// Marks `span` as failed with `err`'s SQLSTATE (`db.response.status_code`
/// and `error.type`), or with its client-side kind when the server sent none.
pub fn record_error(span: &Span, err: &sqlx::Error) {
    let safe = SafeDbError::from(err);
    span.record("otel.status_code", "ERROR");
    match safe.sqlstate.as_deref() {
        Some(sqlstate) => {
            span.record("db.response.status_code", sqlstate);
            span.record("error.type", sqlstate);
        }
        None => {
            span.record("error.type", safe.kind);
        }
    }
}

/// A `sqlx::Error` reduced to what is safe to log: the SQLSTATE and the
/// constraint name of a server error, or the kind of a client-side one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafeDbError {
    /// `"database"` for errors the server returned; otherwise the client-side failure.
    pub kind: &'static str,
    pub sqlstate: Option<String>,
    pub constraint: Option<String>,
}

impl From<&sqlx::Error> for SafeDbError {
    fn from(err: &sqlx::Error) -> Self {
        if let Some(db) = err.as_database_error() {
            // Never `message()`, `detail` or `table`-scoped text: they quote row values.
            return Self {
                kind: "database",
                sqlstate: db.code().map(Cow::into_owned),
                constraint: db.constraint().map(str::to_owned),
            };
        }
        Self {
            kind: client_kind(err),
            sqlstate: None,
            constraint: None,
        }
    }
}

/// A fixed name per variant: their payloads (protocol text, decode errors,
/// column names) can echo data.
fn client_kind(err: &sqlx::Error) -> &'static str {
    match err {
        sqlx::Error::Configuration(_) => "configuration",
        sqlx::Error::InvalidArgument(_) => "invalid_argument",
        sqlx::Error::Io(_) => "io",
        sqlx::Error::Tls(_) => "tls",
        sqlx::Error::Protocol(_) => "protocol",
        sqlx::Error::RowNotFound => "row_not_found",
        sqlx::Error::TypeNotFound { .. } => "type_not_found",
        sqlx::Error::ColumnIndexOutOfBounds { .. } => "column_index_out_of_bounds",
        sqlx::Error::ColumnNotFound(_) => "column_not_found",
        sqlx::Error::ColumnDecode { .. } => "column_decode",
        sqlx::Error::Encode(_) => "encode",
        sqlx::Error::Decode(_) => "decode",
        sqlx::Error::PoolTimedOut => "pool_timed_out",
        sqlx::Error::PoolClosed => "pool_closed",
        sqlx::Error::WorkerCrashed => "worker_crashed",
        sqlx::Error::InvalidSavePointStatement => "invalid_savepoint_statement",
        sqlx::Error::BeginFailed => "begin_failed",
        _ => "other",
    }
}

impl fmt::Display for SafeDbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("database error")?;
        if self.kind != "database" {
            write!(f, " kind={}", self.kind)?;
        }
        if let Some(sqlstate) = &self.sqlstate {
            write!(f, " sqlstate={sqlstate}")?;
        }
        if let Some(constraint) = &self.constraint {
            write!(f, " constraint={constraint}")?;
        }
        Ok(())
    }
}

impl std::error::Error for SafeDbError {}
