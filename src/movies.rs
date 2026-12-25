use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use utoipa::{IntoParams, ToSchema};

use crate::error::{AppError, ErrorResponse};
use crate::extract::{AppPath, AppQuery};
use crate::pagination::{self, Page};
use crate::state::AppState;

const PER_PAGE: i64 = 12;

#[derive(Serialize, ToSchema)]
pub struct Genre {
    pub id: i64,
    pub name: String,
}

#[derive(Serialize, ToSchema)]
pub struct Person {
    pub id: i64,
    pub name: String,
}

#[derive(Serialize, ToSchema)]
pub struct MovieSummary {
    pub id: i64,
    pub title_ko: String,
    pub title_en: String,
    /// 2019년 수집 당시의 관람객 평점. 0은 평점이 없다는 뜻입니다.
    pub score: f64,
    pub poster_thumb_url: String,
    /// 개봉일을 모르면 null
    pub release_date: Option<NaiveDate>,
    pub genre: Genre,
}

#[derive(Serialize, ToSchema)]
pub struct MovieDetail {
    #[serde(flatten)]
    summary: MovieSummary,
    overview: String,
    poster_url: String,
    certification: String,
    directors: Vec<Person>,
    cast: Vec<Person>,
    /// 공개 포스트 수
    post_count: i64,
    /// 공개 포스트 점수의 평균. 포스트가 없으면 null
    user_score_avg: Option<f64>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct MovieQuery {
    /// 한글 제목이나 영문 제목에 들어 있는 글자. 대소문자를 가리지 않습니다.
    q: Option<String>,
    /// 장르 번호
    genre: Option<i64>,
    /// 최저 평점. 기본값 0
    min_score: Option<f64>,
    /// 최고 평점. 기본값 10
    max_score: Option<f64>,
    /// `latest`는 개봉일이 늦은 순, `score`는 평점이 높은 순. 기본값 `latest`
    #[param(inline)]
    sort: Option<MovieSort>,
    /// 쪽 번호. 1부터 시작하고 기본값은 1입니다.
    page: Option<i64>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum MovieSort {
    Latest,
    Score,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/genres", get(list_genres))
        .route("/movies", get(list_movies))
        .route("/movies/hot", get(list_hot_movies))
        .route("/movies/{id}", get(get_movie))
}

/// 장르 목록
#[utoipa::path(
    get, path = "/genres", tag = "movies",
    responses((status = 200, description = "번호순", body = Vec<Genre>))
)]
async fn list_genres(State(state): State<AppState>) -> Result<Json<Vec<Genre>>, AppError> {
    let genres = sqlx::query_as!(Genre, "SELECT id, name FROM genres ORDER BY id")
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(genres))
}

/// 영화 목록
#[utoipa::path(
    get, path = "/movies", tag = "movies", params(MovieQuery),
    responses(
        (status = 200, description = "한 쪽 12편", body = Page<MovieSummary>),
        (status = 422, description = "입력 검증 실패", body = ErrorResponse),
    )
)]
async fn list_movies(
    State(state): State<AppState>,
    AppQuery(query): AppQuery<MovieQuery>,
) -> Result<Json<Page<MovieSummary>>, AppError> {
    let page = pagination::page_number(query.page)?;
    let min_score = query.min_score.unwrap_or(0.0);
    let max_score = query.max_score.unwrap_or(10.0);
    if min_score.is_nan() || max_score.is_nan() || min_score > max_score {
        return Err(AppError::Validation(
            "평점 범위가 올바르지 않습니다".to_string(),
        ));
    }
    let q = query.q.as_deref().unwrap_or("");
    // PostgreSQL text cannot hold a NUL; refusing it here keeps it from becoming a 500.
    if q.contains('\0') {
        return Err(AppError::Validation(
            "검색어에 쓸 수 없는 문자가 있습니다".to_string(),
        ));
    }
    let pattern = contains_pattern(q);
    let by_score = matches!(query.sort, Some(MovieSort::Score));

    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM movies
           WHERE (title_ko ILIKE $1 OR title_en ILIKE $1)
             AND ($2::bigint IS NULL OR genre_id = $2)
             AND score BETWEEN $3 AND $4"#,
        pattern,
        query.genre,
        min_score,
        max_score
    )
    .fetch_one(&state.pool)
    .await?;
    // One statement serves both orders: the CASE that does not apply is NULL for every
    // row and so decides nothing.
    let ids = sqlx::query_scalar!(
        "SELECT id FROM movies
         WHERE (title_ko ILIKE $1 OR title_en ILIKE $1)
           AND ($2::bigint IS NULL OR genre_id = $2)
           AND score BETWEEN $3 AND $4
         ORDER BY CASE WHEN $5::boolean THEN score END DESC,
                  CASE WHEN NOT $5::boolean THEN release_date END DESC NULLS LAST,
                  id DESC
         LIMIT $6 OFFSET $7",
        pattern,
        query.genre,
        min_score,
        max_score,
        by_score,
        PER_PAGE,
        pagination::offset(page, PER_PAGE)
    )
    .fetch_all(&state.pool)
    .await?;

    let items = summaries_by_ids(&state.pool, &ids).await?;
    Ok(Json(Page::new(items, page, PER_PAGE, total)))
}

/// 인기 영화 12편
///
/// 최근 7일 동안 공개 포스트가 많이 달린 순입니다.
/// 12편에 모자라면 나머지 영화를 평점순으로 채웁니다.
#[utoipa::path(
    get, path = "/movies/hot", tag = "movies",
    responses((status = 200, description = "항상 12편", body = Vec<MovieSummary>))
)]
async fn list_hot_movies(
    State(state): State<AppState>,
) -> Result<Json<Vec<MovieSummary>>, AppError> {
    let ids = sqlx::query_scalar!(
        "WITH recent AS (
           SELECT movie_id, count(*) AS posts FROM posts
           WHERE published AND created_at > now() - interval '7 days'
           GROUP BY movie_id
         )
         SELECT m.id FROM movies m
         LEFT JOIN recent ON recent.movie_id = m.id
         ORDER BY recent.posts DESC NULLS LAST,
                  CASE WHEN recent.posts IS NULL THEN m.score END DESC,
                  m.id DESC
         LIMIT $1",
        PER_PAGE
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(summaries_by_ids(&state.pool, &ids).await?))
}

/// A LIKE pattern that finds `q` anywhere, with LIKE's own special characters escaped.
/// An empty `q` gives `%%`, which matches every title.
fn contains_pattern(q: &str) -> String {
    let escaped = q
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

#[cfg(test)]
mod tests {
    use super::contains_pattern;

    #[test]
    fn contains_pattern_escapes_what_like_treats_specially() {
        assert_eq!(contains_pattern(""), "%%");
        assert_eq!(contains_pattern("겨울"), "%겨울%");
        assert_eq!(contains_pattern(r"50%_\"), r"%50\%\_\\%");
    }
}

/// Summaries in the order of `ids`; ids that match no movie are skipped.
pub async fn summaries_by_ids(pool: &PgPool, ids: &[i64]) -> Result<Vec<MovieSummary>, AppError> {
    let rows = sqlx::query!(
        r#"SELECT m.id, m.title_ko, m.title_en, m.score, m.poster_thumb_url, m.release_date,
                  g.id AS genre_id, g.name AS genre_name
           FROM UNNEST($1::bigint[]) WITH ORDINALITY AS wanted(id, position)
           JOIN movies m ON m.id = wanted.id
           JOIN genres g ON g.id = m.genre_id
           ORDER BY wanted.position"#,
        ids
    )
    .fetch_all(pool)
    .await?;
    let summaries = rows.into_iter().map(|row| MovieSummary {
        id: row.id,
        title_ko: row.title_ko,
        title_en: row.title_en,
        score: row.score,
        poster_thumb_url: row.poster_thumb_url,
        release_date: row.release_date,
        genre: Genre {
            id: row.genre_id,
            name: row.genre_name,
        },
    });
    Ok(summaries.collect())
}

/// 영화 상세
#[utoipa::path(
    get, path = "/movies/{id}", tag = "movies", params(("id" = i64, Path, description = "영화 번호")),
    responses(
        (status = 200, description = "영화", body = MovieDetail),
        (status = 404, description = "없는 대상", body = ErrorResponse),
    )
)]
async fn get_movie(
    State(state): State<AppState>,
    AppPath(id): AppPath<i64>,
) -> Result<Json<MovieDetail>, AppError> {
    let summary = summaries_by_ids(&state.pool, &[id])
        .await?
        .pop()
        .ok_or(AppError::NotFound)?;
    // Private posts are left out of both numbers, or they would leak that such posts exist.
    let extra = sqlx::query!(
        r#"SELECT m.overview, m.poster_url, m.certification,
                  count(p.id) AS "post_count!", avg(p.score)::float8 AS user_score_avg
           FROM movies m
           LEFT JOIN posts p ON p.movie_id = m.id AND p.published
           WHERE m.id = $1
           GROUP BY m.id"#,
        id
    )
    .fetch_one(&state.pool)
    .await?;
    let credits = sqlx::query!(
        "SELECT p.id, p.name, c.role FROM movie_credits c
         JOIN people p ON p.id = c.person_id
         WHERE c.movie_id = $1
         ORDER BY p.id",
        id
    )
    .fetch_all(&state.pool)
    .await?;

    let (mut directors, mut cast) = (Vec::new(), Vec::new());
    for credit in credits {
        let person = Person {
            id: credit.id,
            name: credit.name,
        };
        match credit.role.as_str() {
            "director" => directors.push(person),
            _ => cast.push(person),
        }
    }
    Ok(Json(MovieDetail {
        summary,
        overview: extra.overview,
        poster_url: extra.poster_url,
        certification: extra.certification,
        directors,
        cast,
        post_count: extra.post_count,
        user_score_avg: extra.user_score_avg,
    }))
}
