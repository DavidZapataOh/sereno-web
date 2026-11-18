//! OpenTelemetry bootstrap shared by Sereno's Rust services.

mod init;

pub use init::{Environment, TelemetryConfig, TelemetryError, TelemetryGuard, init};
#[cfg(feature = "testing")]
pub use init::{TestTelemetry, init_for_test};
