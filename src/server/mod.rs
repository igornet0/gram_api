//! Local HTTP API + minimal embedded Web UI for `gram start ui`.

mod bots_api;

#[cfg(feature = "accounts")]
mod accounts_api;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::State;
use axum::response::{Html, IntoResponse, Json, Response};
use axum::routing::get;
use axum::Router;
use serde_json::json;
use tower_http::cors::{Any, CorsLayer};

use crate::control::{BotService, ControlError, GramConfig, GramPaths};

#[cfg(feature = "accounts")]
use crate::control::AccountService;

pub struct AppState {
    pub paths: GramPaths,
    pub config: GramConfig,
    pub bots: BotService,
    #[cfg(feature = "accounts")]
    pub accounts: AccountService,
}

pub async fn serve(state: Arc<AppState>, host: &str, port: u16) -> Result<(), ControlError> {
    let app = router(state);
    let addr: SocketAddr = format!("{host}:{port}")
        .parse()
        .map_err(|e| ControlError::Invalid(format!("invalid bind address: {e}")))?;
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| ControlError::Io(e.to_string()))?;
    axum::serve(listener, app)
        .await
        .map_err(|e| ControlError::Io(e.to_string()))?;
    Ok(())
}

pub fn router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let api = Router::new()
        .route("/api/status", get(api_status))
        .merge(bots_api::router());

    #[cfg(feature = "accounts")]
    let api = api.merge(accounts_api::router());

    Router::new()
        .route("/", get(ui_index))
        .merge(api)
        .layer(cors)
        .with_state(state)
}

pub(crate) fn err_json(err: ControlError) -> Response {
    let status = match &err {
        ControlError::NotFound(_) => axum::http::StatusCode::NOT_FOUND,
        ControlError::Auth(_) => axum::http::StatusCode::UNAUTHORIZED,
        ControlError::Invalid(_) | ControlError::Config(_) => axum::http::StatusCode::BAD_REQUEST,
        _ => axum::http::StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(json!({ "error": err.to_string() }))).into_response()
}

/// Local + LAN URLs for an account session page.
pub(crate) fn session_urls(bind_host: &str, port: u16, path: &str) -> serde_json::Value {
    let local = format!("http://127.0.0.1:{port}{path}");
    let lan_ip = guess_lan_ip();
    let lan = lan_ip
        .as_ref()
        .map(|ip| format!("http://{ip}:{port}{path}"));
    json!({
        "local": local,
        "lan": lan,
        "bind_host": bind_host,
        "lan_reachable": bind_host == "0.0.0.0" || bind_host == "::",
    })
}

fn guess_lan_ip() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    if ip.is_loopback() {
        return None;
    }
    Some(ip.to_string())
}

async fn ui_index() -> Html<&'static str> {
    Html(include_str!("ui.html"))
}

async fn api_status(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let bots = state.bots.list().unwrap_or_default();
    let running = bots.iter().filter(|b| b.desired_running).count();
    #[cfg(feature = "accounts")]
    let accounts = state.accounts.list().unwrap_or_default();
    #[cfg(not(feature = "accounts"))]
    let accounts: Vec<()> = vec![];

    Json(json!({
        "gram": env!("CARGO_PKG_VERSION"),
        "features": {
            "accounts": cfg!(feature = "accounts"),
            "cli": true,
        },
        "bots": { "total": bots.len(), "running": running, "stopped": bots.len() - running },
        "accounts": { "total": accounts.len() },
        "ui": { "host": state.config.ui.host, "port": state.config.ui.port },
        "data_dir": state.paths.root().display().to_string(),
    }))
}
