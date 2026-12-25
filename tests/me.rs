mod common;

use axum::http::StatusCode;
use common::{TEST_PASSWORD, TestApp};
use serde_json::{Value, json};
use sqlx::PgPool;

const NEW_PASSWORD: &str = "battery-staple";

async fn login(app: &TestApp, password: &str) -> StatusCode {
    let body = json!({ "username": "alice", "password": password });
    app.post_json("/auth/login", body).await.0
}

async fn change_password(
    app: &TestApp,
    token: &str,
    current: &str,
    new: &str,
) -> (StatusCode, Value) {
    let body = json!({ "current_password": current, "new_password": new });
    app.put_json_as(token, "/me/password", body).await
}

#[sqlx::test(migrations = "./migrations")]
async fn me_returns_profile(pool: PgPool) {
    let app = TestApp::new(pool);
    let token = app.signup("alice").await;

    let (status, body) = app.get_as(&token, "/me").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["username"], "alice");
    let mut keys: Vec<_> = body.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["created_at", "id", "username"]);
}

#[sqlx::test(migrations = "./migrations")]
async fn me_requires_login(pool: PgPool) {
    let app = TestApp::new(pool);

    for path in ["/me", "/me/posts"] {
        assert_eq!(app.get(path).await.0, StatusCode::UNAUTHORIZED, "{path}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn change_password_ok(pool: PgPool) {
    let app = TestApp::new(pool);
    let token = app.signup("alice").await;

    let (status, body) = change_password(&app, &token, TEST_PASSWORD, NEW_PASSWORD).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(login(&app, TEST_PASSWORD).await, StatusCode::UNAUTHORIZED);
    assert_eq!(login(&app, NEW_PASSWORD).await, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn change_password_wrong_current_is_422(pool: PgPool) {
    let app = TestApp::new(pool);
    let token = app.signup("alice").await;

    let (status, body) = change_password(&app, &token, "wrong-password", NEW_PASSWORD).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"]["code"], "validation");
    assert_eq!(login(&app, TEST_PASSWORD).await, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn change_password_validates_new(pool: PgPool) {
    let app = TestApp::new(pool);
    let token = app.signup("alice").await;

    let (status, _) = change_password(&app, &token, TEST_PASSWORD, "1234567").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(login(&app, TEST_PASSWORD).await, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn delete_me_removes_posts(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let alice = app.signup("alice").await;
    let bob = app.signup("bob").await;
    app.create_post(&alice, 1, 8, true).await;
    let kept = app.create_post(&bob, 1, 8, true).await;

    let (status, _) = app.delete_as(&alice, "/me").await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, posts) = app.get("/posts").await;
    assert_eq!(posts["total"], 1);
    assert_eq!(posts["items"][0]["id"], kept["id"]);
}

#[sqlx::test(migrations = "./migrations")]
async fn token_of_deleted_user_is_401(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    app.delete_as(&token, "/me").await;

    let (me, body) = app.get_as(&token, "/me").await;
    let post =
        json!({ "movie_id": 1, "title": "제목", "content": "", "score": 5, "published": true });
    let (create, _) = app.post_json_as(&token, "/posts", post).await;

    assert_eq!(me, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    assert_eq!(create, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn me_posts_includes_private(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let alice = app.signup("alice").await;
    let bob = app.signup("bob").await;
    let public = app.create_post(&alice, 1, 8, true).await;
    let private = app.create_post(&alice, 1, 8, false).await;
    app.create_post(&bob, 1, 8, true).await;

    let (status, body) = app.get_as(&alice, "/me/posts").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 2);
    assert_eq!(body["per_page"], 24);
    assert_eq!(body["items"][0]["id"], private["id"]);
    assert_eq!(body["items"][1]["id"], public["id"]);
}

/// A stolen token must not allow unlimited guesses at the current password.
#[sqlx::test(migrations = "./migrations")]
async fn change_password_guesses_are_limited(pool: PgPool) {
    let app = TestApp::new(pool);
    let token = app.signup("alice").await;
    for _ in 0..5 {
        let (status, _) = change_password(&app, &token, "wrong-password", NEW_PASSWORD).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    let (status, _) = change_password(&app, &token, TEST_PASSWORD, NEW_PASSWORD).await;

    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

/// Changing the password is how an owner cuts off a stolen token.
#[sqlx::test(migrations = "./migrations")]
async fn change_password_replaces_every_token(pool: PgPool) {
    let app = TestApp::new(pool);
    let this_device = app.signup("alice").await;
    let login = json!({ "username": "alice", "password": TEST_PASSWORD });
    let (_, other_device) = app.post_json("/auth/login", login).await;
    let other_device = other_device["token"].as_str().unwrap();

    let (status, body) = change_password(&app, &this_device, TEST_PASSWORD, NEW_PASSWORD).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let fresh = body["token"].as_str().unwrap();
    for old in [this_device.as_str(), other_device] {
        assert_eq!(app.get_as(old, "/me").await.0, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(app.get_as(fresh, "/me").await.0, StatusCode::OK);
}

/// Whoever holds a stolen token must not be able to lock the owner out of logging in.
#[sqlx::test(migrations = "./migrations")]
async fn change_password_guesses_do_not_block_login(pool: PgPool) {
    let app = TestApp::new(pool);
    let token = app.signup("alice").await;
    for _ in 0..5 {
        change_password(&app, &token, "wrong-password", NEW_PASSWORD).await;
    }

    assert_eq!(login(&app, TEST_PASSWORD).await, StatusCode::OK);
}
