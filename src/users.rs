use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use utoipa::ToSchema;

use crate::error::AppError;
use crate::state::AppState;

const RANKS: i64 = 10;

/// Only the username and the count leave the server; never a `users` row as it is.
#[derive(Serialize, ToSchema)]
pub struct RankEntry {
    username: String,
    /// 공개 포스트 수
    post_count: i64,
}

pub fn router() -> Router<AppState> {
    Router::new().route("/users/ranks", get(list_ranks))
}

/// 공개 포스트를 많이 쓴 10명
///
/// 공개 포스트가 없는 사용자는 나오지 않습니다.
#[utoipa::path(
    get, path = "/users/ranks", tag = "users",
    responses((status = 200, description = "많은 순, 최대 10명", body = Vec<RankEntry>))
)]
async fn list_ranks(State(state): State<AppState>) -> Result<Json<Vec<RankEntry>>, AppError> {
    let ranks = sqlx::query_as!(
        RankEntry,
        r#"SELECT u.username, count(*) AS "post_count!" FROM posts p
           JOIN users u ON u.id = p.user_id
           WHERE p.published
           GROUP BY u.id
           ORDER BY count(*) DESC, u.username
           LIMIT $1"#,
        RANKS
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(ranks))
}
