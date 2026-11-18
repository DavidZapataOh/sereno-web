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
    // Formatted only when a subscriber records the span.
    tracing::info_span!(
        "db.query",
        otel.name = %format_args!("{operation} {collection}"),
        otel.kind = "client",
        otel.status_code = Empty,
        db.system.name = "postgresql",
        db.operation.name = operation,
        db.collection.name = collection,
        db.query.summary = %format_args!("{operation} {collection}"),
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
            span.record("error.type", safe.kind.as_str());
        }
    }
}

/// A `sqlx::Error` reduced to what is safe to log: the SQLSTATE and the
/// constraint name of a server error, or the kind of a client-side one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafeDbError {
    pub kind: DbErrorKind,
    pub sqlstate: Option<String>,
    pub constraint: Option<String>,
}

/// Where a query failed: [`DbErrorKind::Database`] when the server returned
/// the error, otherwise the client-side failure, one per `sqlx::Error` variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DbErrorKind {
    Database,
    Configuration,
    InvalidArgument,
    Io,
    Tls,
    Protocol,
    RowNotFound,
    TypeNotFound,
    ColumnIndexOutOfBounds,
    ColumnNotFound,
    ColumnDecode,
    Encode,
    Decode,
    PoolTimedOut,
    PoolClosed,
    WorkerCrashed,
    InvalidSavePointStatement,
    BeginFailed,
    /// A variant added to `sqlx::Error` after this list was written.
    Other,
}

impl DbErrorKind {
    /// Low-cardinality name, used as `error.type` when there is no SQLSTATE.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Database => "database",
            Self::Configuration => "configuration",
            Self::InvalidArgument => "invalid_argument",
            Self::Io => "io",
            Self::Tls => "tls",
            Self::Protocol => "protocol",
            Self::RowNotFound => "row_not_found",
            Self::TypeNotFound => "type_not_found",
            Self::ColumnIndexOutOfBounds => "column_index_out_of_bounds",
            Self::ColumnNotFound => "column_not_found",
            Self::ColumnDecode => "column_decode",
            Self::Encode => "encode",
            Self::Decode => "decode",
            Self::PoolTimedOut => "pool_timed_out",
            Self::PoolClosed => "pool_closed",
            Self::WorkerCrashed => "worker_crashed",
            Self::InvalidSavePointStatement => "invalid_savepoint_statement",
            Self::BeginFailed => "begin_failed",
            Self::Other => "other",
        }
    }
}

impl From<&sqlx::Error> for SafeDbError {
    fn from(err: &sqlx::Error) -> Self {
        if let Some(db) = err.as_database_error() {
            // Never `message()`, `detail` or `table`-scoped text: they quote row values.
            return Self {
                kind: DbErrorKind::Database,
                sqlstate: db.code().map(Cow::into_owned),
                constraint: db.constraint().map(str::to_owned),
            };
        }
        Self {
            kind: DbErrorKind::from(err),
            sqlstate: None,
            constraint: None,
        }
    }
}

/// Matches on the variant only: the payloads (protocol text, decode errors,
/// column names) can echo data.
impl From<&sqlx::Error> for DbErrorKind {
    fn from(err: &sqlx::Error) -> Self {
        match err {
            sqlx::Error::Database(_) => Self::Database,
            sqlx::Error::Configuration(_) => Self::Configuration,
            sqlx::Error::InvalidArgument(_) => Self::InvalidArgument,
            sqlx::Error::Io(_) => Self::Io,
            sqlx::Error::Tls(_) => Self::Tls,
            sqlx::Error::Protocol(_) => Self::Protocol,
            sqlx::Error::RowNotFound => Self::RowNotFound,
            sqlx::Error::TypeNotFound { .. } => Self::TypeNotFound,
            sqlx::Error::ColumnIndexOutOfBounds { .. } => Self::ColumnIndexOutOfBounds,
            sqlx::Error::ColumnNotFound(_) => Self::ColumnNotFound,
            sqlx::Error::ColumnDecode { .. } => Self::ColumnDecode,
            sqlx::Error::Encode(_) => Self::Encode,
            sqlx::Error::Decode(_) => Self::Decode,
            sqlx::Error::PoolTimedOut => Self::PoolTimedOut,
            sqlx::Error::PoolClosed => Self::PoolClosed,
            sqlx::Error::WorkerCrashed => Self::WorkerCrashed,
            sqlx::Error::InvalidSavePointStatement => Self::InvalidSavePointStatement,
            sqlx::Error::BeginFailed => Self::BeginFailed,
            _ => Self::Other,
        }
    }
}

impl fmt::Display for SafeDbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("database error")?;
        if self.kind != DbErrorKind::Database {
            write!(f, " kind={}", self.kind.as_str())?;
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
