use axum::{
    extract::DefaultBodyLimit,
    middleware as axum_middleware,
    routing::{get, post},
    Router,
};
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::{DefaultMakeSpan, DefaultOnRequest, DefaultOnResponse, TraceLayer};
use tracing::Level;

use crate::{auth, routes, AppState};

pub fn build_router(state: AppState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let public = Router::new()
        .route("/health", get(health_check))
        .route("/api/voice/file/:filename", get(routes::voice::serve_voice))
        .route(
            "/api/voice/files/:filename",
            get(routes::voice::serve_voice),
        )
        .route("/api/calls/config", get(routes::calls::call_config))
        .with_state(state.clone());

    let protected = Router::new()
        .route("/api/voice/upload", post(routes::voice::upload_voice))
        .route("/api/calls/initiate", post(routes::calls::initiate_call))
        .route("/api/calls/:id/answer", post(routes::calls::answer_call))
        .route("/api/calls/:id/decline", post(routes::calls::decline_call))
        .route("/api/calls/:id/end", post(routes::calls::end_call))
        .route("/api/calls/:id/ice", post(routes::calls::ice_candidate))
        .route_layer(axum_middleware::from_fn_with_state(
            state.clone(),
            auth::auth_middleware,
        ))
        .with_state(state);

    public
        .merge(protected)
        .layer(DefaultBodyLimit::max(26 * 1024 * 1024))
        .layer(cors)
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(DefaultMakeSpan::new().include_headers(false))
                .on_request(DefaultOnRequest::new().level(Level::INFO))
                .on_response(DefaultOnResponse::new().level(Level::INFO)),
        )
}

async fn health_check() -> axum::response::Json<serde_json::Value> {
    axum::response::Json(serde_json::json!({
        "status": "ok",
        "service": "rust-voice-engine",
        "version": env!("CARGO_PKG_VERSION"),
    }))
}
