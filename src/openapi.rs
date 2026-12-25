use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};

use crate::{auth, me, movies, posts, users};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "mymoviereport API",
        description = "영화를 찾아보고 감상 포스트를 남기는 서비스의 API입니다."
    ),
    paths(
        crate::health,
        auth::signup,
        auth::login,
        me::get_me,
        me::change_password,
        me::delete_me,
        me::list_my_posts,
        me::list_recommendations,
        me::list_genre_stats,
        movies::list_genres,
        movies::list_movies,
        movies::list_hot_movies,
        movies::get_movie,
        posts::list_posts,
        posts::create_post,
        posts::get_post,
        posts::update_post,
        posts::delete_post,
        posts::list_movie_posts,
        users::list_ranks,
    ),
    modifiers(&BearerAuth)
)]
struct ApiDoc;

struct BearerAuth;

impl Modify for BearerAuth {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let scheme = HttpBuilder::new()
            .scheme(HttpAuthScheme::Bearer)
            .bearer_format("JWT")
            .build();
        openapi
            .components
            .get_or_insert_default()
            .add_security_scheme("bearer", SecurityScheme::Http(scheme));
    }
}

pub fn document() -> utoipa::openapi::OpenApi {
    ApiDoc::openapi()
}

/// The text of the committed `openapi.json`, which the web repository builds its types from.
pub fn pretty_json() -> String {
    let mut json = document()
        .to_pretty_json()
        .expect("the document is plain data");
    json.push('\n');
    json
}
