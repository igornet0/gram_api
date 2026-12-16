//! Bot registry + Bot API operation routes.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Json};
use axum::routing::{delete, get, post};
use axum::Router;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{err_json, AppState};

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/bots", get(api_bots_list).post(api_bots_add))
        .route("/api/bots/:name", delete(api_bots_remove))
        .route("/api/bots/:name/start", post(api_bots_start))
        .route("/api/bots/:name/stop", post(api_bots_stop))
        .route("/api/bots/:name/status", get(api_bots_status))
        .route("/api/bots/:name/call", post(api_bots_call))
        .route("/api/bots/:name/sendMessage", post(api_bots_send_message))
        .route(
            "/api/bots/:name/editMessageText",
            post(api_bots_edit_message_text),
        )
        .route(
            "/api/bots/:name/deleteMessage",
            post(api_bots_delete_message),
        )
        .route(
            "/api/bots/:name/forwardMessage",
            post(api_bots_forward_message),
        )
        .route("/api/bots/:name/copyMessage", post(api_bots_copy_message))
        .route("/api/bots/:name/sendPhoto", post(api_bots_send_photo))
        .route("/api/bots/:name/sendDocument", post(api_bots_send_document))
        .route(
            "/api/bots/:name/sendChatAction",
            post(api_bots_send_chat_action),
        )
        .route("/api/bots/:name/me", get(api_bots_me))
        .route("/api/bots/:name/chat/:chat_id", get(api_bots_get_chat))
        .route(
            "/api/bots/:name/webhook",
            get(api_bots_webhook_info)
                .post(api_bots_set_webhook)
                .delete(api_bots_delete_webhook),
        )
}

async fn api_bots_list(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    match state.bots.list() {
        Ok(list) => Json(json!({ "bots": list })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

#[derive(Deserialize)]
struct AddBotBody {
    name: String,
    token: String,
}

async fn api_bots_add(
    State(state): State<Arc<AppState>>,
    Json(body): Json<AddBotBody>,
) -> impl IntoResponse {
    match state.bots.add(&body.name, &body.token) {
        Ok(rec) => Json(json!({ "bot": rec })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

async fn api_bots_remove(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> impl IntoResponse {
    match state.bots.remove(&name) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

async fn api_bots_start(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> impl IntoResponse {
    match state.bots.start(&name).await {
        Ok(s) => Json(json!({ "status": s })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

async fn api_bots_stop(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> impl IntoResponse {
    match state.bots.stop(&name).await {
        Ok(s) => Json(json!({ "status": s })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

async fn api_bots_status(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> impl IntoResponse {
    match state.bots.status(&name).await {
        Ok(s) => Json(json!({ "status": s })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

#[derive(Deserialize)]
struct BotCallBody {
    method: String,
    #[serde(default)]
    params: Value,
}

async fn api_bots_call(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Json(body): Json<BotCallBody>,
) -> impl IntoResponse {
    match state.bots.call(&name, &body.method, body.params).await {
        Ok(result) => Json(json!({ "result": result })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

async fn api_bots_send_message(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Json(params): Json<Value>,
) -> impl IntoResponse {
    match state.bots.send_message(&name, params).await {
        Ok(result) => Json(json!({ "result": result })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

async fn api_bots_edit_message_text(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Json(params): Json<Value>,
) -> impl IntoResponse {
    match state.bots.edit_message_text(&name, params).await {
        Ok(result) => Json(json!({ "result": result })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

#[derive(Deserialize)]
struct DeleteMessageBody {
    chat_id: Value,
    message_id: i64,
}

async fn api_bots_delete_message(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Json(body): Json<DeleteMessageBody>,
) -> impl IntoResponse {
    match state
        .bots
        .delete_message(&name, body.chat_id, body.message_id)
        .await
    {
        Ok(ok) => Json(json!({ "ok": ok })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

#[derive(Deserialize)]
struct ForwardCopyBody {
    chat_id: Value,
    from_chat_id: Value,
    message_id: i64,
}

async fn api_bots_forward_message(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Json(body): Json<ForwardCopyBody>,
) -> impl IntoResponse {
    match state
        .bots
        .forward_message(&name, body.chat_id, body.from_chat_id, body.message_id)
        .await
    {
        Ok(result) => Json(json!({ "result": result })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

async fn api_bots_copy_message(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Json(body): Json<ForwardCopyBody>,
) -> impl IntoResponse {
    match state
        .bots
        .copy_message(&name, body.chat_id, body.from_chat_id, body.message_id)
        .await
    {
        Ok(result) => Json(json!({ "result": result })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

async fn api_bots_send_photo(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Json(params): Json<Value>,
) -> impl IntoResponse {
    match state.bots.send_photo(&name, params).await {
        Ok(result) => Json(json!({ "result": result })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

async fn api_bots_send_document(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Json(params): Json<Value>,
) -> impl IntoResponse {
    match state.bots.send_document(&name, params).await {
        Ok(result) => Json(json!({ "result": result })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

#[derive(Deserialize)]
struct ChatActionBody {
    chat_id: Value,
    action: String,
}

async fn api_bots_send_chat_action(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Json(body): Json<ChatActionBody>,
) -> impl IntoResponse {
    match state
        .bots
        .send_chat_action(&name, body.chat_id, &body.action)
        .await
    {
        Ok(ok) => Json(json!({ "ok": ok })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

async fn api_bots_me(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> impl IntoResponse {
    match state.bots.get_me(&name).await {
        Ok(result) => Json(json!({ "result": result })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

async fn api_bots_get_chat(
    State(state): State<Arc<AppState>>,
    Path((name, chat_id)): Path<(String, String)>,
) -> impl IntoResponse {
    let chat_id = parse_chat_id(&chat_id);
    match state.bots.get_chat(&name, chat_id).await {
        Ok(result) => Json(json!({ "result": result })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

fn parse_chat_id(chat_id: &str) -> Value {
    if let Ok(id) = chat_id.parse::<i64>() {
        json!(id)
    } else {
        json!(chat_id)
    }
}

async fn api_bots_set_webhook(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Json(params): Json<Value>,
) -> impl IntoResponse {
    match state.bots.set_webhook(&name, params).await {
        Ok(ok) => Json(json!({ "ok": ok })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

#[derive(Deserialize, Default)]
struct DeleteWebhookBody {
    drop_pending_updates: Option<bool>,
}

async fn api_bots_delete_webhook(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Query(q): Query<DeleteWebhookBody>,
) -> impl IntoResponse {
    match state
        .bots
        .delete_webhook(&name, q.drop_pending_updates)
        .await
    {
        Ok(ok) => Json(json!({ "ok": ok })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}

async fn api_bots_webhook_info(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> impl IntoResponse {
    match state.bots.get_webhook_info(&name).await {
        Ok(result) => Json(json!({ "result": result })).into_response(),
        Err(e) => err_json(e).into_response(),
    }
}
