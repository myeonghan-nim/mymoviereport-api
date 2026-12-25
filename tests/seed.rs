use mymoviereport_api::seed;
use sqlx::PgPool;

const GENRES: i64 = 18;
const PEOPLE: i64 = 737;
const MOVIES: i64 = 177;

async fn count(pool: &PgPool, table: &str) -> i64 {
    // Every caller passes a literal, so nothing untrusted reaches the SQL text.
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrations = "./migrations")]
async fn seed_loads_all_rows(pool: PgPool) {
    let report = seed::run(&pool).await.unwrap();

    assert_eq!(report.genres as i64, GENRES);
    assert_eq!(report.people as i64, PEOPLE);
    assert_eq!(report.movies as i64, MOVIES);
    assert_eq!(count(&pool, "genres").await, GENRES);
    assert_eq!(count(&pool, "people").await, PEOPLE);
    assert_eq!(count(&pool, "movies").await, MOVIES);
    assert_eq!(count(&pool, "movie_credits").await, 822);
}

#[sqlx::test(migrations = "./migrations")]
async fn seed_is_idempotent(pool: PgPool) {
    seed::run(&pool).await.unwrap();
    seed::run(&pool).await.unwrap();

    assert_eq!(count(&pool, "genres").await, GENRES);
    assert_eq!(count(&pool, "people").await, PEOPLE);
    assert_eq!(count(&pool, "movies").await, MOVIES);
    assert_eq!(count(&pool, "movie_credits").await, 822);
}

#[sqlx::test(migrations = "./migrations")]
async fn sentinel_release_date_becomes_null(pool: PgPool) {
    seed::run(&pool).await.unwrap();

    assert_eq!(count(&pool, "movies WHERE release_date IS NULL").await, 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn every_movie_has_posters(pool: PgPool) {
    seed::run(&pool).await.unwrap();

    let missing = count(
        &pool,
        "movies WHERE poster_url = '' OR poster_thumb_url = ''",
    )
    .await;

    assert_eq!(missing, 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn people_names_have_no_markup(pool: PgPool) {
    seed::run(&pool).await.unwrap();

    assert_eq!(count(&pool, "people WHERE name LIKE '%<%'").await, 0);
}

/// Movies are upserted in place; replacing them would cascade and delete every post.
#[sqlx::test(migrations = "./migrations")]
async fn reseeding_keeps_posts(pool: PgPool) {
    seed::run(&pool).await.unwrap();
    sqlx::query("INSERT INTO users (username, password_hash) VALUES ('alice', 'x')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO posts (user_id, movie_id, title, content, score, published)
         SELECT id, 1, 't', 'c', 5, true FROM users",
    )
    .execute(&pool)
    .await
    .unwrap();

    seed::run(&pool).await.unwrap();

    assert_eq!(count(&pool, "posts").await, 1);
}
