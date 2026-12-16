//! OpenAPI document + Swagger UI / sandbox pages.

use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Json;
use tracing::{error, info};

const OPENAPI_YAML: &str = include_str!("../openapi.yaml");
const DOCS_HTML: &str = include_str!("docs.html");

pub async fn openapi_json() -> Response {
    match serde_yaml::from_str::<serde_json::Value>(OPENAPI_YAML) {
        Ok(value) => {
            info!("serving /openapi.json");
            Json(value).into_response()
        }
        Err(e) => {
            error!(error = %e, "invalid embedded OpenAPI document");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("invalid embedded OpenAPI document: {e}"),
            )
                .into_response()
        }
    }
}

pub async fn docs_ui() -> Html<&'static str> {
    info!("serving /docs");
    Html(DOCS_HTML)
}

pub async fn sandbox() -> Redirect {
    info!("redirect /sandbox -> /docs");
    Redirect::temporary("/docs")
}
