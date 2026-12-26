use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::model::AccountInfo;
use crate::sources::deserialize_items;

/// Config for Telegram scraper.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct TelegramScraperConfig {
    pub id: String,
    pub channel_url: String,
    pub poll_interval: i64,
    pub webhook_url: String,
}

/// Config for Telegram client.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TelegramClientConfig {
    pub id: String,
    pub account_id: String,
    pub webhook_url: String,

    #[serde(default, deserialize_with = "deserialize_items")]
    pub channel_ids: Vec<String>,

    #[serde(default, deserialize_with = "deserialize_items")]
    pub watch_user_ids: Vec<String>,

    #[serde(default, deserialize_with = "deserialize_items")]
    pub watch_events: Vec<String>,
}

/// Request body for `POST /accounts/auth/start`.
#[derive(Deserialize, Debug)]
pub struct StartAuthRequest {
    pub platform: String,
    #[serde(default)]
    pub label: String,
    pub phone_number: String,
    pub api_id: i32,
    pub api_hash: String,
}

/// Request body for `POST /accounts/auth/{session_id}/code`.
#[derive(Deserialize, Debug)]
pub struct AuthCodeRequest {
    pub code: String,
}

/// Request body for `POST /accounts/auth/{session_id}/password`.
#[derive(Deserialize, Debug)]
pub struct AuthPasswordRequest {
    pub password: String,
}

/// Response body returned by account authentication step endpoints.
#[derive(Serialize, Debug)]
pub struct AuthStepResponse {
    pub session_id: String,
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountInfo>,
}

/// Parsed chat/user target from user configuration.
#[derive(Debug, PartialEq, Eq)]
pub enum ChannelTarget {
    ChatId(i64),
    Username(String),
}

/// Cached user profile fields used to emit diffs on `Update::User` / `Update::UserFullInfo`.
#[derive(Default)]
pub struct UserSnapshot {
    pub first_name: String,
    pub last_name: String,
    pub usernames: Vec<String>,
    pub profile_photo_id: Option<i64>,
    pub bio: Option<String>,
}

/// Per-listener cached state used to filter out unchanged status/profile/chat updates.
#[derive(Default)]
pub struct MonitorState {
    pub user_statuses: HashMap<i64, String>,
    pub user_profiles: HashMap<i64, UserSnapshot>,
    pub chat_titles: HashMap<i64, String>,
    pub chat_photos: HashMap<i64, Option<String>>,
}
