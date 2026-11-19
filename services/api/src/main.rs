use std::{env, process::ExitCode};

use api::{
    AppState, recovery_marker,
    user_hash_key::{self, SharedUserHasher},
};
use sqlx::postgres::PgPoolOptions;
use telemetry::{TelemetryConfig, TelemetryGuard};
use tokio::{net::TcpListener, signal};

const DEFAULT_PORT: u16 = 8080;
/// Per process; two run during a deploy, well under a `db.t4g.micro`'s limit.
const DB_CONNECTIONS: u32 = 10;

/// `api` serves; `api migrate` applies the schema migrations and exits. The
/// deploy runs it as the `migrator` database user, before the new version serves.
#[tokio::main]
async fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    match (args.next().as_deref(), args.next()) {
        (None, _) => serve().await,
        (Some("migrate"), None) => migrate().await,
        _ => {
            eprintln!("usage: api [migrate]");
            ExitCode::from(2)
        }
    }
}

async fn migrate() -> ExitCode {
    let options = match store::connect_options_from_env().await {
        Ok(options) => options,
        Err(error) => {
            eprintln!("database: {error}");
            return ExitCode::FAILURE;
        }
    };
    match store::migrate::run_migrations(options).await {
        Ok(()) => {
            let latest = store::MIGRATOR.iter().map(|m| m.version).max().unwrap_or(0);
            println!("the schema is at migration {latest}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("migrate: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn serve() -> ExitCode {
    // Declared first so it is dropped last, after the server has drained.
    let _telemetry = start_telemetry();
    let pool = match store::pool_from_env(PgPoolOptions::new().max_connections(DB_CONNECTIONS)) {
        Ok(pool) => pool,
        Err(error) => {
            eprintln!("database: {error}");
            return ExitCode::FAILURE;
        }
    };
    // Runs for the life of the process; nothing awaits it.
    let _marker = recovery_marker::spawn_recovery_marker(pool.clone(), recovery_marker::INTERVAL);
    let state = AppState::new(pool);
    load_user_hash_key(&state.user_hasher);
    let app = api::router(state);
    #[cfg(feature = "fault-injection")]
    let app = match api::fault::layer_from_env() {
        Ok(Some(fault)) => app.layer(fault),
        Ok(None) => app,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };

    let port = match port_from_env() {
        Ok(port) => port,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };

    let listener = match TcpListener::bind(("0.0.0.0", port)).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("failed to bind 0.0.0.0:{port}: {error}");
            return ExitCode::FAILURE;
        }
    };

    if let Err(error) = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
    {
        eprintln!("server error: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Telemetry is optional: without its settings the API still serves, and
/// says so once on stderr.
fn start_telemetry() -> Option<TelemetryGuard> {
    match TelemetryConfig::from_env("api", env!("CARGO_PKG_VERSION")).and_then(telemetry::init) {
        Ok(guard) => Some(guard),
        Err(error) => {
            eprintln!("telemetry is off: {error}");
            None
        }
    }
}

/// Loads the key in the background, so startup never waits on Secrets Manager.
fn load_user_hash_key(hasher: &SharedUserHasher) {
    match env::var(user_hash_key::SECRET_ID_VAR) {
        Ok(secret_id) if !secret_id.is_empty() => {
            tokio::spawn(user_hash_key::keep_fresh(hasher.clone(), secret_id));
        }
        _ => tracing::warn!(
            "{} is not set; sereno.user_hash stays off",
            user_hash_key::SECRET_ID_VAR
        ),
    }
}

fn port_from_env() -> Result<u16, String> {
    match env::var("PORT") {
        Ok(value) => value.parse().map_err(|_| {
            format!("invalid PORT {value:?}: expected an integer between 0 and 65535")
        }),
        Err(env::VarError::NotPresent) => Ok(DEFAULT_PORT),
        Err(env::VarError::NotUnicode(_)) => Err("invalid PORT: value is not valid unicode".into()),
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("failed to install signal handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}
