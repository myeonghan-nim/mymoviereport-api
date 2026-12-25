use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::extract::AuthUser;
use crate::auth::{TokenResponse, password, validate_password};
use crate::error::{AppError, ErrorResponse};
use crate::extract::{AppJson, AppQuery};
use crate::movies::{self, Genre, MovieSummary};
use crate::pagination::{self, Page, PageQuery};
use crate::posts::{self, PostFilter, PostResponse};
use crate::state::AppState;

#[derive(Serialize, ToSchema)]
pub struct MeResponse {
    id: i64,
    username: String,
    created_at: DateTime<Utc>,
}

#[derive(Serialize, ToSchema)]
pub struct GenreStat {
    genre: Genre,
    count: i64,
}

#[derive(Deserialize, ToSchema)]
pub struct ChangePasswordRequest {
    current_password: String,
    /// 8자에서 128자
    new_password: String,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/me", get(get_me).delete(delete_me))
        .route("/me/password", put(change_password))
        .route("/me/posts", get(list_my_posts))
        .route("/me/recommendations", get(list_recommendations))
        .route("/me/genre-stats", get(list_genre_stats))
}

/// 내 정보
#[utoipa::path(
    get, path = "/me", tag = "me",
    security(("bearer" = [])),
    responses((status = 200, description = "내 정보", body = MeResponse),
        (status = 401, description = "로그인이 필요함", body = ErrorResponse),)
)]
async fn get_me(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<MeResponse>, AppError> {
    let me = sqlx::query_as!(
        MeResponse,
        "SELECT id, username, created_at FROM users WHERE id = $1",
        user.id
    )
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(me))
}

/// 비밀번호를 바꿉니다
///
/// 이전에 받은 토큰은 모두 쓸 수 없게 되고, 응답의 새 토큰으로 이어서 씁니다.
/// 현재 비밀번호를 15분 안에 5번 틀리면 429입니다. 로그인 횟수와는 따로 셉니다.
#[utoipa::path(
    put, path = "/me/password", tag = "me", request_body = ChangePasswordRequest,
    security(("bearer" = [])),
    responses(
        (status = 200, description = "바뀜", body = TokenResponse),
        (status = 429, description = "현재 비밀번호를 너무 많이 틀림", body = ErrorResponse),
        (status = 400, description = "본문이 JSON이 아니거나 형식이 틀림", body = ErrorResponse),
        (status = 401, description = "로그인이 필요함", body = ErrorResponse),
        (status = 422, description = "입력 검증 실패", body = ErrorResponse),
    )
)]
async fn change_password(
    State(state): State<AppState>,
    user: AuthUser,
    AppJson(body): AppJson<ChangePasswordRequest>,
) -> Result<Json<TokenResponse>, AppError> {
    // A stolen token must not allow unlimited guesses.
    state.password_limiter.check(&user.username)?;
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
    let version = sqlx::query_scalar!(
        "UPDATE users SET password_hash = $1, token_version = token_version + 1
         WHERE id = $2 RETURNING token_version",
        new_hash,
        user.id
    )
    .fetch_one(&state.pool)
    .await?;
    state.password_limiter.reset(&user.username);
    let token = state.jwt.issue(user.id, version);
    Ok(Json(TokenResponse { token }))
}

/// 탈퇴합니다. 내 포스트도 함께 지워집니다
#[utoipa::path(
    delete, path = "/me", tag = "me",
    security(("bearer" = [])),
    responses((status = 204, description = "탈퇴됨"),
        (status = 401, description = "로그인이 필요함", body = ErrorResponse),)
)]
// The user's posts go with the account; the foreign key cascades.
async fn delete_me(State(state): State<AppState>, user: AuthUser) -> Result<StatusCode, AppError> {
    sqlx::query!("DELETE FROM users WHERE id = $1", user.id)
        .execute(&state.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// 내 포스트. 비공개도 들어 있습니다
#[utoipa::path(
    get, path = "/me/posts", tag = "me", params(PageQuery),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "최신순, 한 쪽 24건", body = Page<PostResponse>),
        (status = 401, description = "로그인이 필요함", body = ErrorResponse),
        (status = 422, description = "입력 검증 실패", body = ErrorResponse),
    )
)]
async fn list_my_posts(
    State(state): State<AppState>,
    user: AuthUser,
    AppQuery(query): AppQuery<PageQuery>,
) -> Result<Json<Page<PostResponse>>, AppError> {
    let page = pagination::page_number(query.page)?;
    let filter = PostFilter::Author { user_id: user.id };
    let posts = posts::page_for(&state.pool, filter, page, posts::MAX_PER_PAGE).await?;
    Ok(Json(posts))
}

const RECOMMENDATIONS: i64 = 12;

/// 추천 영화
///
/// 내가 쓴 포스트의 점수를 장르별로 더해 합이 가장 큰 장르를 고르고,
/// 그 장르에서 내가 포스트를 쓰지 않은 영화를 평점순으로 최대 12편 줍니다.
/// 포스트가 없으면 빈 배열입니다.
#[utoipa::path(
    get, path = "/me/recommendations", tag = "me",
    security(("bearer" = [])),
    responses((status = 200, description = "최대 12편", body = Vec<MovieSummary>),
        (status = 401, description = "로그인이 필요함", body = ErrorResponse),)
)]
// The formula is the one the 2019 original used.
async fn list_recommendations(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Vec<MovieSummary>>, AppError> {
    let ids = sqlx::query_scalar!(
        "SELECT m.id FROM movies m
         WHERE m.genre_id = (
                 SELECT liked.genre_id FROM posts p
                 JOIN movies liked ON liked.id = p.movie_id
                 WHERE p.user_id = $1
                 GROUP BY liked.genre_id
                 ORDER BY sum(p.score) DESC, liked.genre_id
                 LIMIT 1
               )
           AND NOT EXISTS (SELECT 1 FROM posts p WHERE p.user_id = $1 AND p.movie_id = m.id)
         ORDER BY m.score DESC, m.id DESC
         LIMIT $2",
        user.id,
        RECOMMENDATIONS
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(movies::summaries_by_ids(&state.pool, &ids).await?))
}

/// 내가 쓴 포스트의 장르별 건수
#[utoipa::path(
    get, path = "/me/genre-stats", tag = "me",
    security(("bearer" = [])),
    responses((status = 200, description = "많은 순", body = Vec<GenreStat>),
        (status = 401, description = "로그인이 필요함", body = ErrorResponse),)
)]
async fn list_genre_stats(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Vec<GenreStat>>, AppError> {
    let rows = sqlx::query!(
        r#"SELECT g.id, g.name, count(*) AS "count!" FROM posts p
           JOIN movies m ON m.id = p.movie_id
           JOIN genres g ON g.id = m.genre_id
           WHERE p.user_id = $1
           GROUP BY g.id
           ORDER BY count(*) DESC, g.id"#,
        user.id
    )
    .fetch_all(&state.pool)
    .await?;
    let stats = rows.into_iter().map(|row| GenreStat {
        genre: Genre {
            id: row.id,
            name: row.name,
        },
        count: row.count,
    });
    Ok(Json(stats.collect()))
}
