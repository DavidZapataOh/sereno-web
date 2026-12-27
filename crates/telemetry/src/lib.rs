//! OpenTelemetry bootstrap shared by Sereno's Rust services.

pub mod attributes;
#[cfg(feature = "sqlx")]
pub mod db;
#[cfg(feature = "http")]
pub mod http;
mod init;
pub mod metrics;
pub mod sentry;
#[cfg(feature = "temporal")]
pub mod temporal;
mod user_hash;

pub use init::{
    Environment, METRIC_EXPORT_INTERVAL, TelemetryConfig, TelemetryError, TelemetryGuard, init,
};
#[cfg(feature = "testing")]
pub use init::{TestTelemetry, init_for_test};
pub use user_hash::UserHasher;
