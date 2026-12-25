mod common;

use axum::http::StatusCode;
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;

fn post_body() -> Value {
    json!({
        "movie_id": 1, "title": "다시 봐도 좋다", "content": "눈이 온다 #겨울 #명작",
        "score": 9, "published": true,
    })
}

fn with(mut body: Value, key: &str, value: Value) -> Value {
    body[key] = value;
    body
}

fn contains_post(page: &Value, post: &Value) -> bool {
    let items = page["items"].as_array().unwrap();
    items.iter().any(|item| item["id"] == post["id"])
}

#[sqlx::test(migrations = "./migrations")]
async fn create_post_requires_login(pool: PgPool) {
    let app = TestApp::seeded(pool).await;

    let (status, _) = app.post_json("/posts", post_body()).await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn create_post_ok(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;

    let (status, body) = app.post_json_as(&token, "/posts", post_body()).await;

    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["title"], "다시 봐도 좋다");
    assert_eq!(body["score"], 9);
    assert_eq!(body["published"], true);
    assert_eq!(body["author"]["username"], "alice");
    assert_eq!(body["movie"]["id"], 1);
    assert!(
        body["movie"]["poster_thumb_url"]
            .as_str()
            .unwrap()
            .starts_with("https://")
    );
    assert_eq!(body["hashtags"], json!(["겨울", "명작"]));
}

#[sqlx::test(migrations = "./migrations")]
async fn create_post_validates(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    let bad = [
        ("title", json!("가".repeat(101))),
        ("title", json!("")),
        ("title", json!("   ")),
        ("content", json!("가".repeat(5001))),
        ("score", json!(0)),
        ("score", json!(11)),
    ];

    for (key, value) in bad {
        let body = with(post_body(), key, value);
        let (status, body) = app.post_json_as(&token, "/posts", body).await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{key}");
        assert_eq!(body["error"]["code"], "validation");
    }
    let longest = with(post_body(), "title", json!("가".repeat(100)));
    let longest = with(longest, "content", json!("가".repeat(5000)));
    let (status, _) = app.post_json_as(&token, "/posts", longest).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[sqlx::test(migrations = "./migrations")]
async fn create_post_unknown_movie_is_404(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;

    let body = with(post_body(), "movie_id", json!(999_999));
    let (status, _) = app.post_json_as(&token, "/posts", body).await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "./migrations")]
async fn same_user_can_post_twice_on_one_movie(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;

    let first = app.create_post(&token, 1, 8, true).await;
    let second = app.create_post(&token, 1, 3, true).await;

    assert_ne!(first["id"], second["id"]);
}

#[sqlx::test(migrations = "./migrations")]
async fn private_post_hidden_from_others(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let alice = app.signup("alice").await;
    let bob = app.signup("bob").await;
    let post = app.create_post(&alice, 1, 8, false).await;
    let path = format!("/posts/{}", post["id"]);

    assert_eq!(app.get(&path).await.0, StatusCode::NOT_FOUND);
    assert_eq!(app.get_as(&bob, &path).await.0, StatusCode::NOT_FOUND);
    assert_eq!(app.get_as(&alice, &path).await.0, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn private_post_absent_from_public_lists(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let alice = app.signup("alice").await;
    let bob = app.signup("bob").await;
    let post = app.create_post(&alice, 1, 8, false).await;

    let (_, everyone) = app.get_as(&alice, "/posts").await;
    let (_, signed_out) = app.get("/movies/1/posts").await;
    let (_, other) = app.get_as(&bob, "/movies/1/posts").await;
    let (_, author) = app.get_as(&alice, "/movies/1/posts").await;

    assert!(!contains_post(&everyone, &post));
    assert!(!contains_post(&signed_out, &post));
    assert_eq!(signed_out["total"], 0);
    assert!(!contains_post(&other, &post));
    assert!(contains_post(&author, &post));
    assert_eq!(author["total"], 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn update_by_owner_rewrites_hashtags(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    let (_, post) = app.post_json_as(&token, "/posts", post_body()).await;
    let path = format!("/posts/{}", post["id"]);

    let change =
        json!({ "title": "고쳤다", "content": "#명작 #재관람", "score": 10, "published": false });
    let (status, updated) = app.put_json_as(&token, &path, change).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["title"], "고쳤다");
    assert_eq!(updated["score"], 10);
    assert_eq!(updated["published"], false);
    assert_eq!(updated["hashtags"], json!(["명작", "재관람"]));
    assert_eq!(updated["created_at"], post["created_at"]);
    assert_ne!(updated["updated_at"], post["updated_at"]);
    assert_eq!(app.get_as(&token, &path).await.1, updated);
}

#[sqlx::test(migrations = "./migrations")]
async fn update_and_delete_by_other_is_403(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let alice = app.signup("alice").await;
    let bob = app.signup("bob").await;
    let post = app.create_post(&alice, 1, 8, true).await;
    let path = format!("/posts/{}", post["id"]);

    let change = json!({ "title": "남의 글", "content": "", "score": 1, "published": true });
    let (put, _) = app.put_json_as(&bob, &path, change).await;
    let (delete, _) = app.delete_as(&bob, &path).await;

    assert_eq!(put, StatusCode::FORBIDDEN);
    assert_eq!(delete, StatusCode::FORBIDDEN);
    assert_eq!(app.get(&path).await.1, post);
}

#[sqlx::test(migrations = "./migrations")]
async fn others_private_post_cannot_be_probed_by_writing(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let alice = app.signup("alice").await;
    let bob = app.signup("bob").await;
    let post = app.create_post(&alice, 1, 8, false).await;
    let path = format!("/posts/{}", post["id"]);

    let change = json!({ "title": "남의 글", "content": "", "score": 1, "published": true });
    let (put, _) = app.put_json_as(&bob, &path, change).await;
    let (delete, _) = app.delete_as(&bob, &path).await;

    assert_eq!(put, StatusCode::NOT_FOUND);
    assert_eq!(delete, StatusCode::NOT_FOUND);
    assert_eq!(app.get_as(&alice, &path).await.0, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn delete_by_owner(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    let post = app.create_post(&token, 1, 8, true).await;
    let path = format!("/posts/{}", post["id"]);

    let (status, body) = app.delete_as(&token, &path).await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(body, Value::Null);
    assert_eq!(app.get_as(&token, &path).await.0, StatusCode::NOT_FOUND);
    assert_eq!(app.delete_as(&token, &path).await.0, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "./migrations")]
async fn posts_list_paging(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    let mut ids = Vec::new();
    for _ in 0..30 {
        ids.push(app.create_post(&token, 1, 8, true).await["id"].clone());
    }

    let (_, first) = app.get("/posts").await;
    let (_, second) = app.get("/posts?per_page=5&page=2").await;

    assert_eq!(first["items"].as_array().unwrap().len(), 24);
    assert_eq!(first["per_page"], 24);
    assert_eq!(first["total"], 30);
    assert_eq!(first["items"][0]["id"], ids[29]);
    let second: Vec<_> = second["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["id"])
        .collect();
    assert_eq!(second, [&ids[24], &ids[23], &ids[22], &ids[21], &ids[20]]);
    for query in ["per_page=25", "per_page=0", "page=0"] {
        let (status, _) = app.get(&format!("/posts?{query}")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn movie_posts_missing_movie_is_404(pool: PgPool) {
    let app = TestApp::seeded(pool).await;

    let (status, _) = app.get("/movies/999999/posts").await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Two writers that introduce the same new tags in opposite order used to deadlock.
#[sqlx::test(migrations = "./migrations")]
async fn concurrent_posts_with_the_same_new_hashtags_all_succeed(pool: PgPool) {
    let app = std::sync::Arc::new(TestApp::seeded(pool).await);
    let token = app.signup("alice").await;

    for round in 0..30 {
        let tags: Vec<String> = (0..5).map(|n| format!("#r{round}t{n}")).collect();
        let forward = tags.join(" ");
        let backward = tags.iter().rev().cloned().collect::<Vec<_>>().join(" ");
        let requests: Vec<_> = [forward, backward]
            .into_iter()
            .map(|content| {
                let (app, token) = (app.clone(), token.clone());
                let body = with(post_body(), "content", json!(content));
                tokio::spawn(async move { app.post_json_as(&token, "/posts", body).await })
            })
            .collect();

        for request in requests {
            let (status, body) = request.await.unwrap();
            assert_eq!(status, StatusCode::CREATED, "round {round}: {body}");
            assert_eq!(body["hashtags"].as_array().unwrap().len(), 5);
        }
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn nul_character_in_text_is_422(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;

    for key in ["title", "content"] {
        let body = with(post_body(), key, json!("a\u{0}b"));
        let (status, body) = app.post_json_as(&token, "/posts", body).await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{key}");
        assert_eq!(body["error"]["code"], "validation");
    }
}
