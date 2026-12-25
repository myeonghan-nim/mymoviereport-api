pub mod auth;
pub mod config;
pub mod error;
pub mod extract;
pub mod me;
pub mod movies;
pub mod openapi;
pub mod pagination;
pub mod posts;
pub mod seed;
pub mod state;
pub mod users;

use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_scalar::{Scalar, Servable};

use crate::error::AppError;
use crate::state::AppState;

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/openapi.json", get(openapi_json))
        .merge(Scalar::with_url("/docs", openapi::document()))
        .merge(auth::router())
        .merge(me::router())
        .merge(movies::router())
        .merge(posts::router())
        .merge(users::router())
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .with_state(state)
}

#[derive(Serialize, ToSchema)]
pub struct HealthResponse {
    #[schema(example = "ok")]
    status: &'static str,
}

/// 서버가 떠 있는지 확인합니다
#[utoipa::path(
    get, path = "/health", tag = "health",
    responses((status = 200, description = "정상", body = HealthResponse))
)]
async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}

async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(openapi::document())
}

async fn not_found() -> AppError {
    AppError::NotFound
}

async fn method_not_allowed() -> AppError {
    AppError::MethodNotAllowed
}
