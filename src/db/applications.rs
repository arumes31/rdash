//! `applications`: Heimdall's cached copy of the public app list.

use sqlx::{FromRow, SqlitePool};

#[derive(Clone, Debug, FromRow)]
pub struct Application {
    pub appid: String,
    pub name: String,
    pub sha: Option<String>,
    pub icon: Option<String>,
    pub website: Option<String>,
    pub license: Option<String>,
    pub description: Option<String>,
    pub enhanced: bool,
    pub tile_background: String,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub class: Option<String>,
}

pub async fn all(pool: &SqlitePool) -> sqlx::Result<Vec<Application>> {
    sqlx::query_as("SELECT * FROM applications ORDER BY name")
        .fetch_all(pool)
        .await
}

pub async fn count(pool: &SqlitePool) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM applications")
        .fetch_one(pool)
        .await
}

pub async fn find_by_appid(pool: &SqlitePool, appid: &str) -> sqlx::Result<Option<Application>> {
    sqlx::query_as("SELECT * FROM applications WHERE appid = ?")
        .bind(appid)
        .fetch_optional(pool)
        .await
}

pub async fn find_by_name(pool: &SqlitePool, name: &str) -> sqlx::Result<Option<Application>> {
    sqlx::query_as("SELECT * FROM applications WHERE name = ?")
        .bind(name)
        .fetch_optional(pool)
        .await
}

/// Insert or update by appid (ProcessApps).
pub async fn upsert(pool: &SqlitePool, a: &Application) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO applications (appid, name, sha, icon, website, license, description, enhanced, \
         tile_background, class, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, datetime('now'), datetime('now')) \
         ON CONFLICT (appid) DO UPDATE SET name = excluded.name, sha = excluded.sha, icon = excluded.icon, \
         website = excluded.website, license = excluded.license, description = excluded.description, \
         enhanced = excluded.enhanced, tile_background = excluded.tile_background, class = excluded.class, \
         updated_at = excluded.updated_at",
    )
    .bind(&a.appid)
    .bind(&a.name)
    .bind(&a.sha)
    .bind(&a.icon)
    .bind(&a.website)
    .bind(&a.license)
    .bind(&a.description)
    .bind(a.enhanced)
    .bind(&a.tile_background)
    .bind(&a.class)
    .execute(pool)
    .await?;
    Ok(())
}
