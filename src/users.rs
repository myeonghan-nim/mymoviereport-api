use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;

use crate::error::AppError;
use crate::state::AppState;

const RANKS: i64 = 10;

/// Only the username and the count leave the server; never a `users` row as it is.
#[derive(Serialize)]
pub struct RankEntry {
    username: String,
    post_count: i64,
}

pub fn router() -> Router<AppState> {
    Router::new().route("/users/ranks", get(ranks))
}

/// Users by number of public posts; those with none are not listed.
async fn ranks(State(state): State<AppState>) -> Result<Json<Vec<RankEntry>>, AppError> {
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
