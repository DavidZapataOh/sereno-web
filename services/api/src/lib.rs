use axum::{Router, body::Body, extract::Request, routing::get};
use sentry_tower::NewSentryLayer;
use telemetry::http::http_trace_layer;

use crate::user_hash_key::SharedUserHasher;

pub mod user_hash_key;

/// What the handlers share for the life of the process.
#[derive(Clone, Debug, Default)]
pub struct AppState {
    pub user_hasher: SharedUserHasher,
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .layer(http_trace_layer())
        // Outermost, so every request, its span included, reports to a hub of its own.
        .layer(NewSentryLayer::<Request<Body>>::new_from_top())
        .with_state(state)
}
