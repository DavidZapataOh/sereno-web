use api::{AppState, router};
use axum::{
    body::Body,
    http::{Method, Request, Response, StatusCode, header},
};
use http_body_util::BodyExt;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

/// A database that refuses every connection: `/healthz` answers without it.
fn state() -> AppState {
    AppState::new(PgPoolOptions::new().connect_lazy_with(
        store::connect_options("postgres://sereno@127.0.0.1:1/sereno").expect("valid url"),
    ))
}

async fn send(method: Method, uri: &str) -> Response<Body> {
    router(state())
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .body(Body::empty())
                .expect("valid request"),
        )
        .await
        .expect("router is infallible")
}

async fn body(response: Response<Body>) -> String {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body is readable")
        .to_bytes();
    String::from_utf8(bytes.to_vec()).expect("body is utf-8")
}

#[tokio::test]
async fn healthz_ok() {
    let response = send(Method::GET, "/healthz").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/plain; charset=utf-8"
    );
    assert_eq!(body(response).await, "ok");
}

#[tokio::test]
async fn healthz_rejects_post() {
    assert_eq!(
        send(Method::POST, "/healthz").await.status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
}

#[tokio::test]
async fn unknown_path_is_404() {
    assert_eq!(send(Method::GET, "/").await.status(), StatusCode::NOT_FOUND);
}
