use chrono::{Duration, Utc};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};

const LIFETIME_DAYS: i64 = 7;

#[derive(Serialize, Deserialize)]
struct Claims {
    sub: String,
    exp: i64,
    // Tokens issued before this claim existed count as the first version.
    #[serde(default)]
    ver: i32,
}

#[derive(Clone)]
pub struct Jwt {
    encoding: EncodingKey,
    decoding: DecodingKey,
}

impl Jwt {
    /// Panics on an empty secret; `Config` only accepts 32 bytes or more.
    pub fn new(secret: &str) -> Self {
        Self {
            encoding: EncodingKey::from_secret(secret.as_bytes()).expect("non-empty secret"),
            decoding: DecodingKey::from_secret(secret.as_bytes()).expect("non-empty secret"),
        }
    }

    /// `version` is the user's `token_version` at this moment.
    pub fn issue(&self, user_id: i64, version: i32) -> String {
        let exp = Utc::now() + Duration::days(LIFETIME_DAYS);
        self.issue_with_exp(user_id, version, exp.timestamp())
    }

    /// Public so that tests can make an already expired token.
    pub fn issue_with_exp(&self, user_id: i64, version: i32, exp: i64) -> String {
        let claims = Claims {
            sub: user_id.to_string(),
            exp,
            ver: version,
        };
        encode(&Header::default(), &claims, &self.encoding).expect("HS256 with an HMAC key")
    }

    /// The user id and token version, or `None` when the signature is wrong or the token has expired.
    pub fn verify(&self, token: &str) -> Option<(i64, i32)> {
        let claims = decode::<Claims>(token, &self.decoding, &Validation::default())
            .ok()?
            .claims;
        Some((claims.sub.parse().ok()?, claims.ver))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_expires_seven_days_after_issue() {
        let jwt = Jwt::new("a-secret-of-at-least-32-bytes-long!!");
        let before = Utc::now().timestamp();

        let token = jwt.issue(1, 0);

        let claims = decode::<Claims>(&token, &jwt.decoding, &Validation::default())
            .unwrap()
            .claims;
        let week = 7 * 24 * 60 * 60;
        assert!((week..=week + 5).contains(&(claims.exp - before)));
    }
}
