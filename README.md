# mymoviereport-api

영화를 찾아보고 감상 포스트를 남기는 서비스 mymoviereport의 API 서버입니다.
2019년에 Django로 만든 팀 프로젝트의 백엔드를 Rust로 다시 썼습니다.
화면은 [mymoviereport-web](https://github.com/myeonghan-nim/mymoviereport-web) 레포에서 Next.js로 따로 만들었습니다.

| 자리 | 선택 |
| --- | --- |
| 언어 | Rust 1.101 |
| 웹 프레임워크 | axum 0.8, tokio |
| 데이터베이스 | PostgreSQL 19, sqlx 0.9 |
| 인증 | argon2id 비밀번호 해시, JWT 접근 토큰 |
| API 문서 | utoipa로 만든 OpenAPI 3.1 문서와 Scalar 화면 |

SQL은 모두 sqlx의 `query!` 매크로로 써서 컴파일할 때 실제 스키마와 맞는지 검사합니다.
응답 타입은 경로마다 따로 정의했고 어떤 응답에도 비밀번호 해시가 실리지 않는지 테스트로 확인합니다.

## 실행

Docker만 있으면 됩니다.

```sh
docker compose up -d --build
docker compose run --rm api seed
```

첫 명령이 PostgreSQL과 API를 띄우고 둘째 명령이 영화 177편을 넣습니다.
`seed`는 여러 번 실행해도 결과가 같습니다.

| 주소 | 내용 |
| --- | --- |
| http://localhost:8080/docs | API 문서 화면. 화면 스크립트를 CDN에서 받으므로 인터넷이 필요합니다. |
| http://localhost:8080/openapi.json | OpenAPI 문서. 같은 내용이 레포의 `openapi.json`에 커밋되어 있습니다. |
| http://localhost:8080/movies | 영화 목록 |

![API 문서 화면](docs/screenshots/api-docs.jpg)

화면까지 한 번에 띄우려면 mymoviereport-web 레포의 Compose를 씁니다.
그쪽은 이 레포의 CI가 올린 컨테이너 이미지를 받아 씁니다.

`compose.yaml`에 적힌 DB 비밀번호와 `JWT_SECRET`은 로컬에서만 쓰는 예시 값입니다.
다른 사람이 접근할 수 있는 곳에 띄울 때는 환경 변수 `POSTGRES_PASSWORD`와 `JWT_SECRET`을 반드시 바꿔야 합니다.

### 환경 변수

| 이름 | 필수 | 내용 |
| --- | --- | --- |
| `DATABASE_URL` | 예 | PostgreSQL 주소 |
| `JWT_SECRET` | 예 | 토큰 서명 키. 32바이트보다 짧으면 서버가 뜨지 않습니다. |
| `BIND_ADDR` | 아니요 | 기본값 `0.0.0.0:8080` |

### 명령

| 명령 | 하는 일 |
| --- | --- |
| `serve` | 마이그레이션을 적용하고 API 서버를 띄웁니다. |
| `seed` | `seed/movies.json`의 영화, 장르, 사람을 DB에 넣습니다. |
| `openapi` | OpenAPI 문서를 `openapi.json`으로 씁니다. |

## 경로

| 메서드와 경로 | 권한 | 내용 |
| --- | --- | --- |
| POST `/auth/signup`, POST `/auth/login` | 누구나 | 토큰 발급 |
| GET `/me`, PUT `/me/password`, DELETE `/me` | 로그인 | 내 정보, 비밀번호 변경, 탈퇴 |
| GET `/me/posts` | 로그인 | 내 포스트. 비공개 포함 |
| GET `/me/recommendations`, GET `/me/genre-stats` | 로그인 | 추천 영화 최대 12편, 내 포스트의 장르별 건수 |
| GET `/genres`, GET `/movies`, GET `/movies/{id}` | 누구나 | 장르, 영화 목록(검색·장르·평점 범위·정렬), 상세 |
| GET `/movies/hot` | 누구나 | 최근 7일 동안 공개 포스트가 많은 12편 |
| GET `/posts` | 누구나 | 공개 포스트 최신순 |
| GET `/movies/{id}/posts`, GET `/posts/{id}` | 누구나 | 공개 포스트. 로그인하면 내 비공개 포스트도 보입니다. |
| POST `/posts`, PUT `/posts/{id}`, DELETE `/posts/{id}` | 로그인 | 작성, 내 포스트 수정과 삭제 |
| GET `/users/ranks` | 누구나 | 공개 포스트 수 상위 10명 |
| GET `/health` | 누구나 | 상태 확인 |

오류는 모두 `{ "error": { "code": "...", "message": "..." } }` 모양입니다.
요청과 응답의 자세한 모양은 `/docs`에 있습니다.

## 개발

```sh
docker compose up -d db
cp .env.example .env
cargo install sqlx-cli --version 0.9.1 --no-default-features --features rustls,postgres
cargo sqlx migrate run
cargo test
```

서버는 `.env`를 읽지 않고 환경 변수만 봅니다.
Docker 없이 띄우려면 `.env`의 값을 셸에 올린 뒤 실행합니다.

```sh
set -a && . ./.env && set +a
cargo run -- serve
```

변경은 아래 넷이 모두 통과해야 끝납니다.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo sqlx prepare --check -- --all-targets
cargo test
```

쿼리를 고쳤으면 `cargo sqlx prepare -- --all-targets`로 `.sqlx/`를 다시 만들어 함께 커밋합니다.
경로나 응답 타입을 고쳤으면 `cargo run -- openapi`로 `openapi.json`을 다시 만듭니다.
둘 다 빠뜨리면 CI가 실패합니다.

## 코드 읽는 순서

Rust가 처음이라면 이 순서로 읽으면 앞 파일에서 본 것이 뒤 파일에서 다시 쓰입니다.

| 순서 | 파일 | 여기서 볼 것 |
| --- | --- | --- |
| 1 | `src/main.rs` | `enum`으로 하위 명령을 받는 clap derive, `#[tokio::main]`, `anyhow::Result`와 `?` |
| 2 | `src/lib.rs` | `Router`를 조립해 돌려주는 `app()`. 실행 파일과 라이브러리를 나눠서 테스트가 서버를 띄우지 않고 이 함수를 부릅니다. |
| 3 | `src/error.rs` | 오류를 `enum` 하나로 모으고 `IntoResponse`를 구현해 응답으로 바꾸는 법. `From<sqlx::Error>` 덕분에 핸들러에서 `?`만 쓰면 됩니다. |
| 4 | `src/extract.rs` | 제네릭과 `where` 절로 axum의 추출기를 감싸는 트레이트 구현 |
| 5 | `src/auth/` | `password.rs`의 `spawn_blocking`, `extract.rs`의 `FromRequestParts`(핸들러 인자에 `AuthUser`를 적으면 로그인이 필수가 됩니다), `limiter.rs`의 `Mutex<HashMap>`과 `Arc` 공유 |
| 6 | `src/movies.rs` | 컴파일할 때 검사되는 `sqlx::query!`, NULL을 `Option`으로 받는 법, serde derive |
| 7 | `src/posts.rs` | 트랜잭션, `enum`과 `match`로 나타낸 조회 범위, `From` 변환, 파일 끝의 단위 테스트 |
| 8 | `src/me.rs`, `src/users.rs` | 집계 SQL과, 경로마다 따로 둔 응답 타입 |
| 9 | `src/openapi.rs` | derive 매크로로 문서를 모으는 법 |
| 10 | `tests/` | 테스트마다 빈 DB를 새로 만들어 주는 `#[sqlx::test]`, `tower`의 `oneshot`으로 `Router`를 직접 부르는 통합 테스트 |

## 알아 둘 점

- 로그인은 한 아이디에 15분 동안 5번까지 시도할 수 있고 성공하면 횟수가 지워집니다. 시도를 비밀번호 확인 전에 세므로 같은 아이디로 동시에 여러 번 로그인하면 맞는 비밀번호여도 일부가 429를 받습니다.
- 이 횟수는 서버 메모리에 셉니다. 서버를 여러 대 띄우면 맞지 않습니다.
- 토큰은 유효 기간 7일의 접근 토큰 하나뿐입니다. 비밀번호를 바꾸면 그 전에 받은 토큰은 모두 쓸 수 없게 되고 응답으로 새 토큰을 받습니다.
- 영화 데이터를 새로 받아 오는 기능은 없습니다.

## 영화 데이터

`seed/movies.json`에는 영화 177편, 장르 18개, 감독과 배우 737명이 들어 있습니다.
2019년에 원본 프로젝트의 수집 코드로 영화진흥위원회와 네이버에서 받은 결과를 `scripts/convert_fixture.py`로 옮긴 것입니다.
평점과 줄거리는 그때의 값입니다.

포스터는 파일을 싣지 않고 네이버 이미지 서버의 주소만 가리킵니다.
이 주소는 언제든 끊길 수 있습니다.

## 원본 프로젝트

- https://github.com/MYMOVIEREPORT/mymoviereport-backend
- https://github.com/MYMOVIEREPORT/mymoviereport-frontend

## 라이선스

`seed/movies.json`에 든 줄거리, 평점, 포스터 주소는 위에 적은 출처의 것이고 [LICENSE](LICENSE)의 대상이 아닙니다.
