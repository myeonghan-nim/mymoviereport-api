use std::sync::LazyLock;

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};

use tokio::sync::Semaphore;

use crate::error::AppError;

/// How many hashes may run at once. Each takes about 19 MiB, and both routes that hash
/// are open to anyone, so without a cap a burst of requests could use up the memory.
static LIMIT: LazyLock<Semaphore> = LazyLock::new(|| {
    Semaphore::new(std::thread::available_parallelism().map_or(4, |cores| cores.get()))
});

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
    let _slot = LIMIT
        .acquire()
        .await
        .expect("the semaphore is never closed");
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| AppError::Internal(error.into()))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{LIMIT, hash};

    #[tokio::test]
    async fn hashing_waits_while_every_slot_is_taken() {
        let slots = LIMIT.available_permits() as u32;
        let all = LIMIT.acquire_many(slots).await.unwrap();

        let blocked = tokio::time::timeout(Duration::from_millis(1500), hash("correct-horse"));
        assert!(blocked.await.is_err(), "hashed without a free slot");

        drop(all);
        assert!(
            hash("correct-horse")
                .await
                .unwrap()
                .starts_with("$argon2id$")
        );
    }
}
