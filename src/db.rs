use sqlx::sqlite::SqlitePoolOptions;
use sqlx::types::Json;

use crate::model::{Account, Post, PostRow, WebhookRun};
use crate::sources::SourceConfig;

const POST_COLUMNS: &str = "id, author, text, media, reactions, views, date";
const SOURCE_COLUMNS: &str = "id, kind, raw, enabled";
const ACCOUNT_COLUMNS: &str = "id, platform, label, phone_number, api_id, api_hash, created_at";
const WEBHOOK_RUN_COLUMNS: &str = "id, delivery_id, source_id, source_kind, platform, event, webhook_url, payload, success, status_code, error, attempts, created_at, replay_of";

/// SQLite database
#[derive(Clone)]
pub struct Db {
    /// SQLite connection pool
    pub pool: sqlx::SqlitePool,
}

impl Db {
    /// Create a new instance of [Db].
    ///
    /// Creates tables if they don't exist.
    pub async fn new(path: &str) -> anyhow::Result<Self> {
        // Ensure path exists
        if path != ":memory:" {
            let path_ = std::path::Path::new(path);
            if let Some(parent) = path_.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(path_)
                .await?;
        }

        // Configure connection pool
        let (url, conns) = if path == ":memory:" {
            (":memory:".to_string(), 1)
        } else {
            (format!("sqlite://{}", path), 32)
        };

        let pool = SqlitePoolOptions::new()
            .max_connections(conns)
            .connect(&url)
            .await?;

        // Create tables
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS posts (
                id TEXT PRIMARY KEY,
                author TEXT,
                text TEXT,
                media TEXT,
                reactions TEXT,
                views TEXT,
                date TEXT
            )",
        )
        .execute(&pool)
        .await
        .unwrap();

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS sources (
                id TEXT PRIMARY KEY,
                kind TEXT,
                raw TEXT,
                enabled INTEGER NOT NULL DEFAULT 1
            )",
        )
        .execute(&pool)
        .await
        .unwrap();

        // Migrate existing databases created before the `enabled` column existed.
        let _ = sqlx::query("ALTER TABLE sources ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1")
            .execute(&pool)
            .await;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS accounts (
                id TEXT PRIMARY KEY,
                platform TEXT NOT NULL,
                label TEXT NOT NULL,
                phone_number TEXT NOT NULL,
                api_id INTEGER NOT NULL,
                api_hash TEXT NOT NULL,
                created_at TEXT NOT NULL
            )",
        )
        .execute(&pool)
        .await
        .unwrap();

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS webhook_runs (
                id TEXT PRIMARY KEY,
                delivery_id TEXT NOT NULL,
                source_id TEXT NOT NULL,
                source_kind TEXT NOT NULL,
                platform TEXT NOT NULL,
                event TEXT NOT NULL,
                webhook_url TEXT NOT NULL,
                payload TEXT NOT NULL,
                success INTEGER NOT NULL,
                status_code INTEGER,
                error TEXT,
                attempts INTEGER NOT NULL,
                created_at TEXT NOT NULL,
                replay_of TEXT
            )",
        )
        .execute(&pool)
        .await
        .unwrap();

        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_webhook_runs_created_at
            ON webhook_runs (created_at DESC)",
        )
        .execute(&pool)
        .await
        .unwrap();

        Ok(Self { pool })
    }

    /// Insert a post into the database
    pub async fn insert_post(&self, post: &Post) -> anyhow::Result<()> {
        let query =
            format!("INSERT OR REPLACE INTO posts ({POST_COLUMNS}) VALUES (?, ?, ?, ?, ?, ?, ?)");
        sqlx::query(&query)
            .bind(&post.id)
            .bind(&post.author)
            .bind(&post.text)
            .bind(Json(&post.media))
            .bind(Json(&post.reactions))
            .bind(&post.views)
            .bind(&post.date)
            .execute(&self.pool)
            .await?;

        Ok(())
    }

    /// Select a post from the database
    pub async fn get_posts(&self, id: &str) -> anyhow::Result<Option<Post>> {
        let query = format!("SELECT {POST_COLUMNS} FROM posts WHERE id = ?");
        let row: Option<PostRow> = sqlx::query_as(&query)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;

        Ok(row.map(Into::into))
    }

    pub async fn insert_source(&self, cfg: &SourceConfig) -> anyhow::Result<()> {
        let query =
            format!("INSERT OR REPLACE INTO sources ({SOURCE_COLUMNS}) VALUES (?, ?, ?, ?)");
        sqlx::query(&query)
            .bind(&cfg.id)
            .bind(&cfg.kind)
            .bind(&cfg.raw)
            .bind(cfg.enabled)
            .execute(&self.pool)
            .await?;

        Ok(())
    }

    pub async fn get_source(&self, id: &str) -> anyhow::Result<Option<SourceConfig>> {
        let query = format!("SELECT {SOURCE_COLUMNS} FROM sources WHERE id = ?");
        Ok(sqlx::query_as(&query)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    pub async fn get_all_sources(&self) -> anyhow::Result<Vec<SourceConfig>> {
        let query = format!("SELECT {SOURCE_COLUMNS} FROM sources");
        Ok(sqlx::query_as(&query).fetch_all(&self.pool).await?)
    }

    pub async fn set_source_enabled(&self, id: &str, enabled: bool) -> anyhow::Result<()> {
        sqlx::query("UPDATE sources SET enabled = ? WHERE id = ?")
            .bind(enabled)
            .bind(id)
            .execute(&self.pool)
            .await?;

        Ok(())
    }

    pub async fn delete_source(&self, id: &str) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM sources WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;

        Ok(())
    }

    pub async fn insert_account(&self, account: &Account) -> anyhow::Result<()> {
        let query = format!(
            "INSERT OR REPLACE INTO accounts ({ACCOUNT_COLUMNS}) VALUES (?, ?, ?, ?, ?, ?, ?)"
        );
        sqlx::query(&query)
            .bind(&account.id)
            .bind(&account.platform)
            .bind(&account.label)
            .bind(&account.phone_number)
            .bind(account.api_id)
            .bind(&account.api_hash)
            .bind(&account.created_at)
            .execute(&self.pool)
            .await?;

        Ok(())
    }

    pub async fn get_account(&self, id: &str) -> anyhow::Result<Option<Account>> {
        let query = format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE id = ?");
        Ok(sqlx::query_as(&query)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    pub async fn get_all_accounts(&self) -> anyhow::Result<Vec<Account>> {
        let query = format!("SELECT {ACCOUNT_COLUMNS} FROM accounts ORDER BY created_at ASC");
        Ok(sqlx::query_as(&query).fetch_all(&self.pool).await?)
    }

    pub async fn delete_account(&self, id: &str) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM accounts WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;

        Ok(())
    }

    pub async fn insert_webhook_run(&self, run: &WebhookRun) -> anyhow::Result<()> {
        let query = format!(
            "INSERT INTO webhook_runs ({WEBHOOK_RUN_COLUMNS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        );
        sqlx::query(&query)
            .bind(&run.id)
            .bind(&run.delivery_id)
            .bind(&run.source_id)
            .bind(&run.source_kind)
            .bind(&run.platform)
            .bind(&run.event)
            .bind(&run.webhook_url)
            .bind(&run.payload)
            .bind(run.success)
            .bind(run.status_code)
            .bind(&run.error)
            .bind(run.attempts)
            .bind(&run.created_at)
            .bind(&run.replay_of)
            .execute(&self.pool)
            .await?;

        Ok(())
    }

    pub async fn get_webhook_run(&self, id: &str) -> anyhow::Result<Option<WebhookRun>> {
        let query = format!("SELECT {WEBHOOK_RUN_COLUMNS} FROM webhook_runs WHERE id = ?");
        Ok(sqlx::query_as(&query)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    pub async fn list_webhook_runs(
        &self,
        source_id: Option<&str>,
        event: Option<&str>,
        success: Option<bool>,
        limit: i64,
        offset: i64,
    ) -> anyhow::Result<Vec<WebhookRun>> {
        let query = format!(
            "SELECT {WEBHOOK_RUN_COLUMNS} FROM webhook_runs
            WHERE (?1 IS NULL OR source_id = ?1)
              AND (?2 IS NULL OR event = ?2)
              AND (?3 IS NULL OR success = ?3)
            ORDER BY created_at DESC, rowid DESC
            LIMIT ?4 OFFSET ?5"
        );
        Ok(sqlx::query_as(&query)
            .bind(source_id)
            .bind(event)
            .bind(success)
            .bind(limit.clamp(1, 500))
            .bind(offset.max(0))
            .fetch_all(&self.pool)
            .await?)
    }

    /// Delete webhook runs strictly older than `older_than` (ISO-8601 UTC), or all runs if `None`.
    pub async fn clear_webhook_runs(&self, older_than: Option<&str>) -> anyhow::Result<u64> {
        let res = match older_than {
            Some(cutoff) => {
                sqlx::query("DELETE FROM webhook_runs WHERE created_at < ?")
                    .bind(cutoff)
                    .execute(&self.pool)
                    .await?
            }
            None => {
                sqlx::query("DELETE FROM webhook_runs")
                    .execute(&self.pool)
                    .await?
            }
        };
        Ok(res.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use crate::model::PostReaction;

    use super::*;

    fn sample_post(id: &str) -> Post {
        Post {
            id: id.to_string(),
            author: Some("Author".to_string()),
            text: Some("This is a test!".to_string()),
            media: Some(vec!["https://example.com/image.png".to_string()]),
            reactions: Some(vec![
                PostReaction {
                    emoji: Some("👍".to_string()),
                    count: Some("5.7K".to_string()),
                },
                PostReaction {
                    emoji: Some("🩷".to_string()),
                    count: Some("39".to_string()),
                },
            ]),
            views: Some("1.5K".to_string()),
            date: Some("2026-02-14T15:45:21+00:00".to_string()),
        }
    }

    #[tokio::test]
    async fn test_insert_and_select() {
        let db = Db::new(":memory:").await.unwrap();
        let post = sample_post("test/1");

        db.insert_post(&post).await.unwrap();
        let fetched = db.get_posts(&post.id).await.unwrap();

        assert_eq!(fetched, Some(post));
    }

    #[tokio::test]
    async fn test_nonexistent_post() {
        let db = Db::new(":memory:").await.unwrap();
        let post = db.get_posts("test/-1").await.unwrap();

        assert!(post.is_none());
    }

    fn sample_run(
        id: &str,
        source_id: &str,
        event: &str,
        success: bool,
        created_at: &str,
    ) -> WebhookRun {
        WebhookRun {
            id: id.to_string(),
            delivery_id: format!("deliv-{id}"),
            source_id: source_id.to_string(),
            source_kind: "telegram_scraper".to_string(),
            platform: "telegram".to_string(),
            event: event.to_string(),
            webhook_url: "https://example.com/hook".to_string(),
            payload: serde_json::json!({
                "version": 1,
                "id": format!("deliv-{id}"),
                "event": event,
                "data": { "text": "hello world" }
            }),
            success,
            status_code: if success { Some(200) } else { Some(500) },
            error: if success {
                None
            } else {
                Some("500 Internal Server Error".to_string())
            },
            attempts: if success { 1 } else { 5 },
            created_at: created_at.to_string(),
            replay_of: None,
        }
    }

    #[tokio::test]
    async fn test_webhook_runs_insert_get_and_filter() {
        let db = Db::new(":memory:").await.unwrap();
        let r1 = sample_run("1", "news", "message.created", true, "2026-12-31T10:00:00Z");
        let r2 = sample_run("2", "alerts", "user.status", false, "2026-12-31T10:00:00Z");
        let r3 = sample_run("3", "news", "message.edited", true, "2026-12-31T10:01:00Z");

        db.insert_webhook_run(&r1).await.unwrap();
        db.insert_webhook_run(&r2).await.unwrap();
        db.insert_webhook_run(&r3).await.unwrap();

        assert_eq!(db.get_webhook_run("2").await.unwrap(), Some(r2.clone()));
        assert_eq!(db.get_webhook_run("missing").await.unwrap(), None);

        let all = db.list_webhook_runs(None, None, None, 10, 0).await.unwrap();
        assert_eq!(
            all.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["3", "2", "1"]
        );

        let by_source = db
            .list_webhook_runs(Some("news"), None, None, 10, 0)
            .await
            .unwrap();
        assert_eq!(
            by_source.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["3", "1"]
        );

        let failed = db
            .list_webhook_runs(None, None, Some(false), 10, 0)
            .await
            .unwrap();
        assert_eq!(
            failed.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["2"]
        );

        let by_event = db
            .list_webhook_runs(None, Some("message.edited"), Some(true), 10, 0)
            .await
            .unwrap();
        assert_eq!(
            by_event.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["3"]
        );
    }

    #[tokio::test]
    async fn test_clear_webhook_runs() {
        let db = Db::new(":memory:").await.unwrap();
        db.insert_webhook_run(&sample_run(
            "old",
            "news",
            "message.created",
            true,
            "2026-12-01T00:00:00Z",
        ))
        .await
        .unwrap();
        db.insert_webhook_run(&sample_run(
            "mid",
            "news",
            "message.created",
            true,
            "2026-12-20T00:00:00Z",
        ))
        .await
        .unwrap();
        db.insert_webhook_run(&sample_run(
            "new",
            "news",
            "message.created",
            true,
            "2026-12-30T00:00:00Z",
        ))
        .await
        .unwrap();

        let deleted_old = db
            .clear_webhook_runs(Some("2026-12-15T00:00:00Z"))
            .await
            .unwrap();
        assert_eq!(deleted_old, 1);

        let remaining = db.list_webhook_runs(None, None, None, 10, 0).await.unwrap();
        assert_eq!(
            remaining.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["new", "mid"]
        );

        let deleted_all = db.clear_webhook_runs(None).await.unwrap();
        assert_eq!(deleted_all, 2);
        assert!(
            db.list_webhook_runs(None, None, None, 10, 0)
                .await
                .unwrap()
                .is_empty()
        );
    }
}
