//! HTTP client for Telegram Bot API.

use crate::core::error::TelegramError;
use crate::core::models::Update;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

/// Raw API response wrapper. Telegram returns `{ ok: true, result: T }` or `{ ok: false, description, error_code }`.
#[derive(Debug, serde::Deserialize)]
pub struct ApiResponse<T> {
    pub ok: bool,
    pub result: Option<T>,
    pub description: Option<String>,
    pub error_code: Option<i32>,
}

/// Low-level HTTP client for Telegram Bot API. No bot or handler logic.
#[derive(Clone)]
pub struct ApiClient {
    #[allow(dead_code)]
    token: String,
    client: reqwest::Client,
    base_url: String,
}

pub(crate) fn validate_bot_method(method: &str) -> Result<(), TelegramError> {
    if method.is_empty() || method.len() > 64 || !method.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return Err(TelegramError::Invalid("invalid Bot API method name".into()));
    }
    Ok(())
}

impl ApiClient {
    /// Create a new API client with the given bot token.
    pub fn new(token: impl Into<String>) -> Self {
        let token = token.into();
        let base_url = format!("https://api.telegram.org/bot{}/", token);
        Self {
            token: token.clone(),
            client: reqwest::Client::new(),
            base_url,
        }
    }

    /// Create with a custom reqwest client (e.g. for timeouts or proxy).
    pub fn with_client(token: impl Into<String>, client: reqwest::Client) -> Self {
        let token = token.into();
        let base_url = format!("https://api.telegram.org/bot{}/", token);
        Self {
            token,
            client,
            base_url,
        }
    }

    fn method_url(&self, method: &str) -> Result<String, TelegramError> {
        validate_bot_method(method)?;
        Ok(format!("{}{}", self.base_url, method))
    }

    async fn parse_raw(&self, res: reqwest::Response) -> Result<Value, TelegramError> {
        let bytes = res.bytes().await?;
        let api: ApiResponse<Value> = serde_json::from_slice(&bytes)?;
        if api.ok {
            Ok(api.result.unwrap_or(Value::Null))
        } else {
            Err(TelegramError::Api {
                description: api
                    .description
                    .unwrap_or_else(|| "Unknown error".to_string()),
                error_code: api.error_code,
            })
        }
    }

    async fn parse_typed<T>(&self, res: reqwest::Response) -> Result<T, TelegramError>
    where
        T: DeserializeOwned,
    {
        let value = self.parse_raw(res).await?;
        serde_json::from_value(value).map_err(Into::into)
    }

    /// GET request to method, parse JSON into T.
    pub async fn get<T>(&self, method: &str) -> Result<T, TelegramError>
    where
        T: DeserializeOwned,
    {
        let url = self.method_url(method)?;
        let res = self.client.get(&url).send().await?;
        self.parse_typed(res).await
    }

    /// GET request returning the raw Telegram `result` value.
    pub async fn get_value(&self, method: &str) -> Result<Value, TelegramError> {
        let url = self.method_url(method)?;
        let res = self.client.get(&url).send().await?;
        self.parse_raw(res).await
    }

    /// POST request with JSON body, parse response into T.
    pub async fn post<T, B>(&self, method: &str, body: &B) -> Result<T, TelegramError>
    where
        T: DeserializeOwned,
        B: Serialize + ?Sized,
    {
        let url = self.method_url(method)?;
        let res = self.client.post(&url).json(body).send().await?;
        self.parse_typed(res).await
    }

    /// POST JSON and return the raw Telegram `result` value.
    pub async fn post_value(&self, method: &str, body: &Value) -> Result<Value, TelegramError> {
        let url = self.method_url(method)?;
        let res = self.client.post(&url).json(body).send().await?;
        self.parse_raw(res).await
    }

    /// POST `multipart/form-data` (file uploads) and parse into T.
    pub async fn post_multipart<T>(
        &self,
        method: &str,
        form: reqwest::multipart::Form,
    ) -> Result<T, TelegramError>
    where
        T: DeserializeOwned,
    {
        let url = self.method_url(method)?;
        let res = self.client.post(&url).multipart(form).send().await?;
        self.parse_typed(res).await
    }

    /// POST `multipart/form-data` and return the raw Telegram `result` value.
    pub async fn post_multipart_value(
        &self,
        method: &str,
        form: reqwest::multipart::Form,
    ) -> Result<Value, TelegramError> {
        let url = self.method_url(method)?;
        let res = self.client.post(&url).multipart(form).send().await?;
        self.parse_raw(res).await
    }

    /// Get updates (long polling). Used by the runtime.
    pub async fn get_updates(
        &self,
        offset: i64,
        timeout: u64,
        limit: Option<u32>,
    ) -> Result<Vec<Update>, TelegramError> {
        #[derive(Serialize)]
        struct GetUpdates {
            offset: i64,
            timeout: u64,
            #[serde(skip_serializing_if = "Option::is_none")]
            limit: Option<u32>,
        }
        let body = GetUpdates {
            offset,
            timeout,
            limit,
        };
        self.post("getUpdates", &body).await
    }
}
