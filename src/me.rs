use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::auth::extract::AuthUser;
use crate::auth::{password, validate_password};
use crate::error::AppError;
use crate::extract::{AppJson, AppQuery};
use crate::pagination::{self, Page, PageQuery};
use crate::posts::{self, PostFilter, PostResponse};
use crate::state::AppState;

#[derive(Serialize)]
pub struct MeResponse {
    id: i64,
    username: String,
    created_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct ChangePassword {
    current_password: String,
    new_password: String,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/me", get(me).delete(withdraw))
        .route("/me/password", put(change_password))
        .route("/me/posts", get(my_posts))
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

async fn change_password(
    State(state): State<AppState>,
    user: AuthUser,
    AppJson(body): AppJson<ChangePassword>,
) -> Result<StatusCode, AppError> {
    let current_hash =
        sqlx::query_scalar!("SELECT password_hash FROM users WHERE id = $1", user.id)
            .fetch_one(&state.pool)
            .await?;
    if !password::verify(&body.current_password, Some(current_hash)).await? {
        return Err(AppError::Validation(
            "현재 비밀번호가 맞지 않습니다".to_string(),
        ));
    }
    validate_password(&body.new_password)?;

    let new_hash = password::hash(&body.new_password).await?;
    sqlx::query!(
        "UPDATE users SET password_hash = $1 WHERE id = $2",
        new_hash,
        user.id
    )
    .execute(&state.pool)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The user's posts go with the account; the foreign key cascades.
async fn withdraw(State(state): State<AppState>, user: AuthUser) -> Result<StatusCode, AppError> {
    sqlx::query!("DELETE FROM users WHERE id = $1", user.id)
        .execute(&state.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn my_posts(
    State(state): State<AppState>,
    user: AuthUser,
    AppQuery(query): AppQuery<PageQuery>,
) -> Result<Json<Page<PostResponse>>, AppError> {
    let page = pagination::page_number(query.page)?;
    let filter = PostFilter::Author { user_id: user.id };
    let posts = posts::page_for(&state.pool, filter, page, posts::MAX_PER_PAGE).await?;
    Ok(Json(posts))
}
