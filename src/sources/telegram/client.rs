//! This code is based on this example from tgt:
//! https://github.com/FedericoBruzzone/tgt/blob/main/examples/telegram.rs

use std::collections::HashSet;
use std::sync::{Arc, RwLock};

use tdlib_rs::{
    enums::{
        AuthorizationState, Chat, ChatTheme, MessageContent, MessageSender, PaidMedia, Update,
    },
    functions, types,
};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio_util::sync::CancellationToken;

use super::TelegramClientConfig;
use crate::{events::Event, model::Post};

type Content = (Option<String>, Option<Vec<String>>);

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
        let client_label = self.cfg.id.clone();
        let tx = self.tx.clone();
        let webhook_url = self.cfg.webhook_url.clone();
        let resolved_chats = Arc::new(RwLock::new(
            self.cfg
                .channel_ids
                .iter()
                .filter_map(|raw| match parse_channel_target(raw) {
                    Some(ChannelTarget::ChatId(id)) => Some(id),
                    _ => None,
                })
                .collect(),
        ));
        let watched_chats = Arc::clone(&resolved_chats);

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
                        Update::NewMessage(u) => {
                            let msg = &u.message;
                            let is_watched = watched_chats
                                .read()
                                .map(|ids| should_process_message(msg, &ids))
                                .unwrap_or(false);

                            if !is_watched {
                                tracing::debug!(
                                    "telegram client {} skipping message {} from chat {} (outgoing={}, channel_post={})",
                                    client_label,
                                    msg.id,
                                    msg.chat_id,
                                    msg.is_outgoing,
                                    msg.is_channel_post
                                );
                                continue;
                            }

                            tracing::info!(
                                "telegram client {} forwarding message {} from chat {}",
                                client_label,
                                msg.id,
                                msg.chat_id
                            );

                            let post = message_to_post(msg);
                            if let Err(e) =
                                tx.blocking_send(Event::NewMessage(webhook_url.clone(), post))
                            {
                                tracing::error!(
                                    "telegram client {} failed to send event: {}",
                                    client_label,
                                    e
                                );
                            }
                        }
                        _ => {}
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
        self.resolve_and_open_channels(&resolved_chats).await;
        Ok(())
    }

    async fn resolve_and_open_channels(&self, resolved_chats: &Arc<RwLock<HashSet<i64>>>) {
        for raw in &self.cfg.channel_ids {
            let chat_id = match parse_channel_target(raw) {
                Some(ChannelTarget::ChatId(id)) => {
                    if let Err(e) = functions::get_chat(id, self.client_id).await {
                        tracing::warn!(
                            "telegram client {} failed to load chat '{}': {}",
                            self.cfg.id,
                            raw,
                            e.message
                        );
                    }
                    Some(id)
                }
                Some(ChannelTarget::Username(username)) => {
                    match functions::search_public_chat(username.clone(), self.client_id).await {
                        Ok(Chat::Chat(chat)) => Some(chat.id),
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

            let Some(chat_id) = chat_id else {
                continue;
            };

            if let Ok(mut ids) = resolved_chats.write() {
                ids.insert(chat_id);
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
                    "telegram client {} watching '{}' as chat_id {}",
                    self.cfg.id,
                    raw,
                    chat_id
                );
            }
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

    if stripped.starts_with("c/") || stripped.starts_with('+') {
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

fn should_process_message(msg: &types::Message, resolved_chat_ids: &HashSet<i64>) -> bool {
    resolved_chat_ids.contains(&msg.chat_id) && !(msg.is_outgoing && !msg.is_channel_post)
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

fn generic_content(content: &MessageContent) -> Content {
    let tag = serde_json::to_value(content)
        .ok()
        .and_then(|v| v.get("@type").and_then(|t| t.as_str()).map(str::to_string))
        .unwrap_or_else(|| "unknown".to_string());
    text_only(format!("[{tag}]"))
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
        other => generic_content(other),
    }
}
