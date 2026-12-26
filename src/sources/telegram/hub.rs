use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::Duration;

use tdlib_rs::{
    enums::{AuthorizationState, Update},
    functions,
};
use tokio::sync::{Mutex, mpsc};

use super::model::{AuthStepResponse, StartAuthRequest};
use crate::db::Db;
use crate::model::{Account, AccountInfo, now_iso8601_utc};

const AUTH_WAIT_TIMEOUT: Duration = Duration::from_secs(30);

type SubscriberMap = HashMap<i32, HashMap<u64, mpsc::UnboundedSender<Update>>>;

struct TdlibHub {
    subscribers: Arc<StdMutex<SubscriberMap>>,
    next_sub_id: AtomicU64,
    active_clients: StdMutex<HashMap<String, i32>>,
    account_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    pending_auths: Mutex<HashMap<String, Arc<Mutex<PendingAuth>>>>,
    shutdown: Arc<AtomicBool>,
    receiver: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

struct PendingAuth {
    account_id: String,
    platform: String,
    label: String,
    phone_number: String,
    api_id: i32,
    api_hash: String,
    client_id: i32,
    sub: TdlibSubscription,
}

/// Active subscription to all TDLib updates for a specific `client_id`.
/// Automatically unregisters on drop.
pub struct TdlibSubscription {
    client_id: i32,
    sub_id: u64,
    pub rx: mpsc::UnboundedReceiver<Update>,
}

impl Drop for TdlibSubscription {
    fn drop(&mut self) {
        if let Ok(mut map) = hub().subscribers.lock()
            && let Some(client_subs) = map.get_mut(&self.client_id)
        {
            client_subs.remove(&self.sub_id);
            if client_subs.is_empty() {
                map.remove(&self.client_id);
            }
        }
    }
}

static HUB: OnceLock<TdlibHub> = OnceLock::new();
static DB: OnceLock<Db> = OnceLock::new();

fn hub() -> &'static TdlibHub {
    HUB.get_or_init(|| {
        let subscribers: Arc<StdMutex<SubscriberMap>> = Arc::new(StdMutex::new(HashMap::new()));
        let bg_subs = Arc::clone(&subscribers);
        let shutdown = Arc::new(AtomicBool::new(false));
        let bg_shutdown = Arc::clone(&shutdown);

        // Single global blocking receiver so multiple TDLib clients/listeners never steal updates.
        let receiver = tokio::task::spawn_blocking(move || {
            while !bg_shutdown.load(Ordering::Relaxed) {
                if let Some((update, client_id)) = tdlib_rs::receive()
                    && let Ok(mut map) = bg_subs.lock()
                    && let Some(client_subs) = map.get_mut(&client_id)
                {
                    client_subs.retain(|_, tx| tx.send(update.clone()).is_ok());
                }
            }
        });

        TdlibHub {
            subscribers,
            next_sub_id: AtomicU64::new(1),
            active_clients: StdMutex::new(HashMap::new()),
            account_locks: Mutex::new(HashMap::new()),
            pending_auths: Mutex::new(HashMap::new()),
            shutdown,
            receiver: Mutex::new(Some(receiver)),
        }
    })
}

pub fn init_db(db: Db) {
    let _ = DB.set(db);
}

pub fn subscribe(client_id: i32) -> TdlibSubscription {
    let h = hub();
    let sub_id = h.next_sub_id.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::unbounded_channel();

    if let Ok(mut map) = h.subscribers.lock() {
        map.entry(client_id).or_default().insert(sub_id, tx);
    }

    TdlibSubscription {
        client_id,
        sub_id,
        rx,
    }
}

fn account_dir(account_id: &str) -> String {
    format!("data/td/accounts/{account_id}")
}

async fn send_tdlib_parameters(
    base_dir: &str,
    api_id: i32,
    api_hash: &str,
    client_id: i32,
) -> anyhow::Result<()> {
    if let Err(e) = functions::set_log_verbosity_level(0, client_id).await {
        tracing::warn!("failed to set tdlib log verbosity: {}", e.message);
    }

    let db_dir = format!("{base_dir}/db");
    let files_dir = format!("{base_dir}/files");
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
        api_id,
        api_hash.to_string(),
        "en".to_string(),
        "Litehook Telegram Client".to_string(),
        String::new(),
        "1.0".to_string(),
        client_id,
    )
    .await
    .map_err(|e| anyhow::anyhow!("set_tdlib_parameters failed: {}", e.message))?;

    Ok(())
}

async fn wait_auth_state(sub: &mut TdlibSubscription) -> anyhow::Result<AuthorizationState> {
    let fut = async {
        while let Some(update) = sub.rx.recv().await {
            if let Update::AuthorizationState(u) = update {
                match u.authorization_state {
                    AuthorizationState::WaitTdlibParameters => continue,
                    other => return Ok(other),
                }
            }
        }
        anyhow::bail!("TDLib update stream closed")
    };

    tokio::time::timeout(AUTH_WAIT_TIMEOUT, fut)
        .await
        .map_err(|_| anyhow::anyhow!("Timed out waiting for Telegram response"))?
}

/// Close a TDLib client and wait until TDLib emits `AuthorizationState::Closed`
/// so background actors (like `FileDbActor`) finish flushing before process exit
/// or directory cleanup.
async fn close_client(client_id: i32) {
    let mut sub = subscribe(client_id);
    if tokio::time::timeout(Duration::from_secs(3), functions::close(client_id))
        .await
        .is_err()
    {
        return;
    }

    let _ = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(update) = sub.rx.recv().await {
            if matches!(
                update,
                Update::AuthorizationState(u)
                    if matches!(u.authorization_state, AuthorizationState::Closed)
            ) {
                break;
            }
        }
    })
    .await;
}

async fn cleanup_failed_auth(client_id: i32, account_id: &str) {
    close_client(client_id).await;
    let _ = tokio::fs::remove_dir_all(account_dir(account_id)).await;
}

async fn finalize_account(db: &Db, pending: &PendingAuth) -> anyhow::Result<AccountInfo> {
    let label = if pending.label.trim().is_empty() {
        pending.phone_number.clone()
    } else {
        pending.label.trim().to_string()
    };

    let account = Account {
        id: pending.account_id.clone(),
        platform: pending.platform.clone(),
        label,
        phone_number: pending.phone_number.clone(),
        api_id: pending.api_id,
        api_hash: pending.api_hash.clone(),
        created_at: now_iso8601_utc(),
    };

    db.insert_account(&account).await?;
    if let Ok(mut map) = hub().active_clients.lock() {
        map.insert(account.id.clone(), pending.client_id);
    }

    tracing::info!(
        "telegram account '{}' ({}) authenticated and saved",
        account.label,
        account.id
    );
    Ok(account.into())
}

pub async fn start_auth(db: &Db, req: StartAuthRequest) -> anyhow::Result<AuthStepResponse> {
    if req.platform != "telegram" {
        anyhow::bail!("Unsupported account platform: {}", req.platform);
    }
    let phone = req.phone_number.trim().to_string();
    let api_hash = req.api_hash.trim().to_string();
    if phone.is_empty() || req.api_id <= 0 || api_hash.is_empty() {
        anyhow::bail!("Phone number, positive API ID, and API hash are required.");
    }

    let short_id = &uuid::Uuid::new_v4().simple().to_string()[..8];
    let account_id = format!("acc-telegram-{short_id}");
    let session_id = uuid::Uuid::new_v4().to_string();
    let client_id = tdlib_rs::create_client();
    let mut sub = subscribe(client_id);

    if let Err(e) =
        send_tdlib_parameters(&account_dir(&account_id), req.api_id, &api_hash, client_id).await
    {
        cleanup_failed_auth(client_id, &account_id).await;
        return Err(e);
    }

    let mut phone_sent = false;
    loop {
        let state = match wait_auth_state(&mut sub).await {
            Ok(s) => s,
            Err(e) => {
                cleanup_failed_auth(client_id, &account_id).await;
                return Err(e);
            }
        };

        match state {
            AuthorizationState::WaitPhoneNumber => {
                if phone_sent {
                    cleanup_failed_auth(client_id, &account_id).await;
                    anyhow::bail!("Telegram rejected phone number.");
                }
                phone_sent = true;
                if let Err(e) =
                    functions::set_authentication_phone_number(phone.clone(), None, client_id).await
                {
                    cleanup_failed_auth(client_id, &account_id).await;
                    anyhow::bail!("{}", e.message);
                }
            }
            AuthorizationState::WaitCode(_) => {
                let pending = PendingAuth {
                    account_id,
                    platform: req.platform,
                    label: req.label,
                    phone_number: phone,
                    api_id: req.api_id,
                    api_hash,
                    client_id,
                    sub,
                };
                hub()
                    .pending_auths
                    .lock()
                    .await
                    .insert(session_id.clone(), Arc::new(Mutex::new(pending)));
                return Ok(AuthStepResponse {
                    session_id,
                    state: "code",
                    account: None,
                });
            }
            AuthorizationState::WaitPassword(_) => {
                let pending = PendingAuth {
                    account_id,
                    platform: req.platform,
                    label: req.label,
                    phone_number: phone,
                    api_id: req.api_id,
                    api_hash,
                    client_id,
                    sub,
                };
                hub()
                    .pending_auths
                    .lock()
                    .await
                    .insert(session_id.clone(), Arc::new(Mutex::new(pending)));
                return Ok(AuthStepResponse {
                    session_id,
                    state: "password",
                    account: None,
                });
            }
            AuthorizationState::Ready => {
                let pending = PendingAuth {
                    account_id,
                    platform: req.platform,
                    label: req.label,
                    phone_number: phone,
                    api_id: req.api_id,
                    api_hash,
                    client_id,
                    sub,
                };
                let account = finalize_account(db, &pending).await?;
                return Ok(AuthStepResponse {
                    session_id,
                    state: "ready",
                    account: Some(account),
                });
            }
            AuthorizationState::Closed | AuthorizationState::Closing => {
                cleanup_failed_auth(client_id, &account_id).await;
                anyhow::bail!("Telegram closed the authentication session.");
            }
            _ => {}
        }
    }
}

pub async fn submit_code(
    db: &Db,
    session_id: &str,
    code: String,
) -> anyhow::Result<AuthStepResponse> {
    let trimmed = code.trim().to_string();
    if trimmed.is_empty() {
        anyhow::bail!("Verification code is required.");
    }

    let pending_arc = hub()
        .pending_auths
        .lock()
        .await
        .get(session_id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("Authentication session not found or expired."))?;

    let mut pending = pending_arc.lock().await;
    functions::check_authentication_code(trimmed, pending.client_id)
        .await
        .map_err(|e| anyhow::anyhow!("{}", e.message))?;

    loop {
        match wait_auth_state(&mut pending.sub).await? {
            AuthorizationState::WaitPassword(_) => {
                return Ok(AuthStepResponse {
                    session_id: session_id.to_string(),
                    state: "password",
                    account: None,
                });
            }
            AuthorizationState::WaitCode(_) => {
                return Ok(AuthStepResponse {
                    session_id: session_id.to_string(),
                    state: "code",
                    account: None,
                });
            }
            AuthorizationState::Ready => {
                let account = finalize_account(db, &pending).await?;
                drop(pending);
                hub().pending_auths.lock().await.remove(session_id);
                return Ok(AuthStepResponse {
                    session_id: session_id.to_string(),
                    state: "ready",
                    account: Some(account),
                });
            }
            AuthorizationState::Closed | AuthorizationState::Closing => {
                let cid = pending.client_id;
                let aid = pending.account_id.clone();
                drop(pending);
                hub().pending_auths.lock().await.remove(session_id);
                cleanup_failed_auth(cid, &aid).await;
                anyhow::bail!("Telegram closed the authentication session.");
            }
            _ => {}
        }
    }
}

pub async fn submit_password(
    db: &Db,
    session_id: &str,
    password: String,
) -> anyhow::Result<AuthStepResponse> {
    if password.is_empty() {
        anyhow::bail!("2FA password is required.");
    }

    let pending_arc = hub()
        .pending_auths
        .lock()
        .await
        .get(session_id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("Authentication session not found or expired."))?;

    let mut pending = pending_arc.lock().await;
    functions::check_authentication_password(password, pending.client_id)
        .await
        .map_err(|e| anyhow::anyhow!("{}", e.message))?;

    loop {
        match wait_auth_state(&mut pending.sub).await? {
            AuthorizationState::Ready => {
                let account = finalize_account(db, &pending).await?;
                drop(pending);
                hub().pending_auths.lock().await.remove(session_id);
                return Ok(AuthStepResponse {
                    session_id: session_id.to_string(),
                    state: "ready",
                    account: Some(account),
                });
            }
            AuthorizationState::WaitPassword(_) => {
                return Ok(AuthStepResponse {
                    session_id: session_id.to_string(),
                    state: "password",
                    account: None,
                });
            }
            AuthorizationState::Closed | AuthorizationState::Closing => {
                let cid = pending.client_id;
                let aid = pending.account_id.clone();
                drop(pending);
                hub().pending_auths.lock().await.remove(session_id);
                cleanup_failed_auth(cid, &aid).await;
                anyhow::bail!("Telegram closed the authentication session.");
            }
            _ => {}
        }
    }
}

pub async fn cancel_auth(session_id: &str) {
    if let Some(pending_arc) = hub().pending_auths.lock().await.remove(session_id) {
        let pending = pending_arc.lock().await;
        cleanup_failed_auth(pending.client_id, &pending.account_id).await;
    }
}

/// Return an active, authenticated TDLib `client_id` for a saved account,
/// opening its saved TDLib session if not already running.
pub async fn ensure_account_client(account_id: &str) -> anyhow::Result<i32> {
    let lock = {
        let mut locks = hub().account_locks.lock().await;
        Arc::clone(
            locks
                .entry(account_id.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    };
    let _guard = lock.lock().await;

    if let Ok(map) = hub().active_clients.lock()
        && let Some(&client_id) = map.get(account_id)
    {
        return Ok(client_id);
    }

    let db = DB
        .get()
        .ok_or_else(|| anyhow::anyhow!("database not initialized for telegram hub"))?
        .clone();

    let account = db
        .get_account(account_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("account '{}' not found", account_id))?;

    let client_id = tdlib_rs::create_client();
    let mut sub = subscribe(client_id);

    send_tdlib_parameters(
        &account_dir(&account.id),
        account.api_id,
        &account.api_hash,
        client_id,
    )
    .await?;

    loop {
        match wait_auth_state(&mut sub).await? {
            AuthorizationState::Ready => break,
            AuthorizationState::WaitPhoneNumber
            | AuthorizationState::WaitCode(_)
            | AuthorizationState::WaitPassword(_) => {
                drop(sub);
                close_client(client_id).await;
                anyhow::bail!(
                    "account '{}' session requires re-authentication; remove and re-add it in Accounts",
                    account.label
                );
            }
            AuthorizationState::Closed | AuthorizationState::Closing => {
                anyhow::bail!("account '{}' session closed during startup", account.label);
            }
            _ => {}
        }
    }

    if let Ok(mut map) = hub().active_clients.lock() {
        map.insert(account.id.clone(), client_id);
    }

    tracing::info!(
        "telegram account '{}' ({}) ready (client_id={})",
        account.label,
        account.id,
        client_id
    );
    Ok(client_id)
}

pub async fn remove_account(db: &Db, account_id: &str) -> anyhow::Result<()> {
    let active_client = hub()
        .active_clients
        .lock()
        .ok()
        .and_then(|mut map| map.remove(account_id));

    if let Some(client_id) = active_client {
        close_client(client_id).await;
    }

    db.delete_account(account_id).await?;
    let _ = tokio::fs::remove_dir_all(account_dir(account_id)).await;
    Ok(())
}

pub async fn close_all_shared_clients() {
    let Some(h) = HUB.get() else {
        return;
    };

    tracing::info!("stopping tdlib");

    let pending: Vec<Arc<Mutex<PendingAuth>>> = {
        let mut map = h.pending_auths.lock().await;
        map.drain().map(|(_, p)| p).collect()
    };
    for p in pending {
        let guard = p.lock().await;
        close_client(guard.client_id).await;
        let _ = tokio::fs::remove_dir_all(account_dir(&guard.account_id)).await;
    }

    let client_ids: Vec<i32> = h
        .active_clients
        .lock()
        .ok()
        .map(|mut map| map.drain().map(|(_, id)| id).collect())
        .unwrap_or_default();

    for client_id in client_ids {
        close_client(client_id).await;
    }

    h.shutdown.store(true, Ordering::Relaxed);
    if let Some(handle) = h.receiver.lock().await.take() {
        let _ = handle.await;
    }
}
