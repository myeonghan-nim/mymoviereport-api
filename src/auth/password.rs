use std::sync::LazyLock;

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};

use crate::error::AppError;

/// Verified against when the username does not exist, so that an unknown user costs
/// the same time as a wrong password and the response time does not reveal which it was.
static DUMMY_HASH: LazyLock<String> =
    LazyLock::new(|| hash_blocking("dummy-password").expect("argon2 with default params"));

pub async fn hash(plain: &str) -> Result<String, AppError> {
    let plain = plain.to_string();
    blocking(move || hash_blocking(&plain)).await?
}

/// `hash` is `None` when there is no such user; the work is done anyway.
pub async fn verify(plain: &str, hash: Option<String>) -> Result<bool, AppError> {
    let plain = plain.to_string();
    blocking(move || match hash {
        Some(hash) => verify_blocking(&plain, &hash),
        None => {
            verify_blocking(&plain, &DUMMY_HASH);
            false
        }
    })
    .await
}

fn hash_blocking(plain: &str) -> Result<String, AppError> {
    Argon2::default()
        .hash_password(plain.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|error| AppError::Internal(anyhow::anyhow!("argon2: {error}")))
}

fn verify_blocking(plain: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|parsed| {
        Argon2::default()
            .verify_password(plain.as_bytes(), &parsed)
            .is_ok()
    })
}

/// Argon2 takes tens of milliseconds of CPU, which would stall the async workers.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, AppError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| AppError::Internal(error.into()))
}
