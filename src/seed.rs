use chrono::NaiveDate;
use serde::Deserialize;
use sqlx::PgPool;

use crate::error::AppError;

const SEED_JSON: &str = include_str!("../seed/movies.json");

#[derive(Deserialize)]
struct SeedFile {
    genres: Vec<Named>,
    people: Vec<Named>,
    movies: Vec<SeedMovie>,
}

#[derive(Deserialize)]
struct Named {
    id: i64,
    name: String,
}

#[derive(Deserialize)]
struct SeedMovie {
    id: i64,
    title_ko: String,
    title_en: String,
    overview: String,
    score: f64,
    poster_url: String,
    poster_thumb_url: String,
    release_date: Option<NaiveDate>,
    certification: String,
    genre_id: i64,
    directors: Vec<i64>,
    cast: Vec<i64>,
}

#[derive(Debug)]
pub struct SeedReport {
    pub genres: usize,
    pub people: usize,
    pub movies: usize,
}

pub async fn run(pool: &PgPool) -> Result<SeedReport, AppError> {
    let seed: SeedFile =
        serde_json::from_str(SEED_JSON).map_err(|error| AppError::Internal(error.into()))?;
    let mut tx = pool.begin().await?;

    let (ids, names) = columns(&seed.genres);
    sqlx::query!(
        "INSERT INTO genres (id, name) SELECT * FROM UNNEST($1::bigint[], $2::text[])
         ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name",
        &ids,
        &names
    )
    .execute(&mut *tx)
    .await?;

    // Movies are upserted because posts reference them. People are only referenced by
    // credits, and their ids follow name order, so they are replaced wholesale; the
    // delete cascades to movie_credits.
    sqlx::query!("DELETE FROM people").execute(&mut *tx).await?;
    let (ids, names) = columns(&seed.people);
    sqlx::query!(
        "INSERT INTO people (id, name) SELECT * FROM UNNEST($1::bigint[], $2::text[])",
        &ids,
        &names
    )
    .execute(&mut *tx)
    .await?;

    let mut credit_movies = Vec::new();
    let mut credit_people = Vec::new();
    let mut credit_roles = Vec::new();
    for movie in &seed.movies {
        sqlx::query!(
            "INSERT INTO movies (id, title_ko, title_en, overview, score, poster_url,
                                 poster_thumb_url, release_date, certification, genre_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             ON CONFLICT (id) DO UPDATE SET
               title_ko = EXCLUDED.title_ko, title_en = EXCLUDED.title_en,
               overview = EXCLUDED.overview, score = EXCLUDED.score,
               poster_url = EXCLUDED.poster_url, poster_thumb_url = EXCLUDED.poster_thumb_url,
               release_date = EXCLUDED.release_date, certification = EXCLUDED.certification,
               genre_id = EXCLUDED.genre_id",
            movie.id,
            movie.title_ko,
            movie.title_en,
            movie.overview,
            movie.score,
            movie.poster_url,
            movie.poster_thumb_url,
            movie.release_date,
            movie.certification,
            movie.genre_id
        )
        .execute(&mut *tx)
        .await?;

        for (role, people) in [("director", &movie.directors), ("cast", &movie.cast)] {
            for person_id in people {
                credit_movies.push(movie.id);
                credit_people.push(*person_id);
                credit_roles.push(role.to_string());
            }
        }
    }

    sqlx::query!(
        "INSERT INTO movie_credits (movie_id, person_id, role)
         SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::text[])",
        &credit_movies,
        &credit_people,
        &credit_roles
    )
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(SeedReport {
        genres: seed.genres.len(),
        people: seed.people.len(),
        movies: seed.movies.len(),
    })
}

fn columns(rows: &[Named]) -> (Vec<i64>, Vec<String>) {
    rows.iter().map(|row| (row.id, row.name.clone())).unzip()
}
