use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::error::AppError;

const MAX_ATTEMPTS: usize = 5;
const WINDOW: Duration = Duration::from_secs(15 * 60);

/// Counts attempts per username in memory.
///
/// shortcut: the counts live in this process, so they reset on restart and are not
/// shared between servers; move them to the database or Redis before running more than one.
#[derive(Default)]
pub struct LoginLimiter {
    attempts: Mutex<HashMap<String, Vec<Instant>>>,
}

impl LoginLimiter {
    /// Counts this attempt, or refuses it when the username already used up the window.
    /// Counting here and not after the password check keeps parallel guesses within the limit.
    pub fn check(&self, username: &str) -> Result<(), AppError> {
        self.check_at(username, Instant::now())
    }

    fn check_at(&self, username: &str, now: Instant) -> Result<(), AppError> {
        let mut attempts = self.attempts.lock().expect("limiter lock");
        // Dropping stale entries on every call is what keeps the map from growing forever.
        attempts.retain(|_, times| {
            times.retain(|time| now.duration_since(*time) < WINDOW);
            !times.is_empty()
        });
        let times = attempts.entry(username.to_string()).or_default();
        if times.len() >= MAX_ATTEMPTS {
            return Err(AppError::TooManyRequests);
        }
        times.push(now);
        Ok(())
    }

    pub fn reset(&self, username: &str) {
        self.attempts.lock().expect("limiter lock").remove(username);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attempts_stop_counting_after_fifteen_minutes() {
        let limiter = LoginLimiter::default();
        let start = Instant::now();
        for _ in 0..5 {
            assert!(limiter.check_at("alice", start).is_ok());
        }
        let last_second = start + Duration::from_secs(15 * 60 - 1);

        assert!(limiter.check_at("alice", last_second).is_err());
        assert!(
            limiter
                .check_at("alice", start + Duration::from_secs(15 * 60))
                .is_ok()
        );
    }
}
