use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction};

use crate::auth::extract::{AuthUser, MaybeAuthUser};
use crate::error::AppError;
use crate::extract::{AppJson, AppPath, AppQuery};
use crate::pagination::{self, Page, PageQuery};
use crate::state::AppState;

pub const MAX_PER_PAGE: i64 = 24;

#[derive(Serialize)]
pub struct PostAuthor {
    id: i64,
    username: String,
}

#[derive(Serialize)]
pub struct PostMovie {
    id: i64,
    title_ko: String,
    poster_thumb_url: String,
}

#[derive(Serialize)]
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
    hashtags: Vec<String>,
}

#[derive(Deserialize)]
struct CreatePost {
    movie_id: i64,
    #[serde(flatten)]
    fields: PostFields,
}

#[derive(Deserialize)]
struct PostFields {
    title: String,
    content: String,
    // Wider than the column so that an out-of-range score is a 422 and not a parse error.
    score: i64,
    published: bool,
}

#[derive(Deserialize)]
struct PostListQuery {
    page: Option<i64>,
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
        .route("/posts", get(list).post(create))
        .route("/posts/{id}", get(detail).put(update).delete(remove))
        .route("/movies/{id}/posts", get(list_for_movie))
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

impl PostFields {
    fn validate(&self) -> Result<i16, AppError> {
        let title_length = self.title.chars().count();
        if self.title.trim().is_empty() || title_length > 100 {
            return Err(AppError::Validation(
                "제목은 1자에서 100자까지입니다".to_string(),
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
        "INSERT INTO hashtags (tag) SELECT * FROM UNNEST($1::text[]) ON CONFLICT (tag) DO NOTHING",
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

async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    AppJson(body): AppJson<CreatePost>,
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

async fn list(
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

async fn list_for_movie(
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

async fn detail(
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

async fn update(
    State(state): State<AppState>,
    user: AuthUser,
    AppPath(post_id): AppPath<i64>,
    AppJson(body): AppJson<PostFields>,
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

async fn remove(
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
