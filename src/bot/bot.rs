//! Bot struct with builder and high-level API methods.

use std::path::Path;

use crate::config::{BotConfig, ParseMode};
use crate::core::validate_bot_method;
use crate::core::{ApiClient, Chat, Message, MessageId, TelegramError, Update, User};
use reqwest::multipart::{Form, Part};
use serde::Serialize;
use serde_json::{json, Value};

/// Bot instance: config + API client. Builder via `Bot::new().token(...).workers(...)`.
pub struct Bot {
    pub(crate) config: BotConfig,
    pub(crate) api: ApiClient,
}

impl Bot {
    /// Create a new bot builder.
    pub fn new() -> Self {
        Self {
            config: BotConfig::default(),
            api: ApiClient::new(""),
        }
    }

    /// Set the bot token.
    pub fn token(mut self, token: impl Into<String>) -> Self {
        let token = token.into();
        self.config.token = token.clone();
        self.api = ApiClient::new(token);
        self
    }

    /// Set number of workers for processing updates.
    pub fn workers(mut self, workers: usize) -> Self {
        self.config.workers = workers;
        self
    }

    /// Set default parse mode for messages.
    pub fn parse_mode(mut self, mode: ParseMode) -> Self {
        self.config.parse_mode = mode;
        self
    }

    /// Call any Bot API method with a JSON body. Empty/`null` params use GET.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, TelegramError> {
        validate_bot_method(method)?;
        match &params {
            Value::Null => self.api.get_value(method).await,
            Value::Object(map) if map.is_empty() => self.api.get_value(method).await,
            _ => self.api.post_value(method, &params).await,
        }
    }

    /// `getMe`.
    pub async fn get_me(&self) -> Result<User, TelegramError> {
        self.api.get("getMe").await
    }

    /// Send a text message to a chat. High-level wrapper for handlers.
    pub async fn send_message(&self, chat_id: i64, text: &str) -> Result<Message, TelegramError> {
        self.send_message_optional(chat_id, text, None).await
    }

    /// Send a text message with optional parse mode.
    pub async fn send_message_optional(
        &self,
        chat_id: i64,
        text: &str,
        parse_mode_override: Option<ParseMode>,
    ) -> Result<Message, TelegramError> {
        let mut params = json!({
            "chat_id": chat_id,
            "text": text,
        });
        if let Some(mode) = parse_mode_override
            .as_ref()
            .or(Some(&self.config.parse_mode))
            .and_then(ParseMode::as_str)
        {
            params["parse_mode"] = json!(mode);
        }
        self.api.post("sendMessage", &params).await
    }

    /// `sendMessage` with arbitrary JSON fields (`reply_to_message_id`, `reply_markup`, …).
    pub async fn send_message_params(&self, mut params: Value) -> Result<Message, TelegramError> {
        self.apply_default_parse_mode(&mut params, "parse_mode");
        self.api.post("sendMessage", &params).await
    }

    /// `editMessageText`. Returns a `Message` or `true` (inline), so this is a raw value.
    pub async fn edit_message_text(&self, mut params: Value) -> Result<Value, TelegramError> {
        self.apply_default_parse_mode(&mut params, "parse_mode");
        self.api.post_value("editMessageText", &params).await
    }

    /// `deleteMessage`.
    pub async fn delete_message(
        &self,
        chat_id: Value,
        message_id: i64,
    ) -> Result<bool, TelegramError> {
        #[derive(Serialize)]
        struct Body {
            chat_id: Value,
            message_id: i64,
        }
        self.api
            .post(
                "deleteMessage",
                &Body {
                    chat_id,
                    message_id,
                },
            )
            .await
    }

    /// `forwardMessage`.
    pub async fn forward_message(
        &self,
        chat_id: Value,
        from_chat_id: Value,
        message_id: i64,
    ) -> Result<Message, TelegramError> {
        #[derive(Serialize)]
        struct Body {
            chat_id: Value,
            from_chat_id: Value,
            message_id: i64,
        }
        self.api
            .post(
                "forwardMessage",
                &Body {
                    chat_id,
                    from_chat_id,
                    message_id,
                },
            )
            .await
    }

    /// `copyMessage`.
    pub async fn copy_message(
        &self,
        chat_id: Value,
        from_chat_id: Value,
        message_id: i64,
    ) -> Result<MessageId, TelegramError> {
        #[derive(Serialize)]
        struct Body {
            chat_id: Value,
            from_chat_id: Value,
            message_id: i64,
        }
        self.api
            .post(
                "copyMessage",
                &Body {
                    chat_id,
                    from_chat_id,
                    message_id,
                },
            )
            .await
    }

    /// `sendPhoto`. `photo` may be a `file_id`, HTTP URL, or local filesystem path.
    pub async fn send_photo(
        &self,
        chat_id: Value,
        photo: impl Into<String>,
        caption: Option<String>,
    ) -> Result<Message, TelegramError> {
        let mut params = json!({ "chat_id": chat_id, "photo": photo.into() });
        if let Some(caption) = caption {
            params["caption"] = json!(caption);
        }
        let value = self.send_photo_params(params).await?;
        Ok(serde_json::from_value(value)?)
    }

    /// `sendPhoto` with a full JSON body (local path uploads via multipart).
    pub async fn send_photo_params(&self, params: Value) -> Result<Value, TelegramError> {
        self.invoke_maybe_file("sendPhoto", "photo", params).await
    }

    /// `sendDocument`. `document` may be a `file_id`, HTTP URL, or local filesystem path.
    pub async fn send_document(
        &self,
        chat_id: Value,
        document: impl Into<String>,
        caption: Option<String>,
    ) -> Result<Message, TelegramError> {
        let mut params = json!({ "chat_id": chat_id, "document": document.into() });
        if let Some(caption) = caption {
            params["caption"] = json!(caption);
        }
        let value = self.send_document_params(params).await?;
        Ok(serde_json::from_value(value)?)
    }

    /// `sendDocument` with a full JSON body (local path uploads via multipart).
    pub async fn send_document_params(&self, params: Value) -> Result<Value, TelegramError> {
        self.invoke_maybe_file("sendDocument", "document", params)
            .await
    }

    /// `sendChatAction`.
    pub async fn send_chat_action(
        &self,
        chat_id: Value,
        action: &str,
    ) -> Result<bool, TelegramError> {
        #[derive(Serialize)]
        struct Body<'a> {
            chat_id: Value,
            action: &'a str,
        }
        self.api
            .post("sendChatAction", &Body { chat_id, action })
            .await
    }

    /// `getChat`.
    pub async fn get_chat(&self, chat_id: Value) -> Result<Chat, TelegramError> {
        #[derive(Serialize)]
        struct Body {
            chat_id: Value,
        }
        self.api.post("getChat", &Body { chat_id }).await
    }

    /// `pinChatMessage`.
    pub async fn pin_chat_message(
        &self,
        chat_id: Value,
        message_id: i64,
        disable_notification: Option<bool>,
    ) -> Result<bool, TelegramError> {
        let mut params = json!({ "chat_id": chat_id, "message_id": message_id });
        if let Some(v) = disable_notification {
            params["disable_notification"] = json!(v);
        }
        self.api.post("pinChatMessage", &params).await
    }

    /// `unpinChatMessage`. Omit `message_id` to unpin the most recent pin.
    pub async fn unpin_chat_message(
        &self,
        chat_id: Value,
        message_id: Option<i64>,
    ) -> Result<bool, TelegramError> {
        let mut params = json!({ "chat_id": chat_id });
        if let Some(id) = message_id {
            params["message_id"] = json!(id);
        }
        self.api.post("unpinChatMessage", &params).await
    }

    /// `setWebhook`.
    pub async fn set_webhook(&self, params: Value) -> Result<bool, TelegramError> {
        self.api.post("setWebhook", &params).await
    }

    /// `deleteWebhook`.
    pub async fn delete_webhook(
        &self,
        drop_pending_updates: Option<bool>,
    ) -> Result<bool, TelegramError> {
        let mut params = json!({});
        if let Some(v) = drop_pending_updates {
            params["drop_pending_updates"] = json!(v);
        }
        if params.as_object().map(|o| o.is_empty()).unwrap_or(true) {
            self.api.get("deleteWebhook").await
        } else {
            self.api.post("deleteWebhook", &params).await
        }
    }

    /// `getWebhookInfo`.
    pub async fn get_webhook_info(&self) -> Result<Value, TelegramError> {
        self.api.get_value("getWebhookInfo").await
    }

    /// `getUpdates` (long polling).
    pub async fn get_updates(
        &self,
        offset: i64,
        timeout: u64,
        limit: Option<u32>,
    ) -> Result<Vec<Update>, TelegramError> {
        self.api.get_updates(offset, timeout, limit).await
    }

    /// Answer a callback query (e.g. to remove loading state).
    pub async fn answer_callback_query(
        &self,
        callback_query_id: &str,
        text: Option<&str>,
    ) -> Result<bool, TelegramError> {
        #[derive(Serialize)]
        struct AnswerCallbackQuery<'a> {
            callback_query_id: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            text: Option<&'a str>,
        }
        let body = AnswerCallbackQuery {
            callback_query_id,
            text,
        };
        self.api.post("answerCallbackQuery", &body).await
    }

    /// Run the bot with the given dispatcher (start polling).
    pub async fn run(self, dispatcher: Dispatcher) -> Result<(), TelegramError> {
        crate::runtime::Polling::new(self, dispatcher).start().await
    }

    fn apply_default_parse_mode(&self, params: &mut Value, field: &str) {
        if params.get(field).is_some() {
            return;
        }
        if let Some(mode) = self.config.parse_mode.as_str() {
            params[field] = json!(mode);
        }
    }

    async fn invoke_maybe_file(
        &self,
        method: &str,
        file_field: &str,
        params: Value,
    ) -> Result<Value, TelegramError> {
        let path = params
            .get(file_field)
            .and_then(Value::as_str)
            .map(Path::new);
        if let Some(path) = path {
            if path.is_file() {
                return self
                    .post_local_file(method, file_field, path, &params)
                    .await;
            }
        }
        self.api.post_value(method, &params).await
    }

    async fn post_local_file(
        &self,
        method: &str,
        file_field: &str,
        path: &Path,
        params: &Value,
    ) -> Result<Value, TelegramError> {
        let bytes = tokio::fs::read(path)
            .await
            .map_err(|e| TelegramError::Io(e.to_string()))?;
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("file")
            .to_string();
        let part = Part::bytes(bytes).file_name(filename);
        let mut form = Form::new().part(file_field.to_string(), part);
        if let Some(obj) = params.as_object() {
            for (key, value) in obj {
                if key == file_field {
                    continue;
                }
                form = form.text(key.clone(), value_to_form_text(value));
            }
        }
        self.api.post_multipart_value(method, form).await
    }
}

fn value_to_form_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => {
            if *b {
                "true".into()
            } else {
                "false".into()
            }
        }
        other => other.to_string(),
    }
}

impl Default for Bot {
    fn default() -> Self {
        Self::new()
    }
}

use crate::dispatcher::Dispatcher;
