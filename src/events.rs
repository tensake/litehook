use reqwest::Client;
use tokio::sync::mpsc;
use tokio::time::{Duration, sleep};
use tokio_util::sync::CancellationToken;

use super::config;
use crate::db::Db;
use crate::model::{
    MessageCreatedData, Page, WebhookEnvelope, WebhookEvent, WebhookRun, WebhookSource,
    now_iso8601_utc,
};

const MAX_WEBHOOK_RETRIES: u64 = 5;

/// Outcome of a single HTTP webhook delivery attempt.
pub struct DeliveryAttempt {
    pub success: bool,
    pub status_code: Option<i64>,
    pub error: Option<String>,
}

/// Build an HTTP client configured for outbound webhook delivery.
pub fn build_webhook_client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .expect("failed to build webhook client")
}

/// Send a single webhook HTTP POST request and capture the outcome.
pub async fn send_webhook_once(
    client: &Client,
    url: &str,
    secret: &str,
    event_name: &str,
    delivery_id: &str,
    payload: &serde_json::Value,
) -> DeliveryAttempt {
    let res = match client
        .post(url)
        .header("x-secret", secret)
        .header("x-event", event_name)
        .header("x-delivery-id", delivery_id)
        .json(payload)
        .send()
        .await
    {
        Ok(res) => res,
        Err(e) => {
            return DeliveryAttempt {
                success: false,
                status_code: None,
                error: Some(e.to_string()),
            };
        }
    };

    let status = res.status();
    if status.is_success() {
        DeliveryAttempt {
            success: true,
            status_code: Some(i64::from(status.as_u16())),
            error: None,
        }
    } else {
        DeliveryAttempt {
            success: false,
            status_code: Some(i64::from(status.as_u16())),
            error: Some(status.to_string()),
        }
    }
}

/// Replay a previously recorded [WebhookRun] once and persist the new run in the database.
///
/// Uses `override_url` when provided (for example, when the source's webhook URL was updated),
/// otherwise falls back to the URL stored on `original`.
pub async fn replay_webhook_run(
    client: &Client,
    db: &Db,
    original: &WebhookRun,
    override_url: Option<&str>,
) -> anyhow::Result<WebhookRun> {
    let secret = config::get_env().webhook_secret.clone().unwrap_or_default();
    let webhook_url = override_url.unwrap_or(&original.webhook_url);
    let attempt = send_webhook_once(
        client,
        webhook_url,
        &secret,
        &original.event,
        &original.delivery_id,
        &original.payload,
    )
    .await;

    let run = WebhookRun {
        id: uuid::Uuid::new_v4().to_string(),
        webhook_url: webhook_url.to_string(),
        success: attempt.success,
        status_code: attempt.status_code,
        error: attempt.error,
        attempts: 1,
        created_at: now_iso8601_utc(),
        replay_of: Some(original.id.clone()),
        ..original.clone()
    };

    db.insert_webhook_run(&run).await?;
    Ok(run)
}

/// Event type
#[derive(Debug)]
pub enum Event {
    NewPosts {
        source: WebhookSource,
        page: Box<Page>,
        webhook_url: String,
    },
    Webhook {
        webhook_url: String,
        envelope: Box<WebhookEnvelope>,
    },
}

pub struct EventHandler {
    rx: mpsc::Receiver<Event>,
    db: Db,
    client: Client,
    shutdown: CancellationToken,
}

impl EventHandler {
    pub fn new(rx: mpsc::Receiver<Event>, db: Db, shutdown: CancellationToken) -> Self {
        Self {
            rx,
            db,
            client: build_webhook_client(),
            shutdown,
        }
    }

    pub async fn run(mut self) {
        loop {
            tokio::select! {
                _ = self.shutdown.cancelled() => {
                    self.rx.close();
                    return;
                }
                Some(event) = self.rx.recv() => {
                    if let Err(e) = self.handle_event(event).await {
                        tracing::error!("error while handling event: {e}");
                    }
                }
            }
        }
    }

    pub async fn handle_event(&mut self, event: Event) -> anyhow::Result<()> {
        match event {
            Event::NewPosts {
                source,
                page,
                webhook_url,
            } => self.handle_new_posts(&source, &page, &webhook_url).await?,
            Event::Webhook {
                webhook_url,
                envelope,
            } => {
                self.send_webhook_retry(&webhook_url, &envelope, MAX_WEBHOOK_RETRIES)
                    .await?;
            }
        }

        Ok(())
    }

    pub async fn handle_new_posts(
        &self,
        source: &WebhookSource,
        page: &Page,
        webhook_url: &str,
    ) -> anyhow::Result<()> {
        let mut new_posts = Vec::new();

        // Filter and persist new posts before delivering webhooks
        for post in &page.posts {
            if self.db.get_posts(&post.id).await?.is_none() {
                tracing::info!("new post: {}", post.id);
                self.db.insert_post(post).await?;
                new_posts.push(post.clone());
            }
        }

        // Send one standardized message.created webhook per new post
        for post in &new_posts {
            let envelope = WebhookEnvelope::new(
                source.clone(),
                WebhookEvent::MessageCreated(MessageCreatedData::from_scraped_post(
                    post,
                    &page.channel,
                )),
            );
            if let Err(e) = self
                .send_webhook_retry(webhook_url, &envelope, MAX_WEBHOOK_RETRIES)
                .await
            {
                tracing::error!("failed to deliver webhook for post {}: {e}", post.id);
            }
        }

        Ok(())
    }

    async fn send_webhook_retry(
        &self,
        url: &str,
        envelope: &WebhookEnvelope,
        max_retries: u64,
    ) -> anyhow::Result<()> {
        let payload = serde_json::to_value(envelope)?;
        let secret = config::get_env().webhook_secret.clone().unwrap_or_default();
        let event_name = envelope.payload.event_name();
        let max_retries = max_retries.max(1);

        let mut last_attempt = DeliveryAttempt {
            success: false,
            status_code: None,
            error: Some("webhook failed".to_string()),
        };
        let mut attempts_made = 0i64;

        for att in 1..=max_retries {
            attempts_made = att as i64;
            let attempt = send_webhook_once(
                &self.client,
                url,
                &secret,
                event_name,
                &envelope.id,
                &payload,
            )
            .await;

            if attempt.success {
                last_attempt = attempt;
                break;
            }

            let err_msg = attempt.error.as_deref().unwrap_or("unknown error");
            if att < max_retries {
                let delay = 1u64 << (att - 1);
                tracing::warn!(
                    "webhook {} ({}) failed ({}/{}): {}, retrying in {}s",
                    event_name,
                    envelope.id,
                    att,
                    max_retries,
                    err_msg,
                    delay
                );
                last_attempt = attempt;
                sleep(Duration::from_secs(delay)).await;
            } else {
                tracing::error!(
                    "webhook {} ({}) failed after {} attempts: {}",
                    event_name,
                    envelope.id,
                    max_retries,
                    err_msg
                );
                last_attempt = attempt;
            }
        }

        let run = WebhookRun {
            id: uuid::Uuid::new_v4().to_string(),
            delivery_id: envelope.id.clone(),
            source_id: envelope.source.id.clone(),
            source_kind: envelope.source.kind.clone(),
            platform: envelope.source.platform.clone(),
            event: event_name.to_string(),
            webhook_url: url.to_string(),
            payload,
            success: last_attempt.success,
            status_code: last_attempt.status_code,
            error: last_attempt.error.clone(),
            attempts: attempts_made,
            created_at: now_iso8601_utc(),
            replay_of: None,
        };

        if let Err(e) = self.db.insert_webhook_run(&run).await {
            tracing::error!("failed to save webhook run {}: {e}", run.id);
        }

        if run.success {
            Ok(())
        } else {
            Err(anyhow::anyhow!(
                "{}",
                last_attempt
                    .error
                    .unwrap_or_else(|| "webhook failed".to_string())
            ))
        }
    }
}
