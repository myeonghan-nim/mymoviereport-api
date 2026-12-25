mod common;

use std::collections::BTreeSet;

use axum::http::{Method, StatusCode};
use common::TestApp;
use mymoviereport_api::openapi;
use serde_json::Value;
use sqlx::PgPool;

/// The route table of docs/design.md section 6.
const ROUTES: [(&str, &str); 20] = [
    ("post", "/auth/signup"),
    ("post", "/auth/login"),
    ("get", "/me"),
    ("put", "/me/password"),
    ("delete", "/me"),
    ("get", "/me/posts"),
    ("get", "/me/recommendations"),
    ("get", "/me/genre-stats"),
    ("get", "/genres"),
    ("get", "/movies"),
    ("get", "/movies/hot"),
    ("get", "/movies/{id}"),
    ("get", "/movies/{id}/posts"),
    ("get", "/posts"),
    ("post", "/posts"),
    ("get", "/posts/{id}"),
    ("put", "/posts/{id}"),
    ("delete", "/posts/{id}"),
    ("get", "/users/ranks"),
    ("get", "/health"),
];

fn document() -> Value {
    serde_json::to_value(openapi::document()).unwrap()
}

fn operations(document: &Value) -> Vec<(String, String, &Value)> {
    let mut operations = Vec::new();
    for (path, methods) in document["paths"].as_object().unwrap() {
        for (method, operation) in methods.as_object().unwrap() {
            operations.push((method.clone(), path.clone(), operation));
        }
    }
    operations
}

#[test]
fn document_lists_every_route() {
    let document = document();
    let operations = operations(&document);

    let documented: BTreeSet<_> = operations
        .iter()
        .map(|(method, path, _)| (method.as_str(), path.as_str()))
        .collect();
    assert_eq!(documented, BTreeSet::from(ROUTES));

    let ids: BTreeSet<_> = operations
        .iter()
        .map(|(_, _, operation)| operation["operationId"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), ROUTES.len(), "operationId must be unique");
}

/// Without a token or a body every real route answers 200, 400 or 401; only a path or
/// method the router does not know gives 404 or 405.
#[sqlx::test(migrations = "./migrations")]
async fn every_documented_route_is_served(pool: PgPool) {
    let app = TestApp::seeded(pool).await;
    let token = app.signup("alice").await;
    let post = app.create_post(&token, 1, 8, true).await;

    for (method, path) in ROUTES {
        let path = match path {
            "/posts/{id}" => format!("/posts/{}", post["id"]),
            path => path.replace("{id}", "1"),
        };
        let method = Method::from_bytes(method.to_uppercase().as_bytes()).unwrap();
        let (status, _) = app.request(method.clone(), &path, None, None).await;

        let served = [
            StatusCode::OK,
            StatusCode::BAD_REQUEST,
            StatusCode::UNAUTHORIZED,
        ];
        assert!(served.contains(&status), "{method} {path} gave {status}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn document_and_docs_page_are_served(pool: PgPool) {
    let app = TestApp::new(pool);

    let (status, served) = app.get("/openapi.json").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(served, document());

    let docs = app.get_text("/docs").await;
    assert_eq!(docs.0, StatusCode::OK);
    assert!(docs.1.contains("<html"), "the docs page is HTML");
}

#[test]
fn committed_file_is_fresh() {
    let committed = std::fs::read_to_string("openapi.json").unwrap();

    assert_eq!(
        committed,
        openapi::pretty_json(),
        "run `cargo run -- openapi` and commit the result"
    );
}

#[test]
fn response_schemas_have_no_password() {
    let document = document();
    let schemas = document["components"]["schemas"].as_object().unwrap();
    assert!(schemas.contains_key("Credentials"));
    assert!(schemas.contains_key("ChangePasswordRequest"));

    for (name, schema) in schemas {
        if name == "Credentials" || name == "ChangePasswordRequest" {
            continue;
        }
        assert!(
            !schema.to_string().to_lowercase().contains("password"),
            "{name} mentions a password"
        );
    }
}

#[test]
fn every_schema_reference_resolves() {
    let document = document();
    let schemas = document["components"]["schemas"].as_object().unwrap();
    let text = document.to_string();

    for reference in text.split("#/components/schemas/").skip(1) {
        let name = reference.split('"').next().unwrap();
        assert!(
            schemas.contains_key(name),
            "{name} is referenced but not defined"
        );
    }
}
