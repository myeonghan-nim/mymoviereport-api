// Each test binary uses a different subset of these helpers.
#![allow(dead_code)]

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use mymoviereport_api::app;
use mymoviereport_api::state::AppState;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

pub const TEST_SECRET: &str = "test-secret-with-at-least-32-bytes!!";
pub const TEST_PASSWORD: &str = "correct-horse";

/// The seed file, for tests that compare responses with what was loaded.
pub fn seed_json() -> Value {
    serde_json::from_str(include_str!("../../seed/movies.json")).unwrap()
}

/// Percent-encodes a query value; request URIs must be ASCII.
pub fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

pub struct TestApp {
    router: Router,
    pub pool: PgPool,
}

impl TestApp {
    pub fn new(pool: PgPool) -> Self {
        let state = AppState::new(pool.clone(), TEST_SECRET);
        Self {
            router: app(state),
            pool,
        }
    }

    pub async fn seeded(pool: PgPool) -> Self {
        mymoviereport_api::seed::run(&pool).await.unwrap();
        Self::new(pool)
    }

    /// Signs up with `TEST_PASSWORD` and returns the token.
    pub async fn signup(&self, username: &str) -> String {
        let body = serde_json::json!({ "username": username, "password": TEST_PASSWORD });
        let (status, body) = self.post_json("/auth/signup", body).await;
        assert_eq!(status, StatusCode::CREATED, "signup failed: {body}");
        body["token"].as_str().unwrap().to_string()
    }

    /// Posts about `movie_id` with fixed text and returns the created post.
    pub async fn create_post(
        &self,
        token: &str,
        movie_id: i64,
        score: i64,
        published: bool,
    ) -> Value {
        let body = serde_json::json!({
            "movie_id": movie_id, "title": "제목", "content": "본문 #태그",
            "score": score, "published": published,
        });
        let (status, body) = self.post_json_as(token, "/posts", body).await;
        assert_eq!(status, StatusCode::CREATED, "create post failed: {body}");
        body
    }

    pub async fn request(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(path);
        if let Some(token) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let body = match body {
            Some(json) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(json.to_string())
            }
            None => Body::empty(),
        };
        self.send(builder.body(body).unwrap()).await
    }

    /// For the one route that does not answer in JSON.
    pub async fn get_text(&self, path: &str) -> (StatusCode, String) {
        let request = Request::get(path).body(Body::empty()).unwrap();
        let (status, bytes) = self.send_raw(request).await;
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    }

    async fn send_raw(&self, request: Request<Body>) -> (StatusCode, axum::body::Bytes) {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        (
            status,
            response.into_body().collect().await.unwrap().to_bytes(),
        )
    }

    pub async fn send(&self, request: Request<Body>) -> (StatusCode, Value) {
        let (status, bytes) = self.send_raw(request).await;
        let json = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| panic!("non-JSON body: {}", String::from_utf8_lossy(&bytes)))
        };
        (status, json)
    }

    pub async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.request(Method::GET, path, None, None).await
    }

    pub async fn get_as(&self, token: &str, path: &str) -> (StatusCode, Value) {
        self.request(Method::GET, path, Some(token), None).await
    }

    pub async fn post_json(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.request(Method::POST, path, None, Some(body)).await
    }

    pub async fn post_json_as(&self, token: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.request(Method::POST, path, Some(token), Some(body))
            .await
    }

    pub async fn put_json_as(&self, token: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.request(Method::PUT, path, Some(token), Some(body))
            .await
    }

    pub async fn delete_as(&self, token: &str, path: &str) -> (StatusCode, Value) {
        self.request(Method::DELETE, path, Some(token), None).await
    }
}
