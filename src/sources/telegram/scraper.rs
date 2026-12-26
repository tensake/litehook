use anyhow::anyhow;
use tokio::sync::{RwLock, mpsc};
use tokio_util::sync::CancellationToken;

use crate::events::Event;
use crate::sources::{SourceContext, create_client, fetch_url, run_poll_loop};

use super::{KIND_SCRAPER, TelegramScraperConfig, parser};

pub struct TelegramScraper {
    pub cfg: TelegramScraperConfig,

    ctx: SourceContext,
    client: RwLock<reqwest::Client>,
    shutdown: CancellationToken,
}

impl TelegramScraper {
    pub async fn new(cfg: TelegramScraperConfig, tx: mpsc::Sender<Event>) -> anyhow::Result<Self> {
        tracing::info!("initializing listener {}", cfg.id);
        let client = create_client().await?;
        let ctx = SourceContext::new(
            cfg.id.clone(),
            KIND_SCRAPER,
            "telegram",
            cfg.webhook_url.clone(),
            tx,
        );
        Ok(Self {
            cfg,
            ctx,
            client: RwLock::new(client),
            shutdown: CancellationToken::new(),
        })
    }

    pub async fn run(&self) -> anyhow::Result<()> {
        let interval: u32 = self.cfg.poll_interval.try_into().unwrap_or(600);

        run_poll_loop(self.ctx.id(), &self.shutdown, interval, || async {
            let res = self.poll(&self.cfg.channel_url).await;
            if res.is_err() {
                // Refresh HTTP client (and rotate proxy if configured) before retrying.
                match create_client().await {
                    Ok(client) => *self.client.write().await = client,
                    Err(e) => tracing::warn!("failed to refresh client: {e}"),
                }
            }
            res
        })
        .await;

        self.stop().await?;
        Ok(())
    }

    pub async fn stop(&self) -> anyhow::Result<()> {
        tracing::info!("stopping listener with id {}", self.ctx.id());
        self.shutdown.cancel();
        Ok(())
    }

    /// Poll URL, parse channel info and posts, and emit through [SourceContext].
    async fn poll(&self, url: &str) -> anyhow::Result<()> {
        let client = self.client.read().await;
        let html = fetch_url(&client, url).await?;
        let page = match parser::parse_page(&html)? {
            Some(p) => p,
            None => return Err(anyhow!("invalid channel: {}", url)),
        };

        self.ctx.emit_page(page).await?;
        Ok(())
    }
}
