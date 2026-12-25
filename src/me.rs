use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::auth::extract::AuthUser;
use crate::error::AppError;
use crate::state::AppState;

#[derive(Serialize)]
pub struct MeResponse {
    id: i64,
    username: String,
    created_at: DateTime<Utc>,
}

pub fn router() -> Router<AppState> {
    Router::new().route("/me", get(me))
}

async fn me(State(state): State<AppState>, user: AuthUser) -> Result<Json<MeResponse>, AppError> {
    let me = sqlx::query_as!(
        MeResponse,
        "SELECT id, username, created_at FROM users WHERE id = $1",
        user.id
    )
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(me))
}
