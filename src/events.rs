use reqwest::Client;
use tokio::sync::mpsc;
use tokio::time::{Duration, sleep};
use tokio_util::sync::CancellationToken;

use super::config;
use crate::db::Db;
use crate::model::{MessageCreatedData, Page, WebhookEnvelope, WebhookEvent, WebhookSource};

const MAX_WEBHOOK_RETRIES: u64 = 5;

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
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("failed to build webhook client");
        Self {
            rx,
            db,
            client,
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

    async fn send_webhook(
        &self,
        url: &str,
        envelope: &WebhookEnvelope,
    ) -> anyhow::Result<reqwest::Response> {
        let secret = config::get_env().webhook_secret.clone().unwrap_or_default();

        let res = self
            .client
            .post(url)
            .header("x-secret", secret)
            .header("x-event", envelope.payload.event_name())
            .header("x-delivery-id", &envelope.id)
            .json(envelope)
            .send()
            .await?;

        if !res.status().is_success() {
            return Err(anyhow::anyhow!(res.status().to_string()));
        }

        Ok(res)
    }

    async fn send_webhook_retry(
        &self,
        url: &str,
        envelope: &WebhookEnvelope,
        max_retries: u64,
    ) -> anyhow::Result<reqwest::Response> {
        for att in 1..=max_retries {
            match self.send_webhook(url, envelope).await {
                Ok(res) => return Ok(res),
                Err(e) if att < max_retries => {
                    let delay = 1u64 << (att - 1);
                    tracing::warn!(
                        "webhook {} ({}) failed ({}/{}): {e}, retrying in {}s",
                        envelope.payload.event_name(),
                        envelope.id,
                        att,
                        max_retries,
                        delay
                    );
                    sleep(Duration::from_secs(delay)).await;
                }
                Err(e) => {
                    tracing::error!(
                        "webhook {} ({}) failed after {} attempts: {e}",
                        envelope.payload.event_name(),
                        envelope.id,
                        max_retries
                    );
                    return Err(e);
                }
            }
        }

        Err(anyhow::anyhow!("webhook failed"))
    }
}
