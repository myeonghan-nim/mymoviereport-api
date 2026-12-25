use std::collections::HashMap;

use mymoviereport_api::config::Config;

const DATABASE_URL: &str = "postgres://user:pass@localhost/db";

fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    move |key| map.get(key).cloned()
}

#[test]
fn missing_jwt_secret_is_error() {
    let result = Config::from_vars(lookup(&[("DATABASE_URL", DATABASE_URL)]));

    assert!(result.is_err());
}

#[test]
fn short_jwt_secret_is_error() {
    let secret = "a".repeat(31);

    let result = Config::from_vars(lookup(&[
        ("DATABASE_URL", DATABASE_URL),
        ("JWT_SECRET", &secret),
    ]));

    assert!(result.is_err());
}

#[test]
fn valid_vars_parse() {
    let secret = "a".repeat(32);

    let config = Config::from_vars(lookup(&[
        ("DATABASE_URL", DATABASE_URL),
        ("JWT_SECRET", &secret),
    ]))
    .unwrap();

    assert_eq!(config.database_url, DATABASE_URL);
    assert_eq!(config.jwt_secret, secret);
    assert_eq!(config.bind_addr.to_string(), "0.0.0.0:8080");
}
