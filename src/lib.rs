pub mod auth;
pub mod config;
pub mod error;
pub mod extract;
pub mod me;
pub mod movies;
pub mod pagination;
pub mod posts;
pub mod seed;
pub mod state;
pub mod users;

use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};

use crate::error::AppError;
use crate::state::AppState;

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .merge(auth::router())
        .merge(me::router())
        .merge(movies::router())
        .merge(posts::router())
        .merge(users::router())
        .fallback(not_found)
        .with_state(state)
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

async fn not_found() -> AppError {
    AppError::NotFound
}
