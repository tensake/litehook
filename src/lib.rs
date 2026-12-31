use std::{collections::HashMap, sync::Arc};
use tokio::sync::{Mutex, mpsc};
use tokio_util::sync::CancellationToken;

use config::EnvConfig;
use events::{Event, EventHandler};

use crate::sources::registry;
use crate::sources::telegram::{AuthStepResponse, StartAuthRequest, hub};
use crate::sources::{Source, SourceConfig, SourceInfo};

pub mod api;
pub mod config;
pub mod db;
pub mod events;
pub mod model;
pub mod sources;

/// Core server state for the server.
pub struct Server {
    pub shutdown: CancellationToken,

    sources: Mutex<HashMap<String, Arc<Box<dyn Source + Send>>>>,
    db: db::Db,
    webhook_client: reqwest::Client,

    cmd_tx: mpsc::Sender<SourceCmd>,
    cmd_rx: Mutex<Option<mpsc::Receiver<SourceCmd>>>,
    event_tx: mpsc::Sender<Event>,
    event_rx: Mutex<Option<mpsc::Receiver<Event>>>,
}

/// Commands for the [Server] to manage sources
pub enum SourceCmd {
    Add(SourceConfig),
    Remove(String),
}

impl Server {
    /// Create a new instance of [Server].
    pub async fn new() -> anyhow::Result<Self> {
        tracing::info!("initializing");
        let env = EnvConfig::from_dotenv()?;
        let (cmd_tx, cmd_rx) = mpsc::channel(100);
        env.validate()?;
        let (event_tx, event_rx) = mpsc::channel(100);

        let db = db::Db::new(&env.db_path).await?;
        hub::init_db(db.clone());
        config::init_env(env);

        Ok(Self {
            shutdown: CancellationToken::new(),
            sources: Mutex::new(HashMap::new()),
            db,
            webhook_client: events::build_webhook_client(),
            cmd_tx,
            cmd_rx: Mutex::new(Some(cmd_rx)),
            event_tx,
            event_rx: Mutex::new(Some(event_rx)),
        })
    }

    /// Run [Server]
    pub async fn run(self: Arc<Self>) -> anyhow::Result<()> {
        // Start event handler
        let event_rx = self
            .event_rx
            .lock()
            .await
            .take()
            .expect("event receiver already taken");
        let event_handler = EventHandler::new(event_rx, self.db.clone(), self.shutdown.clone());
        tokio::spawn(async move { event_handler.run().await });

        // Load enabled sources from db
        for cfg in self.db.get_all_sources().await? {
            if cfg.enabled {
                self.spawn_source(&cfg).await;
            }
        }

        // Command loop
        let mut cmd_rx = self
            .cmd_rx
            .lock()
            .await
            .take()
            .expect("cmd receiver already taken");

        loop {
            tokio::select! {
                _ = self.shutdown.cancelled() => {
                    self.stop_all().await;
                    break;
                }
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(SourceCmd::Add(cfg)) => self.spawn_source(&cfg).await,
                        Some(SourceCmd::Remove(id)) => self.shutdown_source(&id).await,
                        None => self.shutdown.cancel(),
                    }
                }
            }
        }

        Ok(())
    }

    /// Send a command to create a [Source].
    pub async fn add_source(&self, cfg: &SourceConfig) -> anyhow::Result<()> {
        self.db.insert_source(cfg).await?;
        if cfg.enabled {
            self.cmd_tx.send(SourceCmd::Add(cfg.clone())).await?;
        }

        Ok(())
    }

    /// Send a command to remove a [Source].
    pub async fn remove_source(&self, id: &str) -> anyhow::Result<()> {
        self.cmd_tx.send(SourceCmd::Remove(id.to_string())).await?;

        // Remove from db
        if let Err(e) = self.db.delete_source(id).await {
            tracing::error!("failed to delete source from the db {id}: {e}");
        }

        Ok(())
    }

    /// Update [Source] with a new [SourceConfig] and [EnvConfig].
    pub async fn update_source(&self, cfg: &SourceConfig) -> anyhow::Result<()> {
        if self.db.get_source(&cfg.id).await?.is_none() {
            anyhow::bail!("source not found");
        }

        if self.check_source_running(&cfg.id).await {
            self.shutdown_source(&cfg.id).await;
        }
        self.db.insert_source(cfg).await?;
        if cfg.enabled {
            self.spawn_source(cfg).await;
        }

        Ok(())
    }

    /// Enable or disable an existing [Source] and start/stop it immediately.
    pub async fn set_source_enabled(&self, id: &str, enabled: bool) -> anyhow::Result<()> {
        let mut cfg = self
            .db
            .get_source(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("source not found"))?;

        cfg.enabled = enabled;
        self.db.set_source_enabled(id, enabled).await?;

        if enabled {
            if !self.check_source_running(id).await {
                self.spawn_source(&cfg).await;
            }
        } else if self.check_source_running(id).await {
            self.shutdown_source(id).await;
        }

        Ok(())
    }

    pub async fn get_all_accounts(&self) -> anyhow::Result<Vec<model::AccountInfo>> {
        Ok(self
            .db
            .get_all_accounts()
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    pub async fn start_account_auth(
        &self,
        req: StartAuthRequest,
    ) -> anyhow::Result<AuthStepResponse> {
        hub::start_auth(&self.db, req).await
    }

    pub async fn submit_account_code(
        &self,
        session_id: &str,
        code: String,
    ) -> anyhow::Result<AuthStepResponse> {
        hub::submit_code(&self.db, session_id, code).await
    }

    pub async fn submit_account_password(
        &self,
        session_id: &str,
        password: String,
    ) -> anyhow::Result<AuthStepResponse> {
        hub::submit_password(&self.db, session_id, password).await
    }

    pub async fn cancel_account_auth(&self, session_id: &str) {
        hub::cancel_auth(session_id).await;
    }

    pub async fn remove_account(&self, id: &str) -> anyhow::Result<()> {
        hub::remove_account(&self.db, id).await
    }

    /// Get all source types from registry
    pub async fn get_source_types(&self) -> anyhow::Result<Vec<serde_json::Value>> {
        Ok(inventory::iter::<registry::SourceRegistration>()
            .map(|r| {
                serde_json::json!({
                    "kind": r.kind,
                    "name": r.name,
                    "fields": (r.fields)(),
                })
            })
            .collect())
    }

    /// Check if the [Source] is running.
    pub async fn check_source_running(&self, id: &str) -> bool {
        let sources = self.sources.lock().await;
        sources.contains_key(id)
    }

    /// Get a [Source] by id from the database
    pub async fn get_source(&self, id: &str) -> anyhow::Result<Option<SourceInfo>> {
        let mut res: SourceInfo = match self.db.get_source(id).await? {
            Some(r) => r.into(),
            None => return Ok(None),
        };

        res.active = self.check_source_running(id).await;
        Ok(Some(res))
    }

    /// Get all [Source]s from the database.
    pub async fn get_all_sources(&self) -> anyhow::Result<Vec<SourceInfo>> {
        let running = self.sources.lock().await;

        let sources = self
            .db
            .get_all_sources()
            .await?
            .into_iter()
            .map(|cfg| {
                let active = running.contains_key(&cfg.id);
                let mut info = SourceInfo::from(cfg);
                info.active = active;
                info
            })
            .collect();

        Ok(sources)
    }

    /// Get the health of the [Server].
    pub async fn health(&self) -> anyhow::Result<model::Health> {
        let sources = self.sources.lock().await;
        Ok(model::Health {
            ok: true,
            sources: sources.len(),
        })
    }

    /// List recorded webhook delivery runs with recent first.
    pub async fn list_webhook_runs(
        &self,
        source_id: Option<&str>,
        event: Option<&str>,
        success: Option<bool>,
        limit: i64,
        offset: i64,
    ) -> anyhow::Result<Vec<model::WebhookRun>> {
        self.db
            .list_webhook_runs(source_id, event, success, limit, offset)
            .await
    }

    /// Get a single recorded webhook run by id.
    pub async fn get_webhook_run(&self, id: &str) -> anyhow::Result<Option<model::WebhookRun>> {
        self.db.get_webhook_run(id).await
    }

    /// Replay a recorded webhook run using the source's current webhook URL (falling back
    /// to the recorded URL if the source no longer exists) and persist the new attempt.
    pub async fn replay_webhook_run(&self, id: &str) -> anyhow::Result<Option<model::WebhookRun>> {
        let Some(original) = self.db.get_webhook_run(id).await? else {
            return Ok(None);
        };
        let current_url = self
            .db
            .get_source(&original.source_id)
            .await?
            .and_then(|s| {
                s.raw
                    .get("webhook_url")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
            })
            .filter(|u| !u.is_empty());
        let replayed = events::replay_webhook_run(
            &self.webhook_client,
            &self.db,
            &original,
            current_url.as_deref(),
        )
        .await?;
        Ok(Some(replayed))
    }

    /// Delete webhook runs older than `older_than_days` days, or all runs when `None`.
    pub async fn clear_webhook_runs(&self, older_than_days: Option<i64>) -> anyhow::Result<u64> {
        let cutoff = older_than_days.map(|days| {
            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            model::format_iso8601_utc(now_secs.saturating_sub(days.saturating_mul(86_400)))
        });
        self.db.clear_webhook_runs(cutoff.as_deref()).await
    }

    /// Shutdowns all [Source]s.
    async fn stop_all(&self) {
        tracing::info!("stopping all sources");

        let sources = {
            let locked = self.sources.lock().await;
            locked.values().cloned().collect::<Vec<_>>()
        };

        for s in sources {
            self.shutdown_source(s.id()).await;
        }
        hub::close_all_shared_clients().await;
    }

    async fn spawn_source(&self, cfg: &SourceConfig) {
        // Check if source already exists
        if self.sources.lock().await.contains_key(&cfg.id) {
            tracing::warn!("source with id '{}' already exists", cfg.id);
            return;
        }

        // Build source
        let id = cfg.id.clone();
        let source = match registry::build(cfg.clone(), self.event_tx.clone()).await {
            Ok(s) => Arc::new(s),
            Err(e) => {
                tracing::error!("failed to build source: {e}");
                return;
            }
        };

        self.sources
            .lock()
            .await
            .insert(id.clone(), Arc::clone(&source));

        // Spawn source
        tokio::task::spawn(async move {
            if let Err(e) = source.run().await {
                tracing::error!("source {id} error: {e}");
            }
        });
    }

    async fn shutdown_source(&self, id: &str) {
        // Remove from sources map
        let source = {
            let mut sources = self.sources.lock().await;
            sources.remove(id)
        };

        // Stop source
        if let Some(source) = source {
            if let Err(e) = source.stop().await {
                tracing::error!("failed to stop source {id}: {e}");
            }
        } else {
            tracing::warn!("source not found for id {}", id);
        }
    }
}
