use crate::Server;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post, put},
};
use axum_embed::ServeEmbed;

use rust_embed::RustEmbed;
use serde::Deserialize;
use std::sync::Arc;
use tower_http::cors::{Any, CorsLayer};

use crate::config::EnvConfig;
use crate::model::{AccountInfo, Health, WebhookRun};
use crate::sources::telegram::{AuthCodeRequest, AuthPasswordRequest, StartAuthRequest};
use crate::sources::{SourceConfig, SourceInfo};

#[derive(RustEmbed, Clone)]
#[folder = "web/dist/"]
struct Assets;

/// # Web API and dashboard for managing [Server] sources.
///
/// ## REST Endpoints
///
/// ### Sources
///
/// | Method | Path | Handler |
/// |--------|------|---------|
/// | `GET` | `/sources/types` | [get_source_types] |
/// | `GET` | `/sources` | [get_all_sources] |
/// | `POST` | `/sources` | [add_source] |
/// | `GET` | `/sources/{id}` | [get_source] |
/// | `PUT` | `/sources/{id}` | [update_source] |
/// | `PUT` | `/sources/{id}/enabled` | [set_source_enabled] |
/// | `DELETE` | `/sources/{id}` | [remove_source] |
///
/// ### Accounts
///
/// | Method | Path | Handler |
/// |--------|------|---------|
/// | `GET` | `/accounts` | [get_all_accounts] |
/// | `DELETE` | `/accounts/{id}` | [remove_account] |
/// | `POST` | `/accounts/auth/start` | [start_account_auth] |
/// | `POST` | `/accounts/auth/{session_id}/code` | [submit_account_code] |
/// | `POST` | `/accounts/auth/{session_id}/password` | [submit_account_password] |
/// | `DELETE` | `/accounts/auth/{session_id}` | [cancel_account_auth] |
///
/// ### History
///
/// | Method | Path | Handler |
/// |--------|------|---------|
/// | `GET` | `/history` | [list_history] |
/// | `DELETE` | `/history` | [clear_history] |
/// | `GET` | `/history/{id}` | [get_history_run] |
/// | `POST` | `/history/{id}/replay` | [replay_history_run] |
///
/// ### Other
///
/// | Method | Path | Handler |
/// |--------|------|---------|
/// | `GET` | `/health` | [health] |
pub struct Api {
    env: EnvConfig,
    router: Router,
    server: Arc<Server>,
}

impl Api {
    /// Create a new instance of [Api]
    pub async fn new(server: Arc<Server>) -> anyhow::Result<Self> {
        let env = EnvConfig::from_dotenv()?;
        tracing::info!("starting web api on port {}", env.port);
        let cors = CorsLayer::new()
            .allow_origin(Any)
            .allow_methods(Any)
            .allow_headers(Any);

        let router = Router::new()
            .route("/sources/types", get(get_source_types))
            .route("/sources", get(get_all_sources))
            .route("/sources", post(add_source))
            .route("/sources/{id}", get(get_source))
            .route("/sources/{id}", put(update_source))
            .route("/sources/{id}/enabled", put(set_source_enabled))
            .route("/sources/{id}", delete(remove_source))
            .route("/accounts", get(get_all_accounts))
            .route("/accounts/{id}", delete(remove_account))
            .route("/accounts/auth/start", post(start_account_auth))
            .route(
                "/accounts/auth/{session_id}/code",
                post(submit_account_code),
            )
            .route(
                "/accounts/auth/{session_id}/password",
                post(submit_account_password),
            )
            .route("/accounts/auth/{session_id}", delete(cancel_account_auth))
            .route("/history", get(list_history).delete(clear_history))
            .route("/history/{id}", get(get_history_run))
            .route("/history/{id}/replay", post(replay_history_run))
            .route("/health", get(health))
            .fallback_service(ServeEmbed::<Assets>::new())
            .layer(cors)
            .with_state(Arc::clone(&server));
        Ok(Self {
            env,
            router,
            server,
        })
    }

    /// Run [Api]
    pub async fn run(&self) -> anyhow::Result<()> {
        let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{}", self.env.port)).await?;

        axum::serve(listener, self.router.clone())
            .with_graceful_shutdown(self.server.shutdown.clone().cancelled_owned())
            .await?;

        tracing::info!("web api stopped");
        Ok(())
    }
}

pub async fn get_all_sources(
    State(server): State<Arc<Server>>,
) -> (StatusCode, Json<Vec<SourceInfo>>) {
    match server.get_all_sources().await {
        Ok(s) => (StatusCode::OK, Json(s)),
        Err(e) => {
            tracing::error!("failed to get all sources: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, Json(Vec::new()))
        }
    }
}

pub async fn get_source_types(
    State(server): State<Arc<Server>>,
) -> (StatusCode, Json<Vec<serde_json::Value>>) {
    match server.get_source_types().await {
        Ok(s) => (StatusCode::OK, Json(s)),
        Err(e) => {
            tracing::error!("failed to get source types: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, Json(Vec::new()))
        }
    }
}

pub async fn add_source(
    State(server): State<Arc<Server>>,
    Json(body): Json<SourceConfig>,
) -> StatusCode {
    if let Err(e) = server.add_source(&body).await {
        tracing::error!("failed to add source: {e}");
        return StatusCode::INTERNAL_SERVER_ERROR;
    }
    StatusCode::OK
}

pub async fn get_source(
    State(server): State<Arc<Server>>,
    Path(id): Path<String>,
) -> (StatusCode, Json<Option<SourceInfo>>) {
    match server.get_source(&id).await {
        Ok(s) => (StatusCode::OK, Json(s)),
        Err(e) => {
            tracing::error!("failed to get source: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, Json(None))
        }
    }
}

pub async fn update_source(
    State(server): State<Arc<Server>>,
    Json(body): Json<SourceConfig>,
) -> StatusCode {
    if let Err(e) = server.update_source(&body).await {
        tracing::error!("failed to update source: {e}");
        return StatusCode::INTERNAL_SERVER_ERROR;
    }
    StatusCode::OK
}

#[derive(Deserialize)]
pub struct SetSourceEnabledRequest {
    pub enabled: bool,
}

pub async fn set_source_enabled(
    State(server): State<Arc<Server>>,
    Path(id): Path<String>,
    Json(body): Json<SetSourceEnabledRequest>,
) -> StatusCode {
    if let Err(e) = server.set_source_enabled(&id, body.enabled).await {
        tracing::error!("failed to toggle source {id}: {e}");
        return StatusCode::INTERNAL_SERVER_ERROR;
    }
    StatusCode::OK
}

pub async fn remove_source(
    State(server): State<Arc<Server>>,
    Path(id): Path<String>,
) -> StatusCode {
    if let Err(e) = server.remove_source(&id).await {
        tracing::error!("failed to remove source: {e}");
        return StatusCode::INTERNAL_SERVER_ERROR;
    }
    StatusCode::OK
}

pub async fn get_all_accounts(
    State(server): State<Arc<Server>>,
) -> (StatusCode, Json<Vec<AccountInfo>>) {
    match server.get_all_accounts().await {
        Ok(accounts) => (StatusCode::OK, Json(accounts)),
        Err(e) => {
            tracing::error!("failed to get all accounts: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, Json(Vec::new()))
        }
    }
}

pub async fn remove_account(
    State(server): State<Arc<Server>>,
    Path(id): Path<String>,
) -> StatusCode {
    if let Err(e) = server.remove_account(&id).await {
        tracing::error!("failed to remove account: {e}");
        return StatusCode::INTERNAL_SERVER_ERROR;
    }
    StatusCode::OK
}

pub async fn start_account_auth(
    State(server): State<Arc<Server>>,
    Json(body): Json<StartAuthRequest>,
) -> (StatusCode, Json<serde_json::Value>) {
    match server.start_account_auth(body).await {
        Ok(res) => (StatusCode::OK, Json(serde_json::json!(res))),
        Err(e) => {
            tracing::warn!("account auth start failed: {e}");
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        }
    }
}

pub async fn submit_account_code(
    State(server): State<Arc<Server>>,
    Path(session_id): Path<String>,
    Json(body): Json<AuthCodeRequest>,
) -> (StatusCode, Json<serde_json::Value>) {
    match server.submit_account_code(&session_id, body.code).await {
        Ok(res) => (StatusCode::OK, Json(serde_json::json!(res))),
        Err(e) => {
            tracing::warn!("account auth code failed: {e}");
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        }
    }
}

pub async fn submit_account_password(
    State(server): State<Arc<Server>>,
    Path(session_id): Path<String>,
    Json(body): Json<AuthPasswordRequest>,
) -> (StatusCode, Json<serde_json::Value>) {
    match server
        .submit_account_password(&session_id, body.password)
        .await
    {
        Ok(res) => (StatusCode::OK, Json(serde_json::json!(res))),
        Err(e) => {
            tracing::warn!("account auth password failed: {e}");
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        }
    }
}

pub async fn cancel_account_auth(
    State(server): State<Arc<Server>>,
    Path(session_id): Path<String>,
) -> StatusCode {
    server.cancel_account_auth(&session_id).await;
    StatusCode::OK
}

#[derive(Deserialize)]
pub struct HistoryQuery {
    pub source_id: Option<String>,
    pub event: Option<String>,
    pub success: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub async fn list_history(
    State(server): State<Arc<Server>>,
    Query(query): Query<HistoryQuery>,
) -> (StatusCode, Json<Vec<WebhookRun>>) {
    let source_id = query.source_id.as_deref().filter(|s| !s.is_empty());
    let event = query.event.as_deref().filter(|s| !s.is_empty());
    let limit = query.limit.unwrap_or(50);
    let offset = query.offset.unwrap_or(0);

    match server
        .list_webhook_runs(source_id, event, query.success, limit, offset)
        .await
    {
        Ok(runs) => (StatusCode::OK, Json(runs)),
        Err(e) => {
            tracing::error!("failed to list webhook history: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, Json(Vec::new()))
        }
    }
}

#[derive(Deserialize)]
pub struct ClearHistoryQuery {
    pub older_than_days: Option<i64>,
}

pub async fn clear_history(
    State(server): State<Arc<Server>>,
    Query(query): Query<ClearHistoryQuery>,
) -> (StatusCode, Json<serde_json::Value>) {
    if let Some(days) = query.older_than_days
        && days < 1
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "older_than_days must be at least 1" })),
        );
    }

    match server.clear_webhook_runs(query.older_than_days).await {
        Ok(deleted) => (
            StatusCode::OK,
            Json(serde_json::json!({ "deleted": deleted })),
        ),
        Err(e) => {
            tracing::error!("failed to clear webhook history: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        }
    }
}

pub async fn get_history_run(
    State(server): State<Arc<Server>>,
    Path(id): Path<String>,
) -> (StatusCode, Json<Option<WebhookRun>>) {
    match server.get_webhook_run(&id).await {
        Ok(Some(run)) => (StatusCode::OK, Json(Some(run))),
        Ok(None) => (StatusCode::NOT_FOUND, Json(None)),
        Err(e) => {
            tracing::error!("failed to get webhook run {id}: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, Json(None))
        }
    }
}

pub async fn replay_history_run(
    State(server): State<Arc<Server>>,
    Path(id): Path<String>,
) -> (StatusCode, Json<serde_json::Value>) {
    match server.replay_webhook_run(&id).await {
        Ok(Some(run)) => (StatusCode::OK, Json(serde_json::json!(run))),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "webhook run not found" })),
        ),
        Err(e) => {
            tracing::error!("failed to replay webhook run {id}: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        }
    }
}

pub async fn health(State(server): State<Arc<Server>>) -> (StatusCode, Json<Health>) {
    match server.health().await {
        Ok(h) => (StatusCode::OK, Json(h)),
        Err(e) => {
            tracing::error!("failed to get health: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(Health {
                    ok: false,
                    sources: 0,
                }),
            )
        }
    }
}
