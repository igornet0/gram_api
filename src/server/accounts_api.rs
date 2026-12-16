//! Account registry + TDLib operation routes.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::response::{Html, IntoResponse, Json, Response};
use axum::routing::{get, post};
use axum::Router;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::control::{ControlError, LoginRequest};

use super::{err_json, session_urls, AppState};

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/accounts/:id", get(account_session_page))
        .route("/api/accounts", get(api_accounts_list))
        .route("/api/accounts/login", post(api_accounts_login))
        .route(
            "/api/accounts/:id",
            get(api_accounts_get).delete(api_accounts_remove),
        )
        .route("/api/accounts/:id/start", post(api_accounts_start))
        .route("/api/accounts/:id/stop", post(api_accounts_stop))
        .route("/api/accounts/:id/logout", post(api_accounts_logout))
        .route("/api/accounts/:id/status", get(api_accounts_status))
        .route("/api/accounts/:id/send", post(api_accounts_send))
        .route("/api/accounts/:id/editMessage", post(api_accounts_edit))
        .route(
            "/api/accounts/:id/deleteMessages",
            post(api_accounts_delete),
        )
        .route(
            "/api/accounts/:id/forwardMessages",
            post(api_accounts_forward),
        )
        .route("/api/accounts/:id/sendPhoto", post(api_accounts_send_photo))
        .route(
            "/api/accounts/:id/sendDocument",
            post(api_accounts_send_document),
        )
        .route("/api/accounts/:id/chats", get(api_accounts_list_chats))
        .route(
            "/api/accounts/:id/chats/search",
            post(api_accounts_search_chats),
        )
        .route(
            "/api/accounts/:id/chats/:chat_id",
            get(api_accounts_get_chat),
        )
        .route(
            "/api/accounts/:id/chats/:chat_id/messages",
            get(api_accounts_get_messages),
        )
        .route("/api/accounts/:id/profile", get(api_accounts_profile))
        .route("/api/accounts/:id/join", post(api_accounts_join))
        .route("/api/accounts/:id/leave", post(api_accounts_leave))
        .route("/api/accounts/:id/download", post(api_accounts_download))
        .route(
            "/api/accounts/:id/watch",
            get(api_accounts_watch_status)
                .post(api_accounts_watch_start)
                .delete(api_accounts_watch_stop),
        )
        .route("/api/accounts/:id/watch/hits", get(api_accounts_watch_hits))
}

async fn account_session_page(Path(id): Path<String>) -> Html<String> {
    let html = include_str!("account.html").replace("{{ACCOUNT_ID}}", &id);
    Html(html)
}

async fn api_accounts_list(State(state): State<Arc<AppState>>) -> Response {
    match state.accounts.list() {
        Ok(list) => {
            let accounts: Vec<_> = list
                .into_iter()
                .map(|a| {
                    let running = state.accounts.is_live(&a.key);
                    json!({
                        "key": a.key,
                        "phone": a.phone,
                        "account_id": a.account_id,
                        "display_name": a.display_name,
                        "username": a.username,
                        "created_at": a.created_at,
                        "running": running,
                    })
                })
                .collect();
            Json(json!({ "accounts": accounts })).into_response()
        }
        Err(e) => err_json(e),
    }
}

#[derive(Deserialize)]
struct LoginBody {
    phone: String,
    code: Option<String>,
    password: Option<String>,
    first_name: Option<String>,
}

async fn api_accounts_login(
    State(state): State<Arc<AppState>>,
    Json(body): Json<LoginBody>,
) -> Response {
    let req = LoginRequest {
        phone: body.phone,
        code: body.code,
        password: body.password,
        first_name: body.first_name,
    };
    match state
        .accounts
        .login(req, crate::control::LoginPrompts::None)
        .await
    {
        Ok(res) => Json(json!({
            "key": res.key,
            "phase": res.phase,
            "message": res.message,
            "account": res.view,
        }))
        .into_response(),
        Err(e) => err_json(e),
    }
}

async fn api_accounts_get(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Response {
    match state.accounts.info(&id) {
        Ok(rec) => Json(json!({ "account": rec })).into_response(),
        Err(e) => err_json(e),
    }
}

async fn api_accounts_status(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    match state.accounts.status(&id).await {
        Ok(v) => Json(json!({ "status": v })).into_response(),
        Err(e) => err_json(e),
    }
}

async fn api_accounts_start(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    match state.accounts.start(&id).await {
        Ok(v) => {
            let path = format!("/accounts/{}", v.key);
            let urls = session_urls(&state.config.ui.host, state.config.ui.port, &path);
            Json(json!({
                "status": v,
                "session_path": path,
                "session_urls": urls,
                "note": "Open session_urls.local or session_urls.lan. For LAN access bind with --host 0.0.0.0",
            }))
            .into_response()
        }
        Err(e) => err_json(e),
    }
}

async fn api_accounts_stop(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Response {
    match state.accounts.stop(&id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => err_json(e),
    }
}

async fn api_accounts_logout(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    match state.accounts.logout(&id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => err_json(e),
    }
}

async fn api_accounts_remove(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    match state.accounts.remove(&id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => err_json(e),
    }
}

fn chat_ref(chat: Option<&str>, chat_id: Option<&Value>) -> Result<String, ControlError> {
    if let Some(c) = chat.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(c.to_string());
    }
    match chat_id {
        Some(Value::Number(n)) => Ok(n.to_string()),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.trim().to_string()),
        _ => Err(ControlError::Invalid("chat or chat_id required".into())),
    }
}

#[derive(Deserialize)]
struct SendBody {
    chat: Option<String>,
    chat_id: Option<Value>,
    text: String,
}

async fn api_accounts_send(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<SendBody>,
) -> Response {
    let chat = match chat_ref(body.chat.as_deref(), body.chat_id.as_ref()) {
        Ok(c) => c,
        Err(e) => return err_json(e),
    };
    match state.accounts.send(&id, &chat, &body.text).await {
        Ok(message_id) => Json(json!({ "message_id": message_id })).into_response(),
        Err(e) => err_json(e),
    }
}

#[derive(Deserialize)]
struct EditBody {
    chat: Option<String>,
    chat_id: Option<Value>,
    message_id: i64,
    text: String,
}

async fn api_accounts_edit(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<EditBody>,
) -> Response {
    let chat = match chat_ref(body.chat.as_deref(), body.chat_id.as_ref()) {
        Ok(c) => c,
        Err(e) => return err_json(e),
    };
    match state
        .accounts
        .edit_message(&id, &chat, body.message_id, &body.text)
        .await
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => err_json(e),
    }
}

#[derive(Deserialize)]
struct DeleteBody {
    chat: Option<String>,
    chat_id: Option<Value>,
    message_ids: Vec<i64>,
}

async fn api_accounts_delete(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<DeleteBody>,
) -> Response {
    let chat = match chat_ref(body.chat.as_deref(), body.chat_id.as_ref()) {
        Ok(c) => c,
        Err(e) => return err_json(e),
    };
    match state
        .accounts
        .delete_messages(&id, &chat, body.message_ids)
        .await
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => err_json(e),
    }
}

#[derive(Deserialize)]
struct ForwardBody {
    from_chat: Option<String>,
    from_chat_id: Option<Value>,
    to_chat: Option<String>,
    to_chat_id: Option<Value>,
    message_ids: Vec<i64>,
}

async fn api_accounts_forward(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<ForwardBody>,
) -> Response {
    let from = match chat_ref(body.from_chat.as_deref(), body.from_chat_id.as_ref()) {
        Ok(c) => c,
        Err(e) => return err_json(e),
    };
    let to = match chat_ref(body.to_chat.as_deref(), body.to_chat_id.as_ref()) {
        Ok(c) => c,
        Err(e) => return err_json(e),
    };
    match state
        .accounts
        .forward_messages(&id, &from, &to, body.message_ids)
        .await
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => err_json(e),
    }
}

#[derive(Deserialize)]
struct MediaBody {
    chat: Option<String>,
    chat_id: Option<Value>,
    path: String,
    caption: Option<String>,
}

async fn api_accounts_send_photo(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<MediaBody>,
) -> Response {
    let chat = match chat_ref(body.chat.as_deref(), body.chat_id.as_ref()) {
        Ok(c) => c,
        Err(e) => return err_json(e),
    };
    match state
        .accounts
        .send_photo(&id, &chat, &body.path, body.caption)
        .await
    {
        Ok(message_id) => Json(json!({ "message_id": message_id })).into_response(),
        Err(e) => err_json(e),
    }
}

async fn api_accounts_send_document(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<MediaBody>,
) -> Response {
    let chat = match chat_ref(body.chat.as_deref(), body.chat_id.as_ref()) {
        Ok(c) => c,
        Err(e) => return err_json(e),
    };
    match state
        .accounts
        .send_document(&id, &chat, &body.path, body.caption)
        .await
    {
        Ok(message_id) => Json(json!({ "message_id": message_id })).into_response(),
        Err(e) => err_json(e),
    }
}

#[derive(Deserialize)]
struct LimitQuery {
    limit: Option<u32>,
}

async fn api_accounts_list_chats(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<LimitQuery>,
) -> Response {
    match state.accounts.list_chats(&id, q.limit).await {
        Ok(chats) => Json(json!({ "chats": chats.chats })).into_response(),
        Err(e) => err_json(e),
    }
}

#[derive(Deserialize)]
struct SearchBody {
    query: String,
    limit: Option<u32>,
}

async fn api_accounts_search_chats(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<SearchBody>,
) -> Response {
    match state
        .accounts
        .search_chats(&id, &body.query, body.limit)
        .await
    {
        Ok(chats) => Json(json!({ "chats": chats.chats })).into_response(),
        Err(e) => err_json(e),
    }
}

async fn api_accounts_get_chat(
    State(state): State<Arc<AppState>>,
    Path((id, chat_id)): Path<(String, String)>,
) -> Response {
    match state.accounts.get_chat(&id, &chat_id).await {
        Ok(chat) => Json(json!({ "chat": chat })).into_response(),
        Err(e) => err_json(e),
    }
}

async fn api_accounts_get_messages(
    State(state): State<Arc<AppState>>,
    Path((id, chat_id)): Path<(String, String)>,
    Query(q): Query<LimitQuery>,
) -> Response {
    match state.accounts.get_messages(&id, &chat_id, q.limit).await {
        Ok(messages) => Json(json!({ "messages": messages })).into_response(),
        Err(e) => err_json(e),
    }
}

async fn api_accounts_profile(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    match state.accounts.profile(&id).await {
        Ok(profile) => Json(json!({ "profile": profile })).into_response(),
        Err(e) => err_json(e),
    }
}

#[derive(Deserialize)]
struct JoinBody {
    username: String,
}

async fn api_accounts_join(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<JoinBody>,
) -> Response {
    match state.accounts.join_public_chat(&id, &body.username).await {
        Ok(chat) => Json(json!({ "chat": chat })).into_response(),
        Err(e) => err_json(e),
    }
}

#[derive(Deserialize)]
struct LeaveBody {
    chat: Option<String>,
    chat_id: Option<Value>,
}

async fn api_accounts_leave(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<LeaveBody>,
) -> Response {
    let chat = match chat_ref(body.chat.as_deref(), body.chat_id.as_ref()) {
        Ok(c) => c,
        Err(e) => return err_json(e),
    };
    match state.accounts.leave_chat(&id, &chat).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => err_json(e),
    }
}

#[derive(Deserialize)]
struct DownloadBody {
    file_id: i32,
    priority: Option<i32>,
}

async fn api_accounts_download(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<DownloadBody>,
) -> Response {
    match state
        .accounts
        .download_file(&id, body.file_id, body.priority)
        .await
    {
        Ok(file) => Json(json!({ "file": file })).into_response(),
        Err(e) => err_json(e),
    }
}

#[derive(Deserialize)]
struct WatchStartBody {
    chat_id: i64,
    keywords: Vec<String>,
}

async fn api_accounts_watch_start(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<WatchStartBody>,
) -> Response {
    match state.accounts.watch_start(&id, body.chat_id, body.keywords) {
        Ok(st) => Json(json!({ "watch": st })).into_response(),
        Err(e) => err_json(e),
    }
}

async fn api_accounts_watch_stop(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    let st = state.accounts.watch_stop(&id);
    Json(json!({ "watch": st })).into_response()
}

async fn api_accounts_watch_status(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    let st = state.accounts.watch_status(&id);
    Json(json!({ "watch": st })).into_response()
}

#[derive(Deserialize)]
struct HitsQuery {
    limit: Option<u32>,
}

async fn api_accounts_watch_hits(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<HitsQuery>,
) -> Response {
    let hits = state.accounts.watch_hits(&id, q.limit);
    Json(json!({ "hits": hits })).into_response()
}
