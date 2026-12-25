# mymoviereport-api

Rust API for mymoviereport. This file is self-contained: it does not depend on rules outside this repository.

## Where things are

| What | Where |
| --- | --- |
| Design (shared with `mymoviereport-web`) | `docs/design.md` |
| Implementation plan | `docs/plans/` |
| Schema | `migrations/` |
| Movie data | `seed/movies.json` |

Read `docs/design.md` before changing behavior. The design is the authority; the plan argues from it.

## Checks

A change is done only when all of these pass.

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo sqlx prepare --check -- --all-targets
cargo test
```

Tests need PostgreSQL: `docker compose up -d db` and a `.env` copied from `.env.example`.

## Rules

- Write the failing test first, watch it fail, then implement.
- Do not write library calls from memory. Read the installed version's docs on docs.rs first.
- SQL goes through the compile-time checked `sqlx::query!` family. After changing a query run `cargo sqlx prepare -- --all-targets` and commit `.sqlx/`.
- After changing a route or a request or response type run `cargo run -- openapi` and commit `openapi.json`; the web repository builds its types from it.
- Configuration comes only from environment variables. No secret value enters the repository.
- Every route defines its own response type. Never serialize a `users` row.
- Error bodies are `{ "error": { "code", "message" } }` with a Korean `message`.
- Comment only what the code cannot show: a reason, an invariant, a risk.
- Do not look at or copy code or assets from the original front-end repository.

## Working agreement

- Replies and documents are in Korean. Code, identifiers and commit messages are in English.
- Commit messages: one line `<type>: <message>` plus the `Co-Authored-By` trailer. One commit carries one meaning. Show the commit groups as a table before committing.
- Commit directly to `main`. Local commits need no further approval; pushing does.
