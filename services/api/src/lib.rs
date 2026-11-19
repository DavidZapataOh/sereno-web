use axum::{
    Router,
    body::Body,
    extract::{FromRef, Request},
    routing::get,
};
use sentry_tower::NewSentryLayer;
use sqlx::PgPool;
use telemetry::http::http_trace_layer;

use crate::{readiness::Readiness, user_hash_key::SharedUserHasher};

#[cfg(feature = "fault-injection")]
pub mod fault;
pub mod readiness;
pub mod recovery_marker;
pub mod user_hash_key;

/// What the handlers share for the life of the process.
#[derive(Clone, Debug)]
pub struct AppState {
    pub user_hasher: SharedUserHasher,
    pub readiness: Readiness,
}

impl AppState {
    /// The hasher starts empty, until its key is read.
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self {
            user_hasher: SharedUserHasher::default(),
            readiness: Readiness::new(pool),
        }
    }
}

impl FromRef<AppState> for Readiness {
    fn from_ref(state: &AppState) -> Self {
        state.readiness.clone()
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/readyz", get(readiness::readyz))
        .layer(http_trace_layer())
        // Outermost, so every request, its span included, reports to a hub of its own.
        .layer(NewSentryLayer::<Request<Body>>::new_from_top())
        .with_state(state)
}
