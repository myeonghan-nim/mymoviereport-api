use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction};
use utoipa::{IntoParams, ToSchema};

use crate::auth::extract::{AuthUser, MaybeAuthUser};
use crate::error::{AppError, ErrorResponse};
use crate::extract::{AppJson, AppPath, AppQuery};
use crate::pagination::{self, Page, PageQuery};
use crate::state::AppState;

pub const MAX_PER_PAGE: i64 = 24;

#[derive(Serialize, ToSchema)]
pub struct PostAuthor {
    id: i64,
    username: String,
}

#[derive(Serialize, ToSchema)]
pub struct PostMovie {
    id: i64,
    title_ko: String,
    poster_thumb_url: String,
}

#[derive(Serialize, ToSchema)]
pub struct PostResponse {
    id: i64,
    title: String,
    content: String,
    score: i16,
    published: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    author: PostAuthor,
    movie: PostMovie,
    /// 본문의 `#낱말`에서 `#`를 뗀 것. 본문에 나온 순서입니다.
    hashtags: Vec<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct CreatePostRequest {
    movie_id: i64,
    #[serde(flatten)]
    fields: UpdatePostRequest,
}

#[derive(Deserialize, ToSchema)]
pub struct UpdatePostRequest {
    /// 1자에서 100자
    title: String,
    /// 5,000자까지. 공백으로 구분된 `#낱말`은 해시태그가 됩니다.
    content: String,
    // Wider than the column so that an out-of-range score is a 422 and not a parse error.
    #[schema(minimum = 1, maximum = 10)]
    score: i64,
    /// false면 나만 볼 수 있습니다.
    published: bool,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct PostListQuery {
    /// 쪽 번호. 1부터 시작하고 기본값은 1입니다.
    page: Option<i64>,
    /// 한 쪽의 건수. 1에서 24까지이고 기본값은 24입니다.
    per_page: Option<i64>,
}

/// Which posts a list shows. Private posts are only ever shown to their author.
pub enum PostFilter {
    PublicAll,
    Movie { movie_id: i64, viewer: Option<i64> },
    Author { user_id: i64 },
}

/// The WHERE clause shared by every post query; `None` means "any".
#[derive(Default)]
struct Scope {
    post_id: Option<i64>,
    movie_id: Option<i64>,
    author_id: Option<i64>,
    viewer: Option<i64>,
}

impl From<PostFilter> for Scope {
    fn from(filter: PostFilter) -> Self {
        match filter {
            PostFilter::PublicAll => Self::default(),
            PostFilter::Movie { movie_id, viewer } => Self {
                movie_id: Some(movie_id),
                viewer,
                ..Self::default()
            },
            PostFilter::Author { user_id } => Self {
                author_id: Some(user_id),
                viewer: Some(user_id),
                ..Self::default()
            },
        }
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/posts", get(list_posts).post(create_post))
        .route(
            "/posts/{id}",
            get(get_post).put(update_post).delete(delete_post),
        )
        .route("/movies/{id}/posts", get(list_movie_posts))
}

/// Words that start with `#`, without the `#`, in order of first appearance.
pub fn extract_hashtags(content: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for word in content.split_whitespace() {
        let Some(tag) = word.strip_prefix('#') else {
            continue;
        };
        let length = tag.chars().count();
        if (1..=50).contains(&length) && !tag.contains('#') && !tags.iter().any(|t| t == tag) {
            tags.push(tag.to_string());
        }
    }
    tags
}

impl UpdatePostRequest {
    fn validate(&self) -> Result<i16, AppError> {
        let title_length = self.title.chars().count();
        if self.title.trim().is_empty() || title_length > 100 {
            return Err(AppError::Validation(
                "제목은 1자에서 100자까지입니다".to_string(),
            ));
        }
        // PostgreSQL text cannot hold a NUL; refusing it here keeps it from becoming a 500.
        if self.title.contains('\0') || self.content.contains('\0') {
            return Err(AppError::Validation(
                "제목과 본문에 쓸 수 없는 문자가 있습니다".to_string(),
            ));
        }
        if self.content.chars().count() > 5000 {
            return Err(AppError::Validation("본문은 5,000자까지입니다".to_string()));
        }
        match i16::try_from(self.score) {
            Ok(score) if (1..=10).contains(&score) => Ok(score),
            _ => Err(AppError::Validation(
                "점수는 1에서 10까지의 정수입니다".to_string(),
            )),
        }
    }
}

async fn select(
    pool: &PgPool,
    scope: &Scope,
    limit: i64,
    offset: i64,
) -> Result<Vec<PostResponse>, AppError> {
    let rows = sqlx::query!(
        r#"SELECT p.id, p.title, p.content, p.score, p.published, p.created_at, p.updated_at,
                  u.id AS author_id, u.username AS author_username,
                  m.id AS movie_id, m.title_ko AS movie_title_ko,
                  m.poster_thumb_url AS movie_poster_thumb_url,
                  ARRAY(SELECT h.tag FROM post_hashtags ph
                        JOIN hashtags h ON h.id = ph.hashtag_id
                        WHERE ph.post_id = p.id ORDER BY ph.position) AS "hashtags!"
           FROM posts p
           JOIN users u ON u.id = p.user_id
           JOIN movies m ON m.id = p.movie_id
           WHERE ($1::bigint IS NULL OR p.id = $1)
             AND ($2::bigint IS NULL OR p.movie_id = $2)
             AND ($3::bigint IS NULL OR p.user_id = $3)
             AND (p.published OR p.user_id = $4)
           ORDER BY p.id DESC
           LIMIT $5 OFFSET $6"#,
        scope.post_id,
        scope.movie_id,
        scope.author_id,
        scope.viewer,
        limit,
        offset
    )
    .fetch_all(pool)
    .await?;
    let posts = rows.into_iter().map(|row| PostResponse {
        id: row.id,
        title: row.title,
        content: row.content,
        score: row.score,
        published: row.published,
        created_at: row.created_at,
        updated_at: row.updated_at,
        author: PostAuthor {
            id: row.author_id,
            username: row.author_username,
        },
        movie: PostMovie {
            id: row.movie_id,
            title_ko: row.movie_title_ko,
            poster_thumb_url: row.movie_poster_thumb_url,
        },
        hashtags: row.hashtags,
    });
    Ok(posts.collect())
}

/// The post as `viewer` may see it; someone else's private post is `NotFound`, the same
/// as a post that does not exist.
async fn one(pool: &PgPool, post_id: i64, viewer: Option<i64>) -> Result<PostResponse, AppError> {
    let scope = Scope {
        post_id: Some(post_id),
        viewer,
        ..Scope::default()
    };
    select(pool, &scope, 1, 0)
        .await?
        .pop()
        .ok_or(AppError::NotFound)
}

pub async fn page_for(
    pool: &PgPool,
    filter: PostFilter,
    page: i64,
    per_page: i64,
) -> Result<Page<PostResponse>, AppError> {
    let scope = Scope::from(filter);
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM posts p
           WHERE ($1::bigint IS NULL OR p.movie_id = $1)
             AND ($2::bigint IS NULL OR p.user_id = $2)
             AND (p.published OR p.user_id = $3)"#,
        scope.movie_id,
        scope.author_id,
        scope.viewer
    )
    .fetch_one(pool)
    .await?;
    let items = select(pool, &scope, per_page, pagination::offset(page, per_page)).await?;
    Ok(Page::new(items, page, per_page, total))
}

async fn save_hashtags(
    tx: &mut Transaction<'_, Postgres>,
    post_id: i64,
    content: &str,
) -> Result<(), AppError> {
    let tags = extract_hashtags(content);
    sqlx::query!("DELETE FROM post_hashtags WHERE post_id = $1", post_id)
        .execute(&mut **tx)
        .await?;
    sqlx::query!(
        // Sorted, because two posts that add the same new tags in different order would
        // each wait for the other's uncommitted row and deadlock.
        "INSERT INTO hashtags (tag)
         SELECT tag FROM UNNEST($1::text[]) AS written(tag) ORDER BY tag
         ON CONFLICT (tag) DO NOTHING",
        &tags
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "INSERT INTO post_hashtags (post_id, hashtag_id, position)
         SELECT $1, h.id, written.position
         FROM UNNEST($2::text[]) WITH ORDINALITY AS written(tag, position)
         JOIN hashtags h ON h.tag = written.tag",
        post_id,
        &tags
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// 포스트를 씁니다
#[utoipa::path(
    post, path = "/posts", tag = "posts", request_body = CreatePostRequest,
    security(("bearer" = [])),
    responses(
        (status = 201, description = "작성됨", body = PostResponse),
        (status = 400, description = "본문이 JSON이 아니거나 형식이 틀림", body = ErrorResponse),
        (status = 401, description = "로그인이 필요함", body = ErrorResponse),
        (status = 404, description = "없는 대상", body = ErrorResponse),
        (status = 422, description = "입력 검증 실패", body = ErrorResponse),
    )
)]
async fn create_post(
    State(state): State<AppState>,
    user: AuthUser,
    AppJson(body): AppJson<CreatePostRequest>,
) -> Result<(StatusCode, Json<PostResponse>), AppError> {
    let score = body.fields.validate()?;

    let mut tx = state.pool.begin().await?;
    let post_id = sqlx::query_scalar!(
        "INSERT INTO posts (user_id, movie_id, title, content, score, published)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
        user.id,
        body.movie_id,
        body.fields.title,
        body.fields.content,
        score,
        body.fields.published
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| match error.as_database_error() {
        Some(db) if db.is_foreign_key_violation() => AppError::NotFound,
        _ => error.into(),
    })?;
    save_hashtags(&mut tx, post_id, &body.fields.content).await?;
    tx.commit().await?;

    let post = one(&state.pool, post_id, Some(user.id)).await?;
    Ok((StatusCode::CREATED, Json(post)))
}

/// 공개 포스트 최신순
#[utoipa::path(
    get, path = "/posts", tag = "posts", params(PostListQuery),
    responses(
        (status = 200, description = "공개 포스트", body = Page<PostResponse>),
        (status = 422, description = "입력 검증 실패", body = ErrorResponse),
    )
)]
async fn list_posts(
    State(state): State<AppState>,
    AppQuery(query): AppQuery<PostListQuery>,
) -> Result<Json<Page<PostResponse>>, AppError> {
    let page = pagination::page_number(query.page)?;
    let per_page = query.per_page.unwrap_or(MAX_PER_PAGE);
    if !(1..=MAX_PER_PAGE).contains(&per_page) {
        return Err(AppError::Validation(format!(
            "한 쪽은 1건에서 {MAX_PER_PAGE}건까지입니다"
        )));
    }
    let posts = page_for(&state.pool, PostFilter::PublicAll, page, per_page).await?;
    Ok(Json(posts))
}

/// 한 영화의 포스트
///
/// 공개 포스트를 최신순으로 줍니다. 토큰을 보내면 내 비공개 포스트도 들어 있습니다.
#[utoipa::path(
    get, path = "/movies/{id}/posts", tag = "posts",
    params(("id" = i64, Path, description = "영화 번호"), PageQuery),
    security((), ("bearer" = [])),
    responses(
        (status = 200, description = "한 쪽 24건", body = Page<PostResponse>),
        (status = 404, description = "없는 대상", body = ErrorResponse),
        (status = 422, description = "입력 검증 실패", body = ErrorResponse),
    )
)]
async fn list_movie_posts(
    State(state): State<AppState>,
    MaybeAuthUser(viewer): MaybeAuthUser,
    AppPath(movie_id): AppPath<i64>,
    AppQuery(query): AppQuery<PageQuery>,
) -> Result<Json<Page<PostResponse>>, AppError> {
    let page = pagination::page_number(query.page)?;
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM movies WHERE id = $1) AS "exists!""#,
        movie_id
    )
    .fetch_one(&state.pool)
    .await?;
    if !exists {
        return Err(AppError::NotFound);
    }
    let filter = PostFilter::Movie {
        movie_id,
        viewer: viewer.map(|user| user.id),
    };
    let posts = page_for(&state.pool, filter, page, MAX_PER_PAGE).await?;
    Ok(Json(posts))
}

/// 포스트 상세
///
/// 남의 비공개 포스트는 없는 포스트와 똑같이 404입니다.
#[utoipa::path(
    get, path = "/posts/{id}", tag = "posts", params(("id" = i64, Path, description = "포스트 번호")),
    security((), ("bearer" = [])),
    responses(
        (status = 200, description = "포스트", body = PostResponse),
        (status = 404, description = "없는 대상", body = ErrorResponse),
    )
)]
async fn get_post(
    State(state): State<AppState>,
    MaybeAuthUser(viewer): MaybeAuthUser,
    AppPath(post_id): AppPath<i64>,
) -> Result<Json<PostResponse>, AppError> {
    let viewer = viewer.map(|user| user.id);
    Ok(Json(one(&state.pool, post_id, viewer).await?))
}

/// `Forbidden` unless `user` wrote the post. A post the user may not even see is
/// `NotFound`, so that writing cannot be used to find out which private posts exist.
async fn require_owner(pool: &PgPool, post_id: i64, user: &AuthUser) -> Result<(), AppError> {
    let post = one(pool, post_id, Some(user.id)).await?;
    if post.author.id == user.id {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

/// 내 포스트를 고칩니다
#[utoipa::path(
    put, path = "/posts/{id}", tag = "posts", request_body = UpdatePostRequest,
    params(("id" = i64, Path, description = "포스트 번호")),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "고쳐짐", body = PostResponse),
        (status = 400, description = "본문이 JSON이 아니거나 형식이 틀림", body = ErrorResponse),
        (status = 401, description = "로그인이 필요함", body = ErrorResponse),
        (status = 403, description = "내 글이 아님", body = ErrorResponse),
        (status = 404, description = "없는 대상", body = ErrorResponse),
        (status = 422, description = "입력 검증 실패", body = ErrorResponse),
    )
)]
async fn update_post(
    State(state): State<AppState>,
    user: AuthUser,
    AppPath(post_id): AppPath<i64>,
    AppJson(body): AppJson<UpdatePostRequest>,
) -> Result<Json<PostResponse>, AppError> {
    require_owner(&state.pool, post_id, &user).await?;
    let score = body.validate()?;

    let mut tx = state.pool.begin().await?;
    sqlx::query!(
        "UPDATE posts SET title = $1, content = $2, score = $3, published = $4, updated_at = now()
         WHERE id = $5",
        body.title,
        body.content,
        score,
        body.published,
        post_id
    )
    .execute(&mut *tx)
    .await?;
    save_hashtags(&mut tx, post_id, &body.content).await?;
    tx.commit().await?;

    Ok(Json(one(&state.pool, post_id, Some(user.id)).await?))
}

/// 내 포스트를 지웁니다
#[utoipa::path(
    delete, path = "/posts/{id}", tag = "posts", params(("id" = i64, Path, description = "포스트 번호")),
    security(("bearer" = [])),
    responses(
        (status = 204, description = "지워짐"),
        (status = 401, description = "로그인이 필요함", body = ErrorResponse),
        (status = 403, description = "내 글이 아님", body = ErrorResponse),
        (status = 404, description = "없는 대상", body = ErrorResponse),
    )
)]
async fn delete_post(
    State(state): State<AppState>,
    user: AuthUser,
    AppPath(post_id): AppPath<i64>,
) -> Result<StatusCode, AppError> {
    require_owner(&state.pool, post_id, &user).await?;
    sqlx::query!("DELETE FROM posts WHERE id = $1", post_id)
        .execute(&state.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::extract_hashtags;

    #[test]
    fn extract_hashtags_rules() {
        let tags = extract_hashtags("좋다 #명작 #명작\n#a#b # #한글 끝");
        assert_eq!(tags, ["명작", "한글"]);

        let longest = "가".repeat(50);
        let too_long = "가".repeat(51);
        let tags = extract_hashtags(&format!("#{longest} #{too_long}"));
        assert_eq!(tags, [longest]);
    }
}
