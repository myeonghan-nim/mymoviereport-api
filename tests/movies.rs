mod common;

use axum::http::StatusCode;
use common::{TestApp, encode, seed_json};
use serde_json::{Value, json};
use sqlx::PgPool;

fn seed_movies() -> Vec<Value> {
    seed_json()["movies"].as_array().unwrap().clone()
}

fn ids(people: &Value) -> Vec<i64> {
    let people = people.as_array().unwrap();
    people.iter().map(|p| p["id"].as_i64().unwrap()).collect()
}

fn items(body: &Value) -> &Vec<Value> {
    body["items"].as_array().unwrap()
}

#[sqlx::test(migrations = "./migrations")]
async fn genres_lists_18(pool: PgPool) {
    let app = TestApp::seeded(pool).await;

    let (status, body) = app.get("/genres").await;

    assert_eq!(status, StatusCode::OK);
    let ids = ids(&body);
    assert_eq!(ids.len(), 18);
    assert!(ids.is_sorted());
}

#[sqlx::test(migrations = "./migrations")]
async fn movies_first_page(pool: PgPool) {
    let app = TestApp::seeded(pool).await;

    let (status, body) = app.get("/movies").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(items(&body).len(), 12);
    assert_eq!(body["page"], 1);
    assert_eq!(body["per_page"], 12);
    assert_eq!(body["total"], 177);
}

#[sqlx::test(migrations = "./migrations")]
async fn movies_last_page(pool: PgPool) {
    let app = TestApp::seeded(pool).await;

    let (_, last) = app.get("/movies?page=15").await;
    let (status, beyond) = app.get("/movies?page=16").await;
    let (huge_status, huge) = app.get("/movies?page=9223372036854775807").await;

    assert_eq!(items(&last).len(), 9);
    assert_eq!(status, StatusCode::OK);
    assert_eq!(items(&beyond).len(), 0);
    assert_eq!(beyond["total"], 177);
    assert_eq!(huge_status, StatusCode::OK);
    assert_eq!(items(&huge).len(), 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn movies_bad_page_is_422(pool: PgPool) {
    let app = TestApp::seeded(pool).await;

    for page in ["0", "-1", "abc"] {
        let (status, body) = app.get(&format!("/movies?page={page}")).await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{page}");
        assert_eq!(body["error"]["code"], "validation");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn movies_filter_by_genre(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let movies = seed_movies();
    let genre = &movies[0]["genre_id"];
    let expected = movies.iter().filter(|m| &m["genre_id"] == genre).count();

    let (_, body) = app.get(&format!("/movies?genre={genre}")).await;

    assert_eq!(body["total"], expected);
    assert!(items(&body).iter().all(|m| &m["genre"]["id"] == genre));
}

#[sqlx::test(migrations = "./migrations")]
async fn movies_filter_by_score_range(pool: PgPool) {
    let app = TestApp::seeded(pool).await;

    let (_, body) = app.get("/movies?min_score=8&max_score=9").await;
    let (status, _) = app.get("/movies?min_score=9&max_score=8").await;

    assert!(!items(&body).is_empty());
    for movie in items(&body) {
        let score = movie["score"].as_f64().unwrap();
        assert!((8.0..=9.0).contains(&score), "{score}");
    }
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrations = "./migrations")]
async fn movies_sort_latest_puts_null_date_last(pool: PgPool) {
    let app = TestApp::seeded(pool).await;

    let (_, first) = app.get("/movies").await;
    let (_, last) = app.get("/movies?sort=latest&page=15").await;

    let dates: Vec<_> = items(&first)
        .iter()
        .map(|m| m["release_date"].as_str().unwrap())
        .collect();
    assert!(dates.is_sorted_by(|a, b| a >= b), "{dates:?}");
    assert_eq!(items(&last).last().unwrap()["release_date"], Value::Null);
}

#[sqlx::test(migrations = "./migrations")]
async fn movies_sort_score_desc(pool: PgPool) {
    let app = TestApp::seeded(pool).await;

    let (_, body) = app.get("/movies?sort=score").await;

    let scores: Vec<_> = items(&body)
        .iter()
        .map(|m| m["score"].as_f64().unwrap())
        .collect();
    assert!(scores.is_sorted_by(|a, b| a >= b), "{scores:?}");
    let best = seed_movies()
        .iter()
        .map(|m| m["score"].as_f64().unwrap())
        .fold(0.0, f64::max);
    assert_eq!(scores[0], best);
}

#[sqlx::test(migrations = "./migrations")]
async fn movies_search_matches_ko_and_en(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let movie = seed_movies()
        .into_iter()
        .find(|m| m["title_en"].as_str().unwrap().len() > 3)
        .unwrap();
    let title_ko: String = movie["title_ko"]
        .as_str()
        .unwrap()
        .chars()
        .take(2)
        .collect();
    let title_en = movie["title_en"].as_str().unwrap().to_uppercase();

    for q in [title_ko, title_en] {
        let (_, body) = app.get(&format!("/movies?q={}", encode(&q))).await;

        assert!(items(&body).iter().any(|m| m["id"] == movie["id"]), "{q}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn movies_search_treats_wildcards_literally(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let movies = seed_movies();

    for q in ["%", "_", "'", "\\"] {
        let expected = movies
            .iter()
            .filter(|m| {
                m["title_ko"].as_str().unwrap().contains(q)
                    || m["title_en"].as_str().unwrap().contains(q)
            })
            .count();

        let (status, body) = app.get(&format!("/movies?q={}", encode(q))).await;

        assert_eq!(status, StatusCode::OK, "{q}");
        assert_eq!(body["total"], expected, "{q}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn movie_detail_has_credits(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let movie = &seed_movies()[0];

    let (status, body) = app.get(&format!("/movies/{}", movie["id"])).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["title_ko"], movie["title_ko"]);
    assert_eq!(body["overview"], movie["overview"]);
    assert_eq!(body["poster_url"], movie["poster_url"]);
    assert_eq!(body["genre"]["id"], movie["genre_id"]);
    assert_eq!(json!(ids(&body["directors"])), movie["directors"]);
    assert_eq!(json!(ids(&body["cast"])), movie["cast"]);
    assert_eq!(body["post_count"], 0);
    assert_eq!(body["user_score_avg"], Value::Null);
}

#[sqlx::test(migrations = "./migrations")]
async fn movie_detail_missing_is_404(pool: PgPool) {
    let app = TestApp::seeded(pool).await;

    for id in ["999999", "abc"] {
        let (status, body) = app.get(&format!("/movies/{id}")).await;

        assert_eq!(status, StatusCode::NOT_FOUND, "{id}");
        assert_eq!(body["error"]["code"], "not_found");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn movie_detail_counts_public_posts_only(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    app.create_post(&token, 1, 8, true).await;
    app.create_post(&token, 1, 6, true).await;
    app.create_post(&token, 1, 1, false).await;

    let (_, body) = app.get("/movies/1").await;

    assert_eq!(body["post_count"], 2);
    assert_eq!(body["user_score_avg"], 7.0);
}

#[sqlx::test(migrations = "./migrations")]
async fn movies_rejects_values_the_database_cannot_take(pool: PgPool) {
    let app = TestApp::seeded(pool).await;

    for query in ["q=%00", "min_score=NaN", "max_score=NaN"] {
        let (status, body) = app.get(&format!("/movies?{query}")).await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}");
        assert_eq!(body["error"]["code"], "validation");
    }
}
