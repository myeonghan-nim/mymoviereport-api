pub mod extract;
pub mod limiter;
pub mod password;
pub mod token;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::{AppError, ErrorResponse};
use crate::extract::AppJson;
use crate::state::AppState;

#[derive(Deserialize, ToSchema)]
pub struct Credentials {
    /// 영문 소문자, 숫자, 밑줄로 3자에서 20자
    username: String,
    /// 8자에서 128자
    password: String,
}

#[derive(Serialize, ToSchema)]
pub struct TokenResponse {
    /// 7일 동안 유효한 접근 토큰. `Authorization: Bearer <token>`으로 보냅니다.
    pub(crate) token: String,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/auth/signup", post(signup))
        .route("/auth/login", post(login))
}

fn is_valid_username(username: &str) -> bool {
    (3..=20).contains(&username.len())
        && username
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

pub(crate) fn validate_password(password: &str) -> Result<(), AppError> {
    if (8..=128).contains(&password.chars().count()) {
        Ok(())
    } else {
        Err(AppError::Validation(
            "비밀번호는 8자에서 128자까지입니다".to_string(),
        ))
    }
}

/// 가입하고 토큰을 받습니다
#[utoipa::path(
    post, path = "/auth/signup", tag = "auth", request_body = Credentials,
    responses(
        (status = 201, description = "가입됨", body = TokenResponse),
        (status = 400, description = "본문이 JSON이 아니거나 형식이 틀림", body = ErrorResponse),
        (status = 409, description = "이미 있는 아이디", body = ErrorResponse),
        (status = 422, description = "입력 검증 실패", body = ErrorResponse),
    )
)]
async fn signup(
    State(state): State<AppState>,
    AppJson(body): AppJson<Credentials>,
) -> Result<(StatusCode, Json<TokenResponse>), AppError> {
    if !is_valid_username(&body.username) {
        return Err(AppError::Validation(
            "아이디는 영문 소문자, 숫자, 밑줄로 3자에서 20자까지입니다".to_string(),
        ));
    }
    validate_password(&body.password)?;

    let hash = password::hash(&body.password).await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO users (username, password_hash) VALUES ($1, $2) RETURNING id",
        body.username,
        hash
    )
    .fetch_one(&state.pool)
    .await
    .map_err(|error| match error.as_database_error() {
        // Two signups can pass any earlier check at once; only the unique index decides.
        Some(db) if db.is_unique_violation() => {
            AppError::Conflict("이미 있는 아이디입니다".to_string())
        }
        _ => error.into(),
    })?;

    let token = state.jwt.issue(id, 0);
    Ok((StatusCode::CREATED, Json(TokenResponse { token })))
}

/// 로그인하고 토큰을 받습니다
///
/// 없는 아이디와 틀린 비밀번호는 같은 401로 답합니다.
/// 한 아이디로 15분 안에 5번 틀리면 429입니다.
#[utoipa::path(
    post, path = "/auth/login", tag = "auth", request_body = Credentials,
    responses(
        (status = 200, description = "로그인됨", body = TokenResponse),
        (status = 400, description = "본문이 JSON이 아니거나 형식이 틀림", body = ErrorResponse),
        (status = 401, description = "로그인이 필요함", body = ErrorResponse),
        (status = 429, description = "로그인 시도가 너무 많음", body = ErrorResponse),
    )
)]
async fn login(
    State(state): State<AppState>,
    AppJson(body): AppJson<Credentials>,
) -> Result<Json<TokenResponse>, AppError> {
    // No account can have such a name, and refusing here keeps limiter keys short.
    if !is_valid_username(&body.username) {
        return Err(AppError::Unauthorized);
    }
    state.login_limiter.check(&body.username)?;

    let user = sqlx::query!(
        "SELECT id, password_hash, token_version FROM users WHERE username = $1",
        body.username
    )
    .fetch_optional(&state.pool)
    .await?;
    let (found, hash) = match user {
        Some(user) => (
            Some((user.id, user.token_version)),
            Some(user.password_hash),
        ),
        None => (None, None),
    };
    let (id, version) = match (password::verify(&body.password, hash).await?, found) {
        (true, Some(found)) => found,
        _ => return Err(AppError::Unauthorized),
    };

    state.login_limiter.reset(&body.username);
    let token = state.jwt.issue(id, version);
    Ok(Json(TokenResponse { token }))
}
