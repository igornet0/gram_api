//! Standalone HTTP control plane for gram_api (UI + OpenAPI sandbox).

mod docs;
mod embedded;
mod expiry;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::routing::get;
use axum::Router;
use clap::Parser;
use gram_api::control::{AccountService, BotService, GramConfig, GramPaths};
use gram_api::server::AppState;
use tower_http::trace::{DefaultMakeSpan, DefaultOnResponse, TraceLayer};
use tracing::{error, info, warn, Level};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(
    name = "gram-http",
    version,
    about = "Standalone HTTP server for gram_api (UI, docs, sandbox)"
)]
struct Args {
    /// Bind address (default: 127.0.0.1)
    #[arg(long, default_value = "127.0.0.1", env = "GRAM_UI_HOST")]
    host: String,

    /// Bind port (default: 8788)
    #[arg(long, default_value_t = 8788, env = "GRAM_UI_PORT")]
    port: u16,

    /// Data directory (default: ~/.gram)
    #[arg(long, env = "GRAM_DATA_DIR")]
    data: Option<PathBuf>,
}

fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(
            "gram_http=info,tower_http=info,tglib=info,tglib_tdlib=info,tglib_client=info",
        )
    });
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .with_level(true)
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .init();
}

#[tokio::main]
async fn main() {
    init_logging();
    if let Err(e) = run().await {
        error!(error = %e, "gram-http failed");
        eprintln!("Error: {e:#}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let args = Args::parse();
    info!(
        version = env!("CARGO_PKG_VERSION"),
        host = %args.host,
        port = args.port,
        "starting gram-http"
    );

    expiry::ensure_not_expired().await?;
    info!(
        build_epoch = embedded::build_epoch(),
        time_live_secs = embedded::time_live_secs(),
        "lifetime check passed"
    );

    let root = GramConfig::resolve_data_dir(args.data.clone());
    let paths = GramPaths::new(root);
    paths.ensure().map_err(|e| anyhow::anyhow!("{e}"))?;
    info!(data_dir = %paths.root().display(), "data directory ready");

    let mut config = GramConfig::load(&paths).map_err(|e| anyhow::anyhow!("{e}"))?;
    config.telegram.api_id = Some(embedded::api_id());
    config.telegram.api_hash = Some(embedded::api_hash());
    config.ui.host = args.host.clone();
    config.ui.port = args.port;
    info!(
        api_id = embedded::api_id(),
        "embedded Telegram credentials applied"
    );

    if config.ui.host == "0.0.0.0" {
        warn!("binding 0.0.0.0 exposes UI on all interfaces");
    }

    let bots =
        BotService::new(paths.clone(), config.clone()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let accounts =
        AccountService::new(paths.clone(), config.clone()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let state = Arc::new(AppState {
        paths,
        config: config.clone(),
        bots,
        accounts,
    });

    let app = gram_api::server::router(state)
        .merge(
            Router::new()
                .route("/openapi.json", get(docs::openapi_json))
                .route("/docs", get(docs::docs_ui))
                .route("/sandbox", get(docs::sandbox)),
        )
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(DefaultMakeSpan::new().level(Level::INFO))
                .on_response(DefaultOnResponse::new().level(Level::INFO)),
        );

    let addr: SocketAddr = format!("{}:{}", config.ui.host, config.ui.port)
        .parse()
        .with_context(|| format!("invalid bind address {}:{}", config.ui.host, config.ui.port))?;

    expiry::spawn_recheck_task();

    let url = format!("http://{}:{}", config.ui.host, config.ui.port);
    info!(%url, "listening");
    println!("Gram HTTP");
    println!("Server:  {url}");
    println!("UI:      {url}/");
    println!("Docs:    {url}/docs");
    println!("Sandbox: {url}/sandbox");
    println!("✓ API started");
    println!("✓ Web UI started");
    println!("Open {url}");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("failed to bind {addr}"))?;
    axum::serve(listener, app)
        .await
        .context("HTTP server error")?;
    Ok(())
}
