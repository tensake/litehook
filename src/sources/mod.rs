use std::future::Future;

use rand::prelude::IndexedRandom;
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::FromRow;
use tokio::sync::mpsc;
use tokio::time::{Duration, sleep};
use tokio_util::sync::CancellationToken;

use crate::config;
use crate::events::Event;
use crate::model::{Page, WebhookEnvelope, WebhookEvent, WebhookSource};

pub mod registry;
pub mod telegram;

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct SourceConfig {
    pub id: String,
    pub kind: String,
    pub raw: serde_json::Value,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceInfo {
    pub id: String,
    pub kind: String,
    pub raw: serde_json::Value,
    pub enabled: bool,
    pub active: bool,
}

impl From<SourceConfig> for SourceInfo {
    fn from(cfg: SourceConfig) -> Self {
        Self {
            id: cfg.id,
            kind: cfg.kind,
            raw: cfg.raw,
            enabled: cfg.enabled,
            active: false,
        }
    }
}

/// Source trait
#[async_trait::async_trait]
pub trait Source: Send + Sync {
    /// Get the id of the source
    fn id(&self) -> &str;

    /// Run the source
    async fn run(&self) -> anyhow::Result<()>;

    /// Stop the source
    async fn stop(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Shared context passed to sources for emitting standardized webhook events.
#[derive(Clone, Debug)]
pub struct SourceContext {
    source: WebhookSource,
    webhook_url: String,
    tx: mpsc::Sender<Event>,
}

impl SourceContext {
    pub fn new(
        id: impl Into<String>,
        kind: impl Into<String>,
        platform: impl Into<String>,
        webhook_url: impl Into<String>,
        tx: mpsc::Sender<Event>,
    ) -> Self {
        Self {
            source: WebhookSource {
                id: id.into(),
                kind: kind.into(),
                platform: platform.into(),
            },
            webhook_url: webhook_url.into(),
            tx,
        }
    }

    pub fn id(&self) -> &str {
        &self.source.id
    }

    /// Emit a single standardized webhook event asynchronously.
    pub async fn emit(&self, event: WebhookEvent) -> anyhow::Result<()> {
        let envelope = WebhookEnvelope::new(self.source.clone(), event);
        self.tx
            .send(Event::Webhook {
                webhook_url: self.webhook_url.clone(),
                envelope: Box::new(envelope),
            })
            .await?;
        Ok(())
    }

    /// Emit a scraped page so the event handler persists new posts and sends
    /// one `message.created` webhook per new post.
    pub async fn emit_page(&self, page: Page) -> anyhow::Result<()> {
        self.tx
            .send(Event::NewPosts {
                source: self.source.clone(),
                page: Box::new(page),
                webhook_url: self.webhook_url.clone(),
            })
            .await?;
        Ok(())
    }
}

/// Run a periodic polling loop with exponential backoff on errors and cancellation support.
pub async fn run_poll_loop<F, Fut>(
    id: &str,
    shutdown: &CancellationToken,
    interval_secs: u32,
    mut poll_fn: F,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = anyhow::Result<()>>,
{
    let interval = interval_secs.max(1);
    let mut failures: u32 = 0;

    loop {
        match poll_fn().await {
            Ok(()) => {
                if failures > 0 {
                    tracing::info!("listener {id} recovered after {failures} consecutive failures");
                }
                failures = 0;
            }
            Err(e) => {
                failures += 1;
                if failures == 1 {
                    tracing::warn!("poll failed for {id}: {e}");
                }
            }
        }

        let delay = if failures == 0 {
            interval
        } else {
            2u32.saturating_pow(failures.min(10)).min(interval).max(1)
        };

        tokio::select! {
            _ = shutdown.cancelled() => return,
            _ = sleep(Duration::from_secs(delay.into())) => {}
        }
    }
}

/// Fetch SOCKS5 proxy list, and create proxy config
async fn get_proxy(proxy_list_url: &str) -> anyhow::Result<String> {
    let res = reqwest::Client::new()
        .get(proxy_list_url)
        .send()
        .await?
        .text()
        .await?;
    let mut rng = rand::rng();
    let proxy_addr: Vec<&str> = res
        .lines()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let proxy_addr = proxy_addr
        .choose(&mut rng)
        .ok_or_else(|| anyhow::anyhow!("failed to fetch proxy"))?;
    Ok(proxy_addr.to_string())
}

/// Create web client
pub async fn create_client() -> anyhow::Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .timeout(tokio::time::Duration::from_secs(30))
        .user_agent(format!(
            "{}/{}",
            env!("CARGO_PKG_NAME"),
            env!("CARGO_PKG_VERSION")
        ));

    // Configure proxy
    if let Some(url) = &config::get_env().proxy_list_url {
        let addr = get_proxy(url).await?;
        tracing::info!("using proxy address {}", addr);
        builder = builder.proxy(reqwest::Proxy::all(format!("socks5h://{}", addr))?);
    };

    Ok(builder.build()?)
}

/// Helper for fetching URL
pub async fn fetch_url(client: &reqwest::Client, url: &str) -> anyhow::Result<String> {
    Ok(client.get(url).send().await?.text().await?)
}

/// Helper for deserializing items separated by commas.
pub fn deserialize_items<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(String::deserialize(deserializer)?
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect())
}
