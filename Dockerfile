# syntax=docker/dockerfile:1

FROM rust:1-slim-trixie AS build
WORKDIR /app
# rust-toolchain.toml is the one place the compiler version is pinned; this installs it.
COPY rust-toolchain.toml ./
RUN rustup toolchain install
# Queries are checked against the committed .sqlx data, so the build needs no database.
ENV SQLX_OFFLINE=true
COPY Cargo.toml Cargo.lock ./
COPY .sqlx .sqlx
COPY migrations migrations
COPY seed seed
COPY src src
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    cargo build --release --locked \
    && cp target/release/mymoviereport-api /usr/local/bin/mymoviereport-api

FROM debian:trixie-slim
RUN useradd --system --uid 10001 --no-create-home app
COPY --from=build /usr/local/bin/mymoviereport-api /usr/local/bin/mymoviereport-api
USER app
EXPOSE 8080
ENTRYPOINT ["mymoviereport-api"]
CMD ["serve"]
