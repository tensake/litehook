use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use sqlx::types::Json;

pub const WEBHOOK_VERSION: u8 = 1;

/// Post reactions
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct PostReaction {
    pub emoji: Option<String>,
    pub count: Option<String>,
}

/// DB row for Post
#[derive(FromRow)]
pub struct PostRow {
    pub id: String,
    pub author: Option<String>,
    pub text: Option<String>,
    pub media: Json<Option<Vec<String>>>,
    pub reactions: Json<Option<Vec<PostReaction>>>,
    pub views: Option<String>,
    pub date: Option<String>,
}

/// Post
#[derive(Serialize, Clone, PartialEq, Debug, Default)]
pub struct Post {
    pub id: String,
    pub author: Option<String>,
    pub text: Option<String>,
    pub media: Option<Vec<String>>,
    pub reactions: Option<Vec<PostReaction>>,
    pub views: Option<String>,
    pub date: Option<String>,
}

/// Channel counters for post
///
/// Values are strings from channel's page counters (e.g. "1.8M", "1.2k")
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct ChannelCounters {
    pub subscribers: Option<String>,
    pub photos: Option<String>,
    pub videos: Option<String>,
    pub links: Option<String>,
}

/// Channel
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Channel {
    pub id: String,
    pub name: Option<String>,
    pub image: Option<String>,
    pub counters: ChannelCounters,
    pub description: Option<String>,
}

/// Source metadata attached to every webhook event.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct WebhookSource {
    pub id: String,
    pub kind: String,
    pub platform: String,
}

/// Standardized v1 webhook envelope sent by all sources.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct WebhookEnvelope {
    pub version: u8,
    pub id: String,
    pub timestamp: String,
    pub source: WebhookSource,
    #[serde(flatten)]
    pub payload: WebhookEvent,
}

impl WebhookEnvelope {
    pub fn new(source: WebhookSource, payload: WebhookEvent) -> Self {
        Self {
            version: WEBHOOK_VERSION,
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: now_iso8601_utc(),
            source,
            payload,
        }
    }
}

/// Typed webhook event payload serialized as `{ "event": "...", "data": { ... } }`.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "event", content = "data")]
pub enum WebhookEvent {
    #[serde(rename = "message.created")]
    MessageCreated(MessageCreatedData),
    #[serde(rename = "message.edited")]
    MessageEdited(MessageEditedData),
    #[serde(rename = "message.deleted")]
    MessageDeleted(MessageDeletedData),
    #[serde(rename = "user.status")]
    UserStatus(UserStatusData),
    #[serde(rename = "user.profile")]
    UserProfile(UserProfileData),
    #[serde(rename = "chat.action")]
    ChatAction(ChatActionData),
    #[serde(rename = "chat.title")]
    ChatTitle(ChatTitleData),
    #[serde(rename = "chat.photo")]
    ChatPhoto(ChatPhotoData),
}

impl WebhookEvent {
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::MessageCreated(_) => "message.created",
            Self::MessageEdited(_) => "message.edited",
            Self::MessageDeleted(_) => "message.deleted",
            Self::UserStatus(_) => "user.status",
            Self::UserProfile(_) => "user.profile",
            Self::ChatAction(_) => "chat.action",
            Self::ChatTitle(_) => "chat.title",
            Self::ChatPhoto(_) => "chat.photo",
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct MessageCreatedData {
    pub id: String,
    pub chat_id: String,
    pub message_id: String,
    pub author: Option<String>,
    pub text: Option<String>,
    pub media: Option<Vec<String>>,
    pub reactions: Option<Vec<PostReaction>>,
    pub views: Option<String>,
    pub date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<Channel>,
}

impl MessageCreatedData {
    pub fn from_scraped_post(post: &Post, channel: &Channel) -> Self {
        let message_id = post
            .id
            .split_once('/')
            .map(|(_, msg_id)| msg_id)
            .unwrap_or(&post.id)
            .to_string();

        Self {
            id: post.id.clone(),
            chat_id: channel.id.clone(),
            message_id,
            author: post.author.clone(),
            text: post.text.clone(),
            media: post.media.clone(),
            reactions: post.reactions.clone(),
            views: post.views.clone(),
            date: post.date.clone(),
            channel: Some(channel.clone()),
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct MessageEditedData {
    pub chat_id: String,
    pub message_id: String,
    pub text: Option<String>,
    pub media: Option<Vec<String>>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct MessageDeletedData {
    pub chat_id: String,
    pub message_ids: Vec<String>,
    pub is_permanent: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct UserStatusData {
    pub user_id: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub was_online: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FieldChange<T> {
    pub old: T,
    pub new: T,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct UserProfileChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<FieldChange<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<FieldChange<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usernames: Option<FieldChange<Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_photo_id: Option<FieldChange<Option<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bio: Option<FieldChange<Option<String>>>,
}

impl UserProfileChanges {
    pub fn is_empty(&self) -> bool {
        self.first_name.is_none()
            && self.last_name.is_none()
            && self.usernames.is_none()
            && self.profile_photo_id.is_none()
            && self.bio.is_none()
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct UserProfileData {
    pub user_id: String,
    pub changes: UserProfileChanges,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ChatActionData {
    pub chat_id: String,
    pub sender_id: String,
    pub action: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ChatTitleData {
    pub chat_id: String,
    pub title: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ChatPhotoData {
    pub chat_id: String,
    pub photo_id: Option<String>,
}

/// Format a Unix timestamp in seconds as an ISO-8601 UTC string (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn format_iso8601_utc(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(86_400);
    let secs = unix_secs.rem_euclid(86_400);
    let hour = secs / 3_600;
    let minute = (secs % 3_600) / 60;
    let second = secs % 60;

    // Howard Hinnant's civil-from-days algorithm
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };

    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Current UTC time formatted as ISO-8601 (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn now_iso8601_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    format_iso8601_utc(secs)
}

/// Parsed page with channel and posts
#[derive(Serialize, Debug)]
pub struct Page {
    pub channel: Channel,
    pub posts: Vec<Post>,
}

/// Saved account stored in SQLite (used by sources like `telegram_client`).
#[derive(FromRow, Clone, Debug)]
pub struct Account {
    pub id: String,
    pub platform: String,
    pub label: String,
    pub phone_number: String,
    pub api_id: i32,
    pub api_hash: String,
    pub created_at: String,
}

/// Public account view returned by the HTTP API (omits `api_hash`).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct AccountInfo {
    pub id: String,
    pub platform: String,
    pub label: String,
    pub phone_number: String,
    pub api_id: i32,
    pub created_at: String,
}

impl From<Account> for AccountInfo {
    fn from(acc: Account) -> Self {
        Self {
            id: acc.id,
            platform: acc.platform,
            label: acc.label,
            phone_number: acc.phone_number,
            api_id: acc.api_id,
            created_at: acc.created_at,
        }
    }
}

/// Recorded webhook delivery attempt stored in SQLite.
#[derive(Serialize, Deserialize, FromRow, Clone, Debug, PartialEq)]
pub struct WebhookRun {
    pub id: String,
    pub delivery_id: String,
    pub source_id: String,
    pub source_kind: String,
    pub platform: String,
    pub event: String,
    pub webhook_url: String,
    pub payload: serde_json::Value,
    pub success: bool,
    pub status_code: Option<i64>,
    pub error: Option<String>,
    pub attempts: i64,
    pub created_at: String,
    pub replay_of: Option<String>,
}

/// Health check result
#[derive(Serialize)]
pub struct Health {
    pub ok: bool,
    pub sources: usize,
}

/// Convert PostRow to Post
impl From<PostRow> for Post {
    fn from(row: PostRow) -> Self {
        Self {
            id: row.id,
            author: row.author,
            text: row.text,
            media: row.media.0,
            reactions: row.reactions.0,
            views: row.views,
            date: row.date,
        }
    }
}
