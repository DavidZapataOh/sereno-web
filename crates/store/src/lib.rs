//! Sereno's Postgres schema and how services connect to it.

use sqlx::{ConnectOptions as _, postgres::PgConnectOptions};

mod connect;
mod exchange_repository;
mod ledger_repository;
pub mod migrate;
mod origin_repository;
mod rate_repository;
mod report_repository;
mod repository;
#[cfg(feature = "testing")]
pub mod testing;
mod transfer_repository;

pub use connect::{
    ConfigError, ConnectError, Rds, Target, connect_options_from_env, pool_from_env,
};

pub use ledger_repository::Posted;
pub use origin_repository::Recorded;
pub use rate_repository::RateResponse;
pub use repository::{NewAccount, NewBusiness, NewContract, Store, StoreError, UnitOfWork};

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
