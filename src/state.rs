use std::sync::Arc;

use sqlx::PgPool;

use crate::auth::limiter::LoginLimiter;
use crate::auth::token::Jwt;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub jwt: Jwt,
    pub login_limiter: Arc<LoginLimiter>,
    /// Counted apart from logins, so wrong guesses made with a stolen token cannot lock the owner out.
    pub password_limiter: Arc<LoginLimiter>,
}

impl AppState {
    pub fn new(pool: PgPool, jwt_secret: &str) -> Self {
        Self {
            pool,
            jwt: Jwt::new(jwt_secret),
            login_limiter: Arc::default(),
            password_limiter: Arc::default(),
        }
    }
}
