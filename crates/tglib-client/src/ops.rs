use serde::{Deserialize, Serialize};

use tglib_core::{TelegramChatId, TelegramMessageId, TelegramUserId};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ListChatsRequest {
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ListChatsResponse {
    pub chats: Vec<TelegramChat>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TelegramChat {
    pub id: TelegramChatId,
    pub title: String,
    pub chat_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SearchChatsRequest {
    pub query: String,
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GetMessagesRequest {
    pub chat_id: TelegramChatId,
    pub limit: Option<u32>,
}

fn default_content_kind() -> String {
    "text".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TelegramMessage {
    pub chat_id: TelegramChatId,
    pub message_id: TelegramMessageId,
    pub sender_id: Option<TelegramUserId>,
    /// Message text, or caption for media.
    pub text: Option<String>,
    /// `text`, `photo`, `document`, `voice`, or `other`.
    #[serde(default = "default_content_kind")]
    pub content_kind: String,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SendMessageRequest {
    pub chat_id: TelegramChatId,
    pub text: String,
    #[serde(default)]
    pub parse_mode: crate::ParseMode,
    /// Send as a reply to this message in the same chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to_message_id: Option<TelegramMessageId>,
}

/// A Telegram user as seen by the connected account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramUser {
    pub id: TelegramUserId,
    pub first_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
    /// Primary active username, without `@`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default)]
    pub is_bot: bool,
}

impl TelegramUser {
    /// `First Last`, falling back to `@username`, then `user <id>`.
    pub fn display_name(&self) -> String {
        let full = format!(
            "{} {}",
            self.first_name,
            self.last_name.as_deref().unwrap_or("")
        );
        let full = full.trim();
        if !full.is_empty() {
            return full.to_string();
        }
        match &self.username {
            Some(u) => format!("@{u}"),
            None => format!("user {}", self.id.0),
        }
    }

    /// `@username` when the user has one.
    pub fn mention(&self) -> Option<String> {
        self.username.as_ref().map(|u| format!("@{u}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramChatMember {
    pub user: TelegramUser,
    /// `creator`, `administrator`, `member`, `restricted`, `left`, or `banned`.
    pub status: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GetChatMembersRequest {
    pub chat_id: TelegramChatId,
    /// Max members to return (default 200).
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatMembersResponse {
    /// Total reported by Telegram; may exceed `members.len()` when limited.
    pub total_count: u32,
    pub members: Vec<TelegramChatMember>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ForwardMessagesRequest {
    pub from_chat_id: TelegramChatId,
    pub to_chat_id: TelegramChatId,
    pub message_ids: Vec<TelegramMessageId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EditMessageRequest {
    pub chat_id: TelegramChatId,
    pub message_id: TelegramMessageId,
    pub text: String,
    #[serde(default)]
    pub parse_mode: crate::ParseMode,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeleteMessagesRequest {
    pub chat_id: TelegramChatId,
    pub message_ids: Vec<TelegramMessageId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RegisterUserRequest {
    pub first_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SendPhotoRequest {
    pub chat_id: TelegramChatId,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default)]
    pub parse_mode: crate::ParseMode,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SendDocumentRequest {
    pub chat_id: TelegramChatId,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default)]
    pub parse_mode: crate::ParseMode,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DownloadFileRequest {
    pub file_id: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<i32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DownloadedFile {
    pub file_id: i32,
    pub local_path: String,
    pub size: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JoinPublicChatRequest {
    pub username: String,
}
