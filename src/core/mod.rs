//! Core: HTTP client, errors, and Telegram models.

mod client;
mod error;
pub mod models;

pub(crate) use client::validate_bot_method;
pub use client::{ApiClient, ApiResponse};
pub use error::TelegramError;
pub use models::*;
