mod common;

use common::{TEST_PASSWORD, TestApp};
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test(migrations = "./migrations")]
async fn no_response_contains_password(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let credentials = json!({ "username": "alice", "password": TEST_PASSWORD });
    let post = json!({ "movie_id": 1, "title": "제목", "content": "본문 #태그", "score": 8, "published": true });

    let (_, signup) = app.post_json("/auth/signup", credentials.clone()).await;
    let token = signup["token"].as_str().unwrap().to_string();
    let (login_status, login) = app.post_json("/auth/login", credentials).await;
    let (_, created) = app.post_json_as(&token, "/posts", post.clone()).await;
    let post_path = format!("/posts/{}", created["id"]);
    let (update_status, updated) = app.put_json_as(&token, &post_path, post).await;
    assert!(login_status.is_success() && update_status.is_success());
    let mut bodies = vec![
        ("signup".to_string(), signup),
        ("login".to_string(), login),
        ("create post".to_string(), created),
        ("update post".to_string(), updated),
    ];
    let gets = [
        "/me",
        "/me/posts",
        "/me/recommendations",
        "/me/genre-stats",
        "/genres",
        "/movies",
        "/movies/hot",
        "/movies/1",
        "/movies/1/posts",
        "/posts",
        post_path.as_str(),
        "/users/ranks",
        "/health",
    ];
    for path in gets {
        let (status, body) = app.get_as(&token, path).await;
        assert!(status.is_success(), "{path} gave {status}");
        bodies.push((path.to_string(), body));
    }

    for (name, body) in bodies {
        let text = body.to_string().to_lowercase();
        assert!(!text.contains("password"), "{name} leaks a password field");
        assert!(!text.contains("argon2"), "{name} leaks a password hash");
    }
}
