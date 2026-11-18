//! Sereno's Postgres schema and connection settings.

use sqlx::{ConnectOptions as _, postgres::PgConnectOptions};

#[cfg(feature = "testing")]
pub mod testing;

/// Schema migrations, in order.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Connect options for `url` that never log statements: sqlx's statement
/// and slow-statement logs carry the SQL text.
///
/// # Errors
///
/// Returns an error when `url` is not a valid Postgres connection URL.
pub fn connect_options(url: &str) -> Result<PgConnectOptions, sqlx::Error> {
    Ok(url.parse::<PgConnectOptions>()?.disable_statement_logging())
}
