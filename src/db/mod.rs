//! Heimdall's SQLite database, read and written as is (ADR-002).
//!
//! Queries live in the submodules; every item query applies Heimdall's global
//! scopes itself: `deleted_at IS NULL` (SoftDeletes) and
//! `user_id IN (<current user>, 0)` (Item::boot).

pub mod applications;
pub mod items;
pub mod settings;
pub mod users;

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use anyhow::Context;
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};

const SCHEMA: &str = include_str!("schema.sql");

/// Opens `<www>/app.sqlite`, creating the directories and, for an empty
/// database, Heimdall's schema and seed rows. An existing database is not altered.
pub async fn open(db_path: &Path) -> anyhow::Result<SqlitePool> {
    if let Some(dir) = db_path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    // Password hashes and app credentials: a new file is owner-only (SQLite gives its journal the
    // same mode). An existing one keeps the mode its owner chose.
    #[cfg(unix)]
    if let Err(e) = crate::write_private(db_path, b"")
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(e).with_context(|| format!("creating {}", db_path.display()));
    }
    let opts = SqliteConnectOptions::from_str("sqlite://")?
        .filename(db_path)
        .create_if_missing(true)
        .foreign_keys(true)
        // Keep Heimdall's rollback journal: WAL would change the file and add -wal/-shm files.
        .journal_mode(SqliteJournalMode::Delete)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(opts)
        .await
        .with_context(|| format!("opening {}", db_path.display()))?;

    let has_settings: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'settings')",
    )
    .fetch_one(&pool)
    .await?;
    if !has_settings {
        tracing::info!(
            "empty database, creating Heimdall schema in {}",
            db_path.display()
        );
        let mut tx = pool.begin().await?;
        sqlx::raw_sql(SCHEMA).execute(&mut *tx).await?;
        tx.commit().await?;
    } else {
        let migrations: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM migrations")
            .fetch_one(&pool)
            .await
            .unwrap_or(0);
        if migrations < 20 {
            tracing::warn!(
                "database has {migrations} of Heimdall 2.8.5's 20 migrations; upgrade it with Heimdall first"
            );
        }
    }
    Ok(pool)
}

/// An upload (`icons/...`, `avatars/...`, `backgrounds/...`) is still referenced by an item (trashed
/// ones too), an app list entry, a user or a setting.
pub async fn upload_in_use<'e>(db: impl sqlx::SqliteExecutor<'e>, rel: &str) -> sqlx::Result<bool> {
    // Item::icon_url serves `supportedapps/x` as `icons/x`: compare the served paths.
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM items \
           WHERE REPLACE(icon, 'supportedapps', 'icons') = REPLACE(?1, 'supportedapps', 'icons')) \
         OR EXISTS(SELECT 1 FROM applications \
           WHERE REPLACE(icon, 'supportedapps', 'icons') = REPLACE(?1, 'supportedapps', 'icons')) \
         OR EXISTS(SELECT 1 FROM users WHERE avatar = ?1) \
         OR EXISTS(SELECT 1 FROM setting_user WHERE uservalue = ?1) \
         OR EXISTS(SELECT 1 FROM settings WHERE value = ?1)",
    )
    .bind(rel)
    .fetch_one(db)
    .await
}

/// PHP `(bool)` of a string setting value: null, "" and "0" are false.
pub fn truthy(v: Option<&str>) -> bool {
    !matches!(v, None | Some("") | Some("0"))
}
