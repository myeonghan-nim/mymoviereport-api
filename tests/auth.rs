mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::{TEST_PASSWORD, TEST_SECRET, TestApp};
use mymoviereport_api::auth::token::Jwt;
use serde_json::{Value, json};
use sqlx::PgPool;

fn credentials(username: &str, password: &str) -> Value {
    json!({ "username": username, "password": password })
}

async fn login(app: &TestApp, username: &str, password: &str) -> (StatusCode, Value) {
    app.post_json("/auth/login", credentials(username, password))
        .await
}

#[sqlx::test(migrations = "./migrations")]
async fn signup_returns_token(pool: PgPool) {
    let app = TestApp::new(pool);

    let (status, body) = app
        .post_json("/auth/signup", credentials("alice", TEST_PASSWORD))
        .await;

    assert_eq!(status, StatusCode::CREATED);
    assert!(!body["token"].as_str().unwrap().is_empty());
}

#[sqlx::test(migrations = "./migrations")]
async fn signup_rejects_bad_username(pool: PgPool) {
    let app = TestApp::new(pool);
    let too_long = "a".repeat(21);

    for username in ["ab", too_long.as_str(), "Hello", "한글이름", "a b"] {
        let (status, body) = app
            .post_json("/auth/signup", credentials(username, TEST_PASSWORD))
            .await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{username}");
        assert_eq!(body["error"]["code"], "validation");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn signup_rejects_short_password(pool: PgPool) {
    let app = TestApp::new(pool);

    for password in ["a".repeat(7), "a".repeat(129)] {
        let (status, _) = app
            .post_json("/auth/signup", credentials("alice", &password))
            .await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn signup_duplicate_is_conflict(pool: PgPool) {
    let app = TestApp::new(pool);
    app.signup("alice").await;

    let (status, body) = app
        .post_json("/auth/signup", credentials("alice", TEST_PASSWORD))
        .await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "conflict");
}

#[sqlx::test(migrations = "./migrations")]
async fn concurrent_signup_one_wins(pool: PgPool) {
    let app = Arc::new(TestApp::new(pool));

    let requests: Vec<_> = (0..8)
        .map(|_| {
            let app = app.clone();
            tokio::spawn(async move {
                app.post_json("/auth/signup", credentials("alice", TEST_PASSWORD))
                    .await
                    .0
            })
        })
        .collect();
    let mut statuses = Vec::new();
    for request in requests {
        statuses.push(request.await.unwrap());
    }

    let created = statuses.iter().filter(|s| **s == StatusCode::CREATED);
    let conflicts = statuses.iter().filter(|s| **s == StatusCode::CONFLICT);
    assert_eq!((created.count(), conflicts.count()), (1, 7), "{statuses:?}");
}

#[sqlx::test(migrations = "./migrations")]
async fn login_ok(pool: PgPool) {
    let app = TestApp::new(pool);
    app.signup("alice").await;

    let (status, body) = login(&app, "alice", TEST_PASSWORD).await;

    assert_eq!(status, StatusCode::OK);
    let (status, me) = app.get_as(body["token"].as_str().unwrap(), "/me").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["username"], "alice");
}

#[sqlx::test(migrations = "./migrations")]
async fn login_wrong_password_and_unknown_user_look_same(pool: PgPool) {
    let app = TestApp::new(pool);
    app.signup("alice").await;

    let wrong_password = login(&app, "alice", "wrong-password").await;
    let unknown_user = login(&app, "nobody", "wrong-password").await;

    assert_eq!(wrong_password.0, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong_password, unknown_user);
}

#[sqlx::test(migrations = "./migrations")]
async fn login_locks_after_five_failures(pool: PgPool) {
    let app = TestApp::new(pool);
    app.signup("alice").await;
    for _ in 0..5 {
        let (status, _) = login(&app, "alice", "wrong-password").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    let (status, body) = login(&app, "alice", TEST_PASSWORD).await;

    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["error"]["code"], "too_many_requests");
}

#[sqlx::test(migrations = "./migrations")]
async fn login_success_resets_failures(pool: PgPool) {
    let app = TestApp::new(pool);
    app.signup("alice").await;
    for _ in 0..4 {
        login(&app, "alice", "wrong-password").await;
    }
    assert_eq!(login(&app, "alice", TEST_PASSWORD).await.0, StatusCode::OK);

    for _ in 0..4 {
        let (status, _) = login(&app, "alice", "wrong-password").await;

        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn tampered_and_expired_token_is_401(pool: PgPool) {
    let app = TestApp::new(pool);
    let token = app.signup("alice").await;
    let (_, me) = app.get_as(&token, "/me").await;

    // 'A' and 'Q' differ in the bits base64 keeps, so the signature really changes.
    let last = if token.ends_with('A') { 'Q' } else { 'A' };
    let tampered = format!("{}{last}", &token[..token.len() - 1]);
    let an_hour_ago = chrono::Utc::now().timestamp() - 3600;
    let expired = Jwt::new(TEST_SECRET).issue_with_exp(me["id"].as_i64().unwrap(), 0, an_hour_ago);

    for bad in [tampered, expired] {
        let (status, body) = app.get_as(&bad, "/me").await;

        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["code"], "unauthorized");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn password_hash_is_argon2id(pool: PgPool) {
    let app = TestApp::new(pool);
    app.signup("alice").await;

    let hash: String = sqlx::query_scalar("SELECT password_hash FROM users")
        .fetch_one(&app.pool)
        .await
        .unwrap();

    assert!(hash.starts_with("$argon2id$"), "{hash}");
}

#[sqlx::test(migrations = "./migrations")]
async fn malformed_body_is_400(pool: PgPool) {
    let app = TestApp::new(pool);

    for body in ["not json", "{}"] {
        let request = Request::post("/auth/signup")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap();
        let (status, json) = app.send(request).await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(json["error"]["code"], "bad_request");
    }
}
