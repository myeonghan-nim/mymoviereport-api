use anyhow::Context;
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use mymoviereport_api::app;
use mymoviereport_api::config::Config;
use mymoviereport_api::state::AppState;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tokio::signal::unix::{SignalKind, signal};

#[derive(Parser)]
#[command(about = "mymoviereport API 서버")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// API 서버를 실행합니다
    Serve,
    /// 영화 데이터를 DB에 넣습니다. 여러 번 실행해도 결과가 같습니다
    Seed,
    /// API 문서(OpenAPI)를 파일로 씁니다
    Openapi {
        #[arg(long, default_value = "openapi.json")]
        out: PathBuf,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
    let cli = Cli::parse();

    match cli.command {
        Command::Serve => serve().await,
        Command::Seed => seed().await,
        Command::Openapi { out } => std::fs::write(&out, mymoviereport_api::openapi::pretty_json())
            .with_context(|| format!("{}에 쓸 수 없습니다", out.display())),
    }
}

async fn serve() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    let pool = connect(&config.database_url).await?;
    let listener = tokio::net::TcpListener::bind(config.bind_addr)
        .await
        .with_context(|| format!("{}에서 대기할 수 없습니다", config.bind_addr))?;
    tracing::info!(addr = %config.bind_addr, "listening");

    let state = AppState::new(pool, &config.jwt_secret);
    axum::serve(listener, app(state))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn seed() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    let pool = connect(&config.database_url).await?;
    let report = mymoviereport_api::seed::run(&pool)
        .await
        .map_err(|error| anyhow::anyhow!("시드를 넣을 수 없습니다: {error:?}"))?;
    println!(
        "장르 {}개, 사람 {}명, 영화 {}편을 넣었습니다",
        report.genres, report.people, report.movies
    );
    Ok(())
}

async fn connect(database_url: &str) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(database_url)
        .await
        .context("DB에 연결할 수 없습니다")?;
    sqlx::migrate!()
        .run(&pool)
        .await
        .context("마이그레이션을 적용할 수 없습니다")?;
    Ok(pool)
}

/// Ctrl+C sends SIGINT and `docker stop` sends SIGTERM; both should let in-flight requests finish.
async fn shutdown_signal() {
    let mut terminate = match signal(SignalKind::terminate()) {
        Ok(terminate) => terminate,
        Err(error) => {
            tracing::warn!(%error, "failed to listen for SIGTERM");
            return std::future::pending().await;
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}
