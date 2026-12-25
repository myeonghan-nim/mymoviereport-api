use chrono::{Duration, Utc};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};

const LIFETIME_DAYS: i64 = 7;

#[derive(Serialize, Deserialize)]
struct Claims {
    sub: String,
    exp: i64,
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

    pub fn issue(&self, user_id: i64) -> String {
        let exp = Utc::now() + Duration::days(LIFETIME_DAYS);
        self.issue_with_exp(user_id, exp.timestamp())
    }

    /// Public so that tests can make an already expired token.
    pub fn issue_with_exp(&self, user_id: i64, exp: i64) -> String {
        let claims = Claims {
            sub: user_id.to_string(),
            exp,
        };
        encode(&Header::default(), &claims, &self.encoding).expect("HS256 with an HMAC key")
    }

    /// The user id, or `None` when the signature is wrong or the token has expired.
    pub fn verify(&self, token: &str) -> Option<i64> {
        let data = decode::<Claims>(token, &self.decoding, &Validation::default()).ok()?;
        data.claims.sub.parse().ok()
    }
}
