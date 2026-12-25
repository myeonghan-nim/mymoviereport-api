use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;

use crate::error::AppError;
use crate::state::AppState;

/// The signed-in user. Rejects with 401 when there is no valid token.
pub struct AuthUser {
    pub id: i64,
    pub username: String,
}

/// For routes that work signed out too. A token that is present but wrong is still 401,
/// so an expired session is noticed and not silently treated as signed out.
pub struct MaybeAuthUser(pub Option<AuthUser>);

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let MaybeAuthUser(user) = MaybeAuthUser::from_request_parts(parts, state).await?;
        user.ok_or(AppError::Unauthorized)
    }
}

impl FromRequestParts<AppState> for MaybeAuthUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let Some(header) = parts.headers.get(AUTHORIZATION) else {
            return Ok(Self(None));
        };
        let token = header
            .to_str()
            .ok()
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(AppError::Unauthorized)?;
        let (id, version) = state.jwt.verify(token).ok_or(AppError::Unauthorized)?;
        // Looked up on every request so that a token stops working at once
        // when its user is deleted or changes the password.
        let user = sqlx::query_as!(
            AuthUser,
            "SELECT id, username FROM users WHERE id = $1 AND token_version = $2",
            id,
            version
        )
        .fetch_optional(&state.pool)
        .await?
        .ok_or(AppError::Unauthorized)?;
        Ok(Self(Some(user)))
    }
}
