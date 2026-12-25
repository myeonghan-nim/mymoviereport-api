mod common;

use axum::http::StatusCode;
use common::{TestApp, seed_json};
use serde_json::{Value, json};
use sqlx::PgPool;

fn ids(movies: &Value) -> Vec<i64> {
    let movies = movies.as_array().unwrap();
    movies.iter().map(|m| m["id"].as_i64().unwrap()).collect()
}

/// Movie ids per genre for the two genres with the most movies, smaller genre id first.
fn two_big_genres() -> [(i64, Vec<i64>); 2] {
    let mut by_genre = std::collections::BTreeMap::<i64, Vec<i64>>::new();
    for movie in seed_json()["movies"].as_array().unwrap() {
        let genre = movie["genre_id"].as_i64().unwrap();
        by_genre
            .entry(genre)
            .or_default()
            .push(movie["id"].as_i64().unwrap());
    }
    let mut genres: Vec<_> = by_genre.into_iter().collect();
    genres.sort_by_key(|(_, movies)| std::cmp::Reverse(movies.len()));
    let mut top = [genres[0].clone(), genres[1].clone()];
    top.sort();
    top
}

/// The id of the movie with the lowest score, which never gets into a list by score alone.
fn worst_movie() -> i64 {
    let movies = seed_json()["movies"].as_array().unwrap().clone();
    let worst = movies.iter().min_by(|a, b| {
        a["score"]
            .as_f64()
            .partial_cmp(&b["score"].as_f64())
            .unwrap()
    });
    worst.unwrap()["id"].as_i64().unwrap()
}

#[sqlx::test(migrations = "./migrations")]
async fn hot_without_posts_is_top_scored(pool: PgPool) {
    let app = TestApp::seeded(pool).await;

    let (status, hot) = app.get("/movies/hot").await;
    let (_, top) = app.get("/movies?sort=score").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&hot).len(), 12);
    assert_eq!(hot, top["items"]);
}

#[sqlx::test(migrations = "./migrations")]
async fn hot_ranks_by_recent_public_posts(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    let (_, top) = app.get("/movies?sort=score&page=15").await;
    let [a, b] = [ids(&top["items"])[0], ids(&top["items"])[1]];
    let c = worst_movie();
    for (movie, published, count) in [(a, true, 2), (b, true, 1), (c, false, 3)] {
        for _ in 0..count {
            app.create_post(&token, movie, 8, published).await;
        }
    }

    let (_, hot) = app.get("/movies/hot").await;

    let hot = ids(&hot);
    assert_eq!(hot[..2], [a, b]);
    assert!(!hot.contains(&c));
    assert_eq!(hot.len(), 12);
}

#[sqlx::test(migrations = "./migrations")]
async fn hot_ignores_posts_older_than_7_days(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    let old = worst_movie();
    app.create_post(&token, old, 8, true).await;
    sqlx::query("UPDATE posts SET created_at = now() - interval '8 days'")
        .execute(&app.pool)
        .await
        .unwrap();

    let (_, hot) = app.get("/movies/hot").await;

    assert!(!ids(&hot).contains(&old));
}

#[sqlx::test(migrations = "./migrations")]
async fn hot_has_no_duplicates(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    let (_, top) = app.get("/movies?sort=score").await;
    app.create_post(&token, ids(&top["items"])[3], 8, true)
        .await;

    let (_, hot) = app.get("/movies/hot").await;

    let mut unique = ids(&hot);
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 12);
}

#[sqlx::test(migrations = "./migrations")]
async fn ranks_order_and_limit(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    for count in 1..=11 {
        let token = app.signup(&format!("user{count:02}")).await;
        for _ in 0..count {
            app.create_post(&token, 1, 8, true).await;
        }
    }

    let (status, ranks) = app.get("/users/ranks").await;

    assert_eq!(status, StatusCode::OK);
    let ranks = ranks.as_array().unwrap();
    assert_eq!(ranks.len(), 10);
    assert_eq!(ranks[0], json!({ "username": "user11", "post_count": 11 }));
    assert_eq!(ranks[9], json!({ "username": "user02", "post_count": 2 }));
}

#[sqlx::test(migrations = "./migrations")]
async fn ranks_excludes_private_and_zero(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let writer = app.signup("writer").await;
    let hidden = app.signup("hidden").await;
    app.signup("silent").await;
    app.create_post(&writer, 1, 8, true).await;
    app.create_post(&writer, 1, 8, false).await;
    app.create_post(&hidden, 1, 8, false).await;

    let (_, ranks) = app.get("/users/ranks").await;

    assert_eq!(ranks, json!([{ "username": "writer", "post_count": 1 }]));
}

#[sqlx::test(migrations = "./migrations")]
async fn ranks_tie_breaks_by_username(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    for username in ["carol", "alice", "bob"] {
        let token = app.signup(username).await;
        app.create_post(&token, 1, 8, true).await;
    }

    let (_, ranks) = app.get("/users/ranks").await;

    let names: Vec<_> = ranks
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["username"])
        .collect();
    assert_eq!(names, ["alice", "bob", "carol"]);
}

#[sqlx::test(migrations = "./migrations")]
async fn recommendations_empty_without_posts(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;

    let (status, body) = app.get_as(&token, "/me/recommendations").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!([]));
}

#[sqlx::test(migrations = "./migrations")]
async fn recommendations_follow_top_genre(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    let [(x, x_movies), (_, y_movies)] = two_big_genres();
    app.create_post(&token, x_movies[0], 9, true).await;
    app.create_post(&token, x_movies[1], 8, false).await;
    app.create_post(&token, y_movies[0], 10, true).await;

    let (_, body) = app.get_as(&token, "/me/recommendations").await;

    let movies = body.as_array().unwrap();
    assert_eq!(movies.len(), (x_movies.len() - 2).min(12));
    assert!(movies.iter().all(|m| m["genre"]["id"] == x));
    assert!(!ids(&body).contains(&x_movies[0]));
    assert!(!ids(&body).contains(&x_movies[1]));
    let scores: Vec<_> = movies
        .iter()
        .map(|m| m["score"].as_f64().unwrap())
        .collect();
    assert!(scores.is_sorted_by(|a, b| a >= b), "{scores:?}");
}

#[sqlx::test(migrations = "./migrations")]
async fn recommendations_tie_picks_lower_genre_id(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    let [(lower, lower_movies), (_, higher_movies)] = two_big_genres();
    app.create_post(&token, higher_movies[0], 7, true).await;
    app.create_post(&token, lower_movies[0], 7, true).await;

    let (_, body) = app.get_as(&token, "/me/recommendations").await;

    let movies = body.as_array().unwrap();
    assert!(!movies.is_empty());
    assert!(movies.iter().all(|m| m["genre"]["id"] == lower));
}

#[sqlx::test(migrations = "./migrations")]
async fn genre_stats_counts_my_posts(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let alice = app.signup("alice").await;
    let bob = app.signup("bob").await;
    let [(x, x_movies), (y, y_movies)] = two_big_genres();
    app.create_post(&alice, y_movies[0], 8, true).await;
    app.create_post(&alice, y_movies[1], 8, false).await;
    app.create_post(&alice, x_movies[0], 8, true).await;
    app.create_post(&bob, x_movies[0], 8, true).await;

    let (status, body) = app.get_as(&alice, "/me/genre-stats").await;

    assert_eq!(status, StatusCode::OK);
    let stats: Vec<_> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["genre"]["id"].as_i64().unwrap(),
                s["count"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(stats, [(y, 2), (x, 1)]);
    assert!(body[0]["genre"]["name"].is_string());
}

#[sqlx::test(migrations = "./migrations")]
async fn aggregates_require_login(pool: PgPool) {
    let app = TestApp::seeded(pool).await;

    for path in ["/me/recommendations", "/me/genre-stats"] {
        assert_eq!(app.get(path).await.0, StatusCode::UNAUTHORIZED, "{path}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn hot_tie_puts_higher_movie_id_first(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    let (_, low) = app.get("/movies?sort=score&page=15").await;
    let mut pair = [ids(&low["items"])[0], ids(&low["items"])[1]];
    pair.sort();
    app.create_post(&token, pair[1], 8, true).await;
    app.create_post(&token, pair[0], 8, true).await;

    let (_, hot) = app.get("/movies/hot").await;

    assert_eq!(ids(&hot)[..2], [pair[1], pair[0]]);
}

#[sqlx::test(migrations = "./migrations")]
async fn genre_stats_tie_puts_lower_genre_id_first(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    let [(lower, lower_movies), (higher, higher_movies)] = two_big_genres();
    app.create_post(&token, higher_movies[0], 8, true).await;
    app.create_post(&token, lower_movies[0], 8, true).await;

    let (_, body) = app.get_as(&token, "/me/genre-stats").await;

    assert_eq!(body[0]["genre"]["id"], lower);
    assert_eq!(body[1]["genre"]["id"], higher);
}
