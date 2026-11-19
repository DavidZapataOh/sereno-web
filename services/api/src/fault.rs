//! Answers a share of requests with `500`, so a rollback drill can make a
//! release fail on purpose. Built only with the `fault-injection` feature:
//! release binaries never contain it.

use std::{
    env,
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    task::{Context, Poll},
};

use axum::{
    http::{Request, StatusCode},
    response::{IntoResponse as _, Response},
};
use tower::{Layer, Service};

/// The share of requests to fail, from 0 to 1. Unset, nothing fails.
pub const RATIO_VAR: &str = "FAULT_5XX_RATIO";

#[derive(Debug, thiserror::Error)]
pub enum FaultError {
    #[error("{RATIO_VAR} must be a number from 0 to 1")]
    InvalidRatio,
    #[error("{RATIO_VAR} is allowed only when SERENO_ENV is local or staging")]
    NotADrillEnvironment,
}

#[derive(Clone, Debug)]
pub struct FaultLayer {
    ratio: f64,
    rng: Arc<Mutex<fastrand::Rng>>,
}

impl FaultLayer {
    /// # Errors
    ///
    /// Rejects a ratio outside `[0, 1]`, NaN included.
    pub fn new(ratio: f64) -> Result<Self, FaultError> {
        Self::with_rng(ratio, fastrand::Rng::new())
    }

    fn with_rng(ratio: f64, rng: fastrand::Rng) -> Result<Self, FaultError> {
        if !(0.0..=1.0).contains(&ratio) {
            return Err(FaultError::InvalidRatio);
        }
        Ok(Self {
            ratio,
            rng: Arc::new(Mutex::new(rng)),
        })
    }

    fn fails(&self) -> bool {
        // The generator holds no invariant a panic could break.
        self.rng
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .f64()
            < self.ratio
    }
}

/// The layer `FAULT_5XX_RATIO` asks for, if any.
///
/// # Errors
///
/// Rejects a value that is not a number from 0 to 1, so a drill never runs
/// with a ratio it did not ask for, and any ratio unless `SERENO_ENV` is
/// exactly `local` or `staging`, so a drill build that reaches production
/// (or runs without its environment) serves normally or not at all.
pub fn layer_from_env() -> Result<Option<FaultLayer>, FaultError> {
    let sereno_env = env::var("SERENO_ENV").ok();
    match env::var(RATIO_VAR) {
        Ok(value) => layer_from(Some(&value), sereno_env.as_deref()),
        Err(env::VarError::NotPresent) => layer_from(None, sereno_env.as_deref()),
        Err(env::VarError::NotUnicode(_)) => Err(FaultError::InvalidRatio),
    }
}

fn layer_from(
    value: Option<&str>,
    sereno_env: Option<&str>,
) -> Result<Option<FaultLayer>, FaultError> {
    let layer = value
        .map(|value| {
            value
                .trim()
                .parse()
                .map_err(|_| FaultError::InvalidRatio)
                .and_then(FaultLayer::new)
        })
        .transpose()?;
    // Fails closed: production, a variant of its name, or no value at all.
    if layer.is_some() && !matches!(sereno_env, Some("local" | "staging")) {
        return Err(FaultError::NotADrillEnvironment);
    }
    Ok(layer)
}

impl<S> Layer<S> for FaultLayer {
    type Service = Fault<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Fault {
            inner,
            layer: self.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Fault<S> {
    inner: S,
    layer: FaultLayer,
}

impl<S, B> Service<Request<B>> for Fault<S>
where
    S: Service<Request<B>, Response = Response>,
    S::Future: Send + 'static,
{
    type Response = Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: Request<B>) -> Self::Future {
        if self.layer.fails() {
            Box::pin(async { Ok(StatusCode::INTERNAL_SERVER_ERROR.into_response()) })
        } else {
            Box::pin(self.inner.call(request))
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::{
        Router,
        body::Body,
        http::{Request, StatusCode},
        routing::get,
    };
    use tower::ServiceExt as _;

    use super::*;

    #[test]
    fn ratio_0_05_fails_about_5_percent() {
        let layer = FaultLayer::with_rng(0.05, fastrand::Rng::with_seed(7)).expect("valid ratio");
        let failures = (0..100_000).filter(|_| layer.fails()).count();
        assert!((4_700..=5_300).contains(&failures), "{failures}");
    }

    #[test]
    fn ratio_out_of_range_is_rejected() {
        assert!(FaultLayer::new(1.5).is_err());
        assert!(FaultLayer::new(-0.01).is_err());
        assert!(FaultLayer::new(f64::NAN).is_err());
        assert!(FaultLayer::new(0.0).is_ok());
        assert!(FaultLayer::new(1.0).is_ok());
    }

    #[test]
    fn ratio_comes_from_the_variable_and_only_when_set() {
        assert!(matches!(layer_from(None, None), Ok(None)));
        assert!(
            matches!(layer_from(Some("0.05"), Some("staging")), Ok(Some(layer)) if (layer.ratio - 0.05).abs() < f64::EPSILON)
        );
        for invalid in ["", "five", "1.5", "NaN"] {
            assert!(
                matches!(
                    layer_from(Some(invalid), None),
                    Err(FaultError::InvalidRatio)
                ),
                "{invalid:?}"
            );
        }
    }

    #[test]
    fn faults_run_only_in_local_or_staging() {
        for env in ["local", "staging"] {
            assert!(
                matches!(layer_from(Some("0.05"), Some(env)), Ok(Some(_))),
                "{env}"
            );
        }
        for env in [Some("prod"), Some("Prod"), Some("prod "), Some(""), None] {
            assert!(
                matches!(
                    layer_from(Some("0.05"), env),
                    Err(FaultError::NotADrillEnvironment)
                ),
                "{env:?}"
            );
        }
        // Without a ratio nothing is injected, so any environment runs.
        assert!(matches!(layer_from(None, Some("prod")), Ok(None)));
        assert!(matches!(layer_from(None, None), Ok(None)));
    }

    async fn status(layer: FaultLayer) -> StatusCode {
        Router::new()
            .route("/readyz", get(|| async { "ok" }))
            .layer(layer)
            .oneshot(
                Request::get("/readyz")
                    .body(Body::empty())
                    .expect("valid request"),
            )
            .await
            .expect("router is infallible")
            .status()
    }

    #[tokio::test]
    async fn answers_500_at_ratio_1_and_passes_through_at_ratio_0() {
        assert_eq!(
            status(FaultLayer::new(1.0).expect("valid")).await,
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(
            status(FaultLayer::new(0.0).expect("valid")).await,
            StatusCode::OK
        );
    }
}
