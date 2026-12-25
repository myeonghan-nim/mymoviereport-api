use sqlx::PgPool;

use crate::auth::token::Jwt;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub jwt: Jwt,
}

impl AppState {
    pub fn new(pool: PgPool, jwt_secret: &str) -> Self {
        Self {
            pool,
            jwt: Jwt::new(jwt_secret),
        }
    }
}
