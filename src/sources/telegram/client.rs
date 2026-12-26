//! Some of this code is based on this example from tgt:
//! https://github.com/FedericoBruzzone/tgt/blob/main/examples/telegram.rs

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};

use serde::Serialize;
use serde_json::{Value, json};
use tdlib_rs::{
    enums::{
        AuthorizationState, Chat, ChatAction, ChatList, ChatTheme, ChatType, MessageContent,
        MessageSender, PaidMedia, Update, User, UserFullInfo, UserStatus,
    },
    functions, types,
};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio_util::sync::CancellationToken;

use super::TelegramClientConfig;
use crate::{events::Event, model::Post};

type Content = (Option<String>, Option<Vec<String>>);

const DEFAULT_EVENTS: &[&str] = &[
    "messages", "edits", "deletes", "status", "profile", "actions", "chat",
];

#[derive(Default)]
struct UserSnapshot {
    first_name: String,
    last_name: String,
    usernames: Vec<String>,
    profile_photo_id: Option<i64>,
    bio: Option<String>,
}

#[derive(Default)]
struct MonitorState {
    user_statuses: HashMap<i64, String>,
    user_profiles: HashMap<i64, UserSnapshot>,
    chat_titles: HashMap<i64, String>,
    chat_photos: HashMap<i64, Option<String>>,
}

struct DispatchContext {
    label: String,
    webhook_url: String,
    tx: mpsc::Sender<Event>,
    watched_chats: Arc<RwLock<HashSet<i64>>>,
    watched_users: Arc<RwLock<HashSet<i64>>>,
    enabled_events: HashSet<String>,
    state: Arc<Mutex<MonitorState>>,
}

impl DispatchContext {
    fn event_enabled(&self, kind: &str) -> bool {
        self.enabled_events.contains(kind)
    }

    fn is_watched_chat(&self, chat_id: i64) -> bool {
        self.watched_chats
            .read()
            .map(|ids| ids.contains(&chat_id))
            .unwrap_or(false)
    }

    fn is_watched_user(&self, user_id: i64) -> bool {
        self.watched_users
            .read()
            .map(|ids| ids.contains(&user_id))
            .unwrap_or(false)
    }

    fn is_watched_sender(&self, sender: &MessageSender) -> bool {
        match sender {
            MessageSender::User(u) => self.is_watched_user(u.user_id),
            MessageSender::Chat(_) => false,
        }
    }

    fn send(&self, event: Event) {
        if let Err(e) = self.tx.blocking_send(event) {
            tracing::error!("telegram client {} failed to send event: {}", self.label, e);
        }
    }

    fn send_raw(&self, payload: Value) {
        self.send(Event::Raw(self.webhook_url.clone(), payload));
    }
}

pub struct TelegramClient {
    pub cfg: TelegramClientConfig,
    pub client_id: i32,

    tx: mpsc::Sender<Event>,
    auth_rx: UnboundedReceiver<AuthorizationState>,
    auth_tx: UnboundedSender<AuthorizationState>,

    shutdown: CancellationToken,
}

impl TelegramClient {
    pub fn new(cfg: TelegramClientConfig, tx: mpsc::Sender<Event>) -> Self {
        let client_id = tdlib_rs::create_client();
        let shutdown = CancellationToken::new();
        let (auth_tx, auth_rx) = mpsc::unbounded_channel();

        Self {
            cfg,
            tx,
            auth_rx,
            auth_tx,
            client_id,
            shutdown,
        }
    }

    pub async fn run(&mut self) -> anyhow::Result<()> {
        let auth_tx = self.auth_tx.clone();
        let shutdown = self.shutdown.clone();
        let client_id = self.client_id;
        let watched_chats = Arc::new(RwLock::new(parse_numeric_ids(&self.cfg.channel_ids)));
        let watched_users = Arc::new(RwLock::new(parse_numeric_ids(&self.cfg.watch_user_ids)));
        let enabled_events = parse_enabled_events(&self.cfg.watch_events);
        let state = Arc::new(Mutex::new(MonitorState::default()));

        let ctx = DispatchContext {
            label: self.cfg.id.clone(),
            webhook_url: self.cfg.webhook_url.clone(),
            tx: self.tx.clone(),
            watched_chats: Arc::clone(&watched_chats),
            watched_users: Arc::clone(&watched_users),
            enabled_events,
            state: Arc::clone(&state),
        };

        // Spawn blocking because TDLib's tdlib_rs::receive() is a blocking function.
        tokio::task::spawn_blocking(move || {
            loop {
                if shutdown.is_cancelled() {
                    break;
                }
                if let Some((update, id)) = tdlib_rs::receive() {
                    if id != client_id {
                        continue;
                    }
                    match update {
                        Update::AuthorizationState(u) => {
                            let _ = auth_tx.send(u.authorization_state);
                        }
                        other => handle_update(other, &ctx),
                    }
                }
            }
        });

        self.send_tdlib_parameters().await?;
        self.handle_authorization_state().await?;
        functions::set_log_verbosity_level(2, self.client_id)
            .await
            .unwrap();

        tracing::info!("telegram client {} authenticated", self.cfg.id);
        self.warmup_chats().await;
        self.resolve_and_open_channels(&watched_chats, &state).await;
        self.resolve_users(&watched_users, &state).await;
        Ok(())
    }

    async fn warmup_chats(&self) {
        // Populate TDLib's local chat cache so private groups resolve reliably by ID.
        for list in [ChatList::Main, ChatList::Archive] {
            if let Err(e) = functions::load_chats(Some(list), 100, self.client_id).await
                && e.code != 404
            {
                tracing::debug!(
                    "telegram client {} load_chats returned {}: {}",
                    self.cfg.id,
                    e.code,
                    e.message
                );
            }
        }
    }

    async fn resolve_and_open_channels(
        &self,
        watched_chats: &Arc<RwLock<HashSet<i64>>>,
        state: &Arc<Mutex<MonitorState>>,
    ) {
        for raw in &self.cfg.channel_ids {
            let chat = match parse_channel_target(raw) {
                Some(ChannelTarget::ChatId(id)) => {
                    match functions::get_chat(id, self.client_id).await {
                        Ok(Chat::Chat(chat)) => Some((id, Some(chat))),
                        Err(e) => {
                            tracing::warn!(
                                "telegram client {} failed to load chat '{}': {}",
                                self.cfg.id,
                                raw,
                                e.message
                            );
                            Some((id, None))
                        }
                    }
                }
                Some(ChannelTarget::Username(username)) => {
                    match functions::search_public_chat(username.clone(), self.client_id).await {
                        Ok(Chat::Chat(chat)) => Some((chat.id, Some(chat))),
                        Err(e) => {
                            tracing::warn!(
                                "telegram client {} failed to resolve '{}' (username '{}'): {}",
                                self.cfg.id,
                                raw,
                                username,
                                e.message
                            );
                            None
                        }
                    }
                }
                None => {
                    tracing::warn!(
                        "telegram client {} ignoring invalid channel target '{}'",
                        self.cfg.id,
                        raw
                    );
                    None
                }
            };

            let Some((chat_id, chat_info)) = chat else {
                continue;
            };

            if let Ok(mut ids) = watched_chats.write() {
                ids.insert(chat_id);
            }
            if let Some(info) = chat_info
                && let Ok(mut s) = state.lock()
            {
                s.chat_titles.entry(chat_id).or_insert(info.title);
                s.chat_photos
                    .entry(chat_id)
                    .or_insert_with(|| chat_photo_id(&info.photo));
            }

            if let Err(e) = functions::open_chat(chat_id, self.client_id).await {
                tracing::warn!(
                    "telegram client {} failed to open chat {} ('{}'): {}",
                    self.cfg.id,
                    chat_id,
                    raw,
                    e.message
                );
            } else {
                tracing::info!(
                    "telegram client {} watching chat '{}' as chat_id {}",
                    self.cfg.id,
                    raw,
                    chat_id
                );
            }
        }
    }

    async fn resolve_users(
        &self,
        watched_users: &Arc<RwLock<HashSet<i64>>>,
        state: &Arc<Mutex<MonitorState>>,
    ) {
        for raw in &self.cfg.watch_user_ids {
            let user_id = match parse_channel_target(raw) {
                Some(ChannelTarget::ChatId(id)) => Some(id),
                Some(ChannelTarget::Username(username)) => {
                    match functions::search_public_chat(username.clone(), self.client_id).await {
                        Ok(Chat::Chat(chat)) => match chat.r#type {
                            ChatType::Private(p) => Some(p.user_id),
                            _ => {
                                tracing::warn!(
                                    "telegram client {} '{}' resolved to a non-user chat ({})",
                                    self.cfg.id,
                                    raw,
                                    chat.id
                                );
                                None
                            }
                        },
                        Err(e) => {
                            tracing::warn!(
                                "telegram client {} failed to resolve user '{}' (username '{}'): {}",
                                self.cfg.id,
                                raw,
                                username,
                                e.message
                            );
                            None
                        }
                    }
                }
                None => {
                    tracing::warn!(
                        "telegram client {} ignoring invalid user target '{}'",
                        self.cfg.id,
                        raw
                    );
                    None
                }
            };

            let Some(user_id) = user_id else {
                continue;
            };

            if let Ok(mut ids) = watched_users.write() {
                ids.insert(user_id);
            }

            // Seed initial user status/profile/bio so only subsequent changes fire webhooks.
            if let Ok(User::User(user)) = functions::get_user(user_id, self.client_id).await
                && let Ok(mut s) = state.lock()
            {
                let (key, _) = user_status_payload(user_id, &user.status);
                s.user_statuses.entry(user_id).or_insert(key);
                s.user_profiles
                    .entry(user_id)
                    .or_insert_with(|| user_snapshot(&user));
            }
            if let Ok(UserFullInfo::UserFullInfo(info)) =
                functions::get_user_full_info(user_id, self.client_id).await
                && let Ok(mut s) = state.lock()
            {
                let bio = info.bio.and_then(|b| non_empty(&b.text));
                s.user_profiles.entry(user_id).or_default().bio = bio;
            }

            tracing::info!(
                "telegram client {} watching user '{}' as user_id {}",
                self.cfg.id,
                raw,
                user_id
            );
        }
    }

    async fn send_tdlib_parameters(&self) -> anyhow::Result<()> {
        let db_dir = format!("data/td/{}/db", self.cfg.id);
        let files_dir = format!("data/td/{}/files", self.cfg.id);

        tokio::fs::create_dir_all(&db_dir).await?;
        tokio::fs::create_dir_all(&files_dir).await?;

        functions::set_tdlib_parameters(
            false,
            db_dir,
            files_dir,
            String::new(),
            true,
            true,
            true,
            false,
            self.cfg.api_id,
            self.cfg.api_hash.clone(),
            "en".to_string(),
            "Litehook Telegram Client".to_string(),
            String::new(),
            "1.0".to_string(),
            self.client_id,
        )
        .await
        .map_err(|e| anyhow::anyhow!("set_tdlib_parameters failed: {}", e.message))?;

        Ok(())
    }

    async fn prompt_input(&self, prompt: &str) -> Option<String> {
        let (ntf_tx, ntf_rx) = tokio::sync::oneshot::channel();
        self.tx
            .send(Event::InputRequest(prompt.to_string(), ntf_tx))
            .await
            .ok()?;
        ntf_rx.await.ok()
    }

    async fn handle_authorization_state(&mut self) -> anyhow::Result<()> {
        while let Some(state) = self.auth_rx.recv().await {
            match state {
                AuthorizationState::WaitPhoneNumber => {
                    tracing::info!("sending phone number");
                    loop {
                        match functions::set_authentication_phone_number(
                            self.cfg.phone_number.clone(),
                            None,
                            self.client_id,
                        )
                        .await
                        {
                            Ok(_) => break,
                            Err(e) => tracing::error!("phone error: {}", e.message),
                        }
                    }
                }
                AuthorizationState::WaitCode(info) => {
                    tracing::info!(
                        "code sent via {:?} to {}",
                        info.code_info.r#type,
                        info.code_info.phone_number
                    );
                    while let Some(code) = self.prompt_input("Enter Telegram code:").await {
                        match functions::check_authentication_code(code, self.client_id).await {
                            Ok(_) => break,
                            Err(e) => tracing::error!("code error: {}", e.message),
                        }
                    }
                }
                AuthorizationState::WaitPassword(_) => {
                    while let Some(pw) = self.prompt_input("Enter 2FA password:").await {
                        match functions::check_authentication_password(pw, self.client_id).await {
                            Ok(_) => break,
                            Err(e) => tracing::error!("2fa error: {}", e.message),
                        }
                    }
                }
                AuthorizationState::Ready => break,
                AuthorizationState::Closed => {
                    self.shutdown.cancel();
                    break;
                }
                _ => {}
            }
        }

        Ok(())
    }

    pub async fn stop(&mut self) -> anyhow::Result<()> {
        tracing::info!("stopping client {}", self.cfg.id);
        self.shutdown.cancel();
        functions::close(self.client_id)
            .await
            .map_err(|e| anyhow::anyhow!(e.message))?;
        Ok(())
    }
}

fn handle_update(update: Update, ctx: &DispatchContext) {
    match update {
        Update::NewMessage(u) => {
            if !ctx.event_enabled("messages") {
                return;
            }
            let msg = &u.message;
            let chat_match = ctx.is_watched_chat(msg.chat_id);
            let user_match = ctx.is_watched_sender(&msg.sender_id);
            if (!chat_match && !user_match) || (msg.is_outgoing && !msg.is_channel_post) {
                tracing::debug!(
                    "telegram client {} skipping message {} from chat {} (outgoing={}, channel_post={})",
                    ctx.label,
                    msg.id,
                    msg.chat_id,
                    msg.is_outgoing,
                    msg.is_channel_post
                );
                return;
            }
            tracing::info!(
                "telegram client {} forwarding message {} from chat {}",
                ctx.label,
                msg.id,
                msg.chat_id
            );
            ctx.send(Event::NewMessage(
                ctx.webhook_url.clone(),
                message_to_post(msg),
            ));
        }

        Update::MessageContent(u) => {
            if !ctx.event_enabled("edits") || !ctx.is_watched_chat(u.chat_id) {
                return;
            }
            let (text, media) = extract_message_content(&u.new_content);
            ctx.send_raw(json!({
                "type": "message_edited",
                "chat_id": u.chat_id.to_string(),
                "message_id": u.message_id.to_string(),
                "text": text,
                "media": media,
            }));
        }

        Update::DeleteMessages(u) => {
            if !ctx.event_enabled("deletes") || u.from_cache || !ctx.is_watched_chat(u.chat_id) {
                return;
            }
            let ids: Vec<String> = u.message_ids.iter().map(ToString::to_string).collect();
            ctx.send_raw(json!({
                "type": "message_deleted",
                "chat_id": u.chat_id.to_string(),
                "message_ids": ids,
                "is_permanent": u.is_permanent,
            }));
        }

        Update::UserStatus(u) => {
            if !ctx.event_enabled("status") || !ctx.is_watched_user(u.user_id) {
                return;
            }
            let (key, payload) = user_status_payload(u.user_id, &u.status);
            let changed = ctx
                .state
                .lock()
                .map(
                    |mut s| match s.user_statuses.insert(u.user_id, key.clone()) {
                        Some(prev) => prev != key,
                        None => false,
                    },
                )
                .unwrap_or(false);
            if changed {
                tracing::info!(
                    "telegram client {} user {} status -> {}",
                    ctx.label,
                    u.user_id,
                    key
                );
                ctx.send_raw(payload);
            }
        }

        Update::User(u) => {
            if !ctx.event_enabled("profile") || !ctx.is_watched_user(u.user.id) {
                return;
            }
            let next = user_snapshot(&u.user);
            let changes =
                ctx.state
                    .lock()
                    .ok()
                    .and_then(|mut s| match s.user_profiles.get_mut(&u.user.id) {
                        Some(prev) => {
                            let diff = diff_user_profile(prev, &next);
                            prev.first_name = next.first_name;
                            prev.last_name = next.last_name;
                            prev.usernames = next.usernames;
                            prev.profile_photo_id = next.profile_photo_id;
                            diff
                        }
                        None => {
                            s.user_profiles.insert(u.user.id, next);
                            None
                        }
                    });
            if let Some(changes) = changes {
                ctx.send_raw(json!({
                    "type": "user_profile",
                    "user_id": u.user.id.to_string(),
                    "changes": changes,
                }));
            }
        }

        Update::UserFullInfo(u) => {
            if !ctx.event_enabled("profile") || !ctx.is_watched_user(u.user_id) {
                return;
            }
            let new_bio = u.user_full_info.bio.and_then(|b| non_empty(&b.text));
            let change = ctx.state.lock().ok().and_then(|mut s| {
                let entry = s.user_profiles.entry(u.user_id).or_default();
                if entry.bio == new_bio {
                    return None;
                }
                let old_bio = std::mem::replace(&mut entry.bio, new_bio.clone());
                Some(json!({ "bio": { "old": old_bio, "new": new_bio } }))
            });
            if let Some(changes) = change {
                ctx.send_raw(json!({
                    "type": "user_profile",
                    "user_id": u.user_id.to_string(),
                    "changes": changes,
                }));
            }
        }

        Update::ChatAction(u) => {
            if !ctx.event_enabled("actions") || matches!(u.action, ChatAction::Cancel) {
                return;
            }
            if !ctx.is_watched_chat(u.chat_id) && !ctx.is_watched_sender(&u.sender_id) {
                return;
            }
            ctx.send_raw(json!({
                "type": "chat_action",
                "chat_id": u.chat_id.to_string(),
                "sender_id": format_sender(&u.sender_id),
                "action": serde_tag(&u.action),
            }));
        }

        Update::ChatTitle(u) => {
            if !ctx.event_enabled("chat") || !ctx.is_watched_chat(u.chat_id) {
                return;
            }
            let changed = ctx
                .state
                .lock()
                .map(
                    |mut s| match s.chat_titles.insert(u.chat_id, u.title.clone()) {
                        Some(prev) => prev != u.title,
                        None => false,
                    },
                )
                .unwrap_or(false);
            if changed {
                ctx.send_raw(json!({
                    "type": "chat_title",
                    "chat_id": u.chat_id.to_string(),
                    "title": u.title,
                }));
            }
        }

        Update::ChatPhoto(u) => {
            if !ctx.event_enabled("chat") || !ctx.is_watched_chat(u.chat_id) {
                return;
            }
            let new_photo = chat_photo_id(&u.photo);
            let changed = ctx
                .state
                .lock()
                .map(
                    |mut s| match s.chat_photos.insert(u.chat_id, new_photo.clone()) {
                        Some(prev) => prev != new_photo,
                        None => false,
                    },
                )
                .unwrap_or(false);
            if changed {
                ctx.send_raw(json!({
                    "type": "chat_photo",
                    "chat_id": u.chat_id.to_string(),
                    "photo_id": new_photo,
                }));
            }
        }

        _ => {}
    }
}

#[derive(Debug, PartialEq, Eq)]
enum ChannelTarget {
    ChatId(i64),
    Username(String),
}

fn parse_channel_target(raw: &str) -> Option<ChannelTarget> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(id) = trimmed.parse::<i64>() {
        return Some(ChannelTarget::ChatId(id));
    }

    let stripped = trimmed
        .strip_prefix("https://t.me/")
        .or_else(|| trimmed.strip_prefix("http://t.me/"))
        .or_else(|| trimmed.strip_prefix("t.me/"))
        .unwrap_or(trimmed);

    if let Some(rest) = stripped.strip_prefix("c/") {
        let id = rest.split(['/', '?']).next()?.parse::<i64>().ok()?;
        return (id > 0)
            .then(|| format!("-100{id}").parse::<i64>().ok())
            .flatten()
            .map(ChannelTarget::ChatId);
    }
    if stripped.starts_with('+') {
        return None;
    }

    let username = stripped
        .strip_prefix("s/")
        .unwrap_or(stripped)
        .trim_start_matches('@')
        .split(['?', '/'])
        .next()
        .unwrap_or("");

    (!username.is_empty()).then(|| ChannelTarget::Username(username.to_string()))
}

fn parse_numeric_ids(entries: &[String]) -> HashSet<i64> {
    entries
        .iter()
        .filter_map(|raw| match parse_channel_target(raw) {
            Some(ChannelTarget::ChatId(id)) => Some(id),
            _ => None,
        })
        .collect()
}

fn parse_enabled_events(entries: &[String]) -> HashSet<String> {
    if entries.is_empty() {
        DEFAULT_EVENTS.iter().map(|s| s.to_string()).collect()
    } else {
        entries.iter().map(|s| s.to_ascii_lowercase()).collect()
    }
}

fn user_snapshot(user: &types::User) -> UserSnapshot {
    UserSnapshot {
        first_name: user.first_name.clone(),
        last_name: user.last_name.clone(),
        usernames: user
            .usernames
            .as_ref()
            .map(|u| u.active_usernames.clone())
            .unwrap_or_default(),
        profile_photo_id: user.profile_photo.as_ref().map(|p| p.id),
        bio: None,
    }
}

fn diff_user_profile(prev: &UserSnapshot, next: &UserSnapshot) -> Option<Value> {
    let mut changes = serde_json::Map::new();
    if prev.first_name != next.first_name {
        changes.insert(
            "first_name".into(),
            json!({ "old": prev.first_name, "new": next.first_name }),
        );
    }
    if prev.last_name != next.last_name {
        changes.insert(
            "last_name".into(),
            json!({ "old": prev.last_name, "new": next.last_name }),
        );
    }
    if prev.usernames != next.usernames {
        changes.insert(
            "usernames".into(),
            json!({ "old": prev.usernames, "new": next.usernames }),
        );
    }
    if prev.profile_photo_id != next.profile_photo_id {
        changes.insert(
            "profile_photo_id".into(),
            json!({
                "old": prev.profile_photo_id.map(|id| id.to_string()),
                "new": next.profile_photo_id.map(|id| id.to_string()),
            }),
        );
    }
    (!changes.is_empty()).then_some(Value::Object(changes))
}

fn user_status_payload(user_id: i64, status: &UserStatus) -> (String, Value) {
    let uid = user_id.to_string();
    match status {
        UserStatus::Online(s) => (
            "online".into(),
            json!({ "type": "user_status", "user_id": uid, "status": "online", "expires": s.expires }),
        ),
        UserStatus::Offline(s) => (
            "offline".into(),
            json!({ "type": "user_status", "user_id": uid, "status": "offline", "was_online": s.was_online }),
        ),
        UserStatus::Recently(_) => (
            "recently".into(),
            json!({ "type": "user_status", "user_id": uid, "status": "recently" }),
        ),
        UserStatus::LastWeek(_) => (
            "last_week".into(),
            json!({ "type": "user_status", "user_id": uid, "status": "last_week" }),
        ),
        UserStatus::LastMonth(_) => (
            "last_month".into(),
            json!({ "type": "user_status", "user_id": uid, "status": "last_month" }),
        ),
        UserStatus::Empty => (
            "empty".into(),
            json!({ "type": "user_status", "user_id": uid, "status": "empty" }),
        ),
    }
}

fn chat_photo_id(photo: &Option<types::ChatPhotoInfo>) -> Option<String> {
    photo.as_ref().map(|p| p.big.id.to_string())
}

fn non_empty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

fn text_only(text: impl Into<String>) -> Content {
    (Some(text.into()), None)
}

fn with_media(text: Option<String>, media: Vec<String>) -> Content {
    (text, (!media.is_empty()).then_some(media))
}

fn with_label(label: &str, value: &str) -> String {
    if value.is_empty() {
        format!("[{label}]")
    } else {
        format!("[{label}] {value}")
    }
}

fn with_suffix(base: String, suffix: &str) -> String {
    if suffix.is_empty() {
        base
    } else {
        format!("{base} ({suffix})")
    }
}

fn format_list(header: String, items: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    let mut lines = vec![header];
    lines.extend(items.into_iter().map(|i| format!("- {}", i.as_ref())));
    lines.join("\n")
}

fn file_id(file: &types::File) -> Vec<String> {
    vec![file.id.to_string()]
}

fn photo_ids(sizes: &[types::PhotoSize]) -> Vec<String> {
    sizes.iter().map(|s| s.photo.id.to_string()).collect()
}

fn sticker_id(sticker: &Option<types::Sticker>) -> Vec<String> {
    sticker
        .as_ref()
        .map(|s| file_id(&s.sticker))
        .unwrap_or_default()
}

fn push_paid_media_ids(out: &mut Vec<String>, item: &PaidMedia) {
    match item {
        PaidMedia::Photo(p) => out.extend(photo_ids(&p.photo.sizes)),
        PaidMedia::Video(v) => {
            out.push(v.video.video.id.to_string());
            if let Some(cover) = &v.cover {
                out.extend(photo_ids(&cover.sizes));
            }
        }
        PaidMedia::Preview(_) | PaidMedia::Unsupported => {}
    }
}

fn format_sender(sender: &MessageSender) -> String {
    match sender {
        MessageSender::User(u) => u.user_id.to_string(),
        MessageSender::Chat(c) => c.chat_id.to_string(),
    }
}

fn serde_tag(value: &impl Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.get("@type").and_then(|t| t.as_str()).map(str::to_string))
        .unwrap_or_else(|| "unknown".to_string())
}

fn message_to_post(msg: &types::Message) -> Post {
    let (text, media) = extract_message_content(&msg.content);
    Post {
        id: msg.chat_id.to_string(),
        author: Some(format_sender(&msg.sender_id)),
        text,
        media,
        ..Default::default()
    }
}

fn extract_message_content(content: &MessageContent) -> Content {
    use MessageContent::*;
    match content {
        // Core text & media messages
        MessageText(m) => text_only(m.text.text.clone()),
        MessageAnimation(m) => {
            with_media(non_empty(&m.caption.text), file_id(&m.animation.animation))
        }
        MessageAudio(m) => {
            let text = non_empty(&m.caption.text).or_else(|| {
                let a = &m.audio;
                let track = [a.performer.as_str(), a.title.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" - ");
                non_empty(&track)
                    .or_else(|| non_empty(&a.file_name))
                    .map(|s| format!("[Audio] {s}"))
            });
            with_media(text, file_id(&m.audio.audio))
        }
        MessageDocument(m) => with_media(
            non_empty(&m.caption.text)
                .or_else(|| non_empty(&m.document.file_name).map(|f| format!("[Document] {f}"))),
            file_id(&m.document.document),
        ),
        MessagePaidMedia(m) => {
            let mut media = Vec::new();
            for item in &m.media {
                push_paid_media_ids(&mut media, item);
            }
            with_media(non_empty(&m.caption.text), media)
        }
        MessagePhoto(m) => with_media(non_empty(&m.caption.text), photo_ids(&m.photo.sizes)),
        MessageSticker(m) => with_media(non_empty(&m.sticker.emoji), file_id(&m.sticker.sticker)),
        MessageVideo(m) => with_media(non_empty(&m.caption.text), file_id(&m.video.video)),
        MessageVideoNote(m) => with_media(None, file_id(&m.video_note.video)),
        MessageVoiceNote(m) => with_media(non_empty(&m.caption.text), file_id(&m.voice_note.voice)),

        // Structured content
        MessageLocation(m) => {
            let live = if m.live_period > 0 {
                format!(" (live {}s)", m.live_period)
            } else {
                String::new()
            };
            text_only(format!(
                "[Location] {}, {}{live}",
                m.location.latitude, m.location.longitude
            ))
        }
        MessageVenue(m) => {
            let addr = if m.venue.address.is_empty() {
                String::new()
            } else {
                format!(" - {}", m.venue.address)
            };
            text_only(format!(
                "[Venue] {}{addr} ({}, {})",
                m.venue.title, m.venue.location.latitude, m.venue.location.longitude
            ))
        }
        MessageContact(m) => {
            let full = format!("{} {}", m.contact.first_name, m.contact.last_name);
            let name = full.trim();
            text_only(if name.is_empty() {
                with_label("Contact", &m.contact.phone_number)
            } else {
                with_suffix(format!("[Contact] {name}"), &m.contact.phone_number)
            })
        }
        MessageAnimatedEmoji(m) => {
            with_media(non_empty(&m.emoji), sticker_id(&m.animated_emoji.sticker))
        }
        MessageDice(m) => text_only(format!("[Dice] {} ({})", m.emoji, m.value)),
        MessageGame(m) => {
            let mut parts = vec![format!("[Game] {}", m.game.title)];
            parts.extend(non_empty(&m.game.description));
            parts.extend(non_empty(&m.game.text.text));
            let mut media = photo_ids(&m.game.photo.sizes);
            if let Some(a) = &m.game.animation {
                media.push(a.animation.id.to_string());
            }
            with_media(Some(parts.join("\n")), media)
        }
        MessagePoll(m) => text_only(format_list(
            format!("[Poll] {}", m.poll.question.text),
            m.poll.options.iter().map(|o| &o.text.text),
        )),
        MessageStory(m) => text_only(format!(
            "[Story] chat_id={}, story_id={}",
            m.story_poster_chat_id, m.story_id
        )),
        MessageChecklist(m) => text_only(format_list(
            format!("[Checklist] {}", m.list.title.text),
            m.list.tasks.iter().map(|t| &t.text.text),
        )),
        MessageInvoice(m) => {
            let mut parts = vec![format!(
                "[Invoice] {} ({} {})",
                m.product_info.title, m.total_amount, m.currency
            )];
            parts.extend(non_empty(&m.product_info.description.text));
            if let Some(c) = &m.paid_media_caption {
                parts.extend(non_empty(&c.text));
            }
            let mut media = m
                .product_info
                .photo
                .as_ref()
                .map(|p| photo_ids(&p.sizes))
                .unwrap_or_default();
            if let Some(pm) = &m.paid_media {
                push_paid_media_ids(&mut media, pm);
            }
            with_media(Some(parts.join("\n")), media)
        }

        // Notable chat events
        MessageBasicGroupChatCreate(m) => text_only(format!("[Basic group created] {}", m.title)),
        MessageSupergroupChatCreate(m) => text_only(format!("[Supergroup created] {}", m.title)),
        MessageChatChangeTitle(m) => text_only(format!("[Chat title changed] {}", m.title)),
        MessageChatChangePhoto(m) => with_media(
            Some("[Chat photo changed]".into()),
            photo_ids(&m.photo.sizes),
        ),
        MessageChatSetBackground(m) => {
            let bg = &m.background.background;
            let media = bg
                .document
                .as_ref()
                .map(|d| file_id(&d.document))
                .unwrap_or_default();
            with_media(Some(with_label("Chat background changed", &bg.name)), media)
        }
        MessageChatSetTheme(m) => text_only(match &m.theme {
            Some(ChatTheme::Emoji(e)) => format!("[Chat theme changed] {}", e.name),
            Some(ChatTheme::Gift(g)) => format!("[Chat theme changed] {}", g.gift_theme.gift.title),
            None => "[Chat theme reset]".to_string(),
        }),
        MessageForumTopicCreated(m) => text_only(format!("[Forum topic created] {}", m.name)),
        MessageForumTopicEdited(m) => text_only(with_label("Forum topic edited", &m.name)),
        MessagePinMessage(m) => text_only(format!("[Message pinned] message_id={}", m.message_id)),
        MessageCustomServiceAction(m) => text_only(m.text.clone()),

        // Generic fallback for all remaining service/gift/payment/bot messages
        other => text_only(format!("[{}]", serde_tag(other))),
    }
}
