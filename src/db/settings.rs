//! `settings`, `setting_groups` and the per-user `setting_user` overrides.

use std::collections::HashMap;

use sqlx::{FromRow, SqlitePool};

#[derive(Clone, Debug, FromRow)]
pub struct Setting {
    pub id: i64,
    pub group_id: i64,
    pub key: String,
    #[sqlx(rename = "type")]
    pub setting_type: String,
    pub options: Option<String>,
    pub label: String,
    pub value: Option<String>,
    pub order: String,
    pub system: bool,
}

#[derive(Clone, Debug, FromRow)]
pub struct SettingGroup {
    pub id: i64,
    pub title: String,
    pub order: i64,
}

/// Effective setting values for one user (Setting::fetch): system settings use the
/// global value, others the user's row if there is one (even if NULL), else the default.
/// A key missing from the map does not exist (Heimdall returns false for it).
#[derive(Clone, Debug, Default)]
pub struct Settings(pub HashMap<String, Option<String>>);

impl Settings {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(|v| v.as_deref())
    }

    /// PHP `(bool) Setting::fetch($key)`
    pub fn is_true(&self, key: &str) -> bool {
        crate::db::truthy(self.get(key))
    }

    pub fn exists(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }
}

pub async fn effective(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Settings> {
    // (key, system, value, has user row, uservalue)
    type Row = (String, bool, Option<String>, bool, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT s.key, s.system, s.value, su.setting_id IS NOT NULL, su.uservalue FROM settings s \
         LEFT JOIN setting_user su ON su.setting_id = s.id AND su.user_id = ?",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(Settings(
        rows.into_iter()
            .map(|(key, system, value, has_user, uservalue)| {
                let v = if !system && has_user {
                    uservalue
                } else {
                    value
                };
                (key, v)
            })
            .collect(),
    ))
}

pub async fn all(pool: &SqlitePool) -> sqlx::Result<Vec<Setting>> {
    sqlx::query_as("SELECT * FROM settings ORDER BY \"order\", id")
        .fetch_all(pool)
        .await
}

pub async fn groups(pool: &SqlitePool) -> sqlx::Result<Vec<SettingGroup>> {
    sqlx::query_as("SELECT * FROM setting_groups ORDER BY \"order\" ASC")
        .fetch_all(pool)
        .await
}

pub async fn find(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<Setting>> {
    sqlx::query_as("SELECT * FROM settings WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
}

/// Sets the user's value of a non-system setting (Heimdall's update path).
pub async fn set_user_value(
    pool: &SqlitePool,
    setting_id: i64,
    user_id: i64,
    value: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO setting_user (setting_id, user_id, uservalue) VALUES (?, ?, ?) \
         ON CONFLICT (setting_id, user_id) DO UPDATE SET uservalue = excluded.uservalue",
    )
    .bind(setting_id)
    .bind(user_id)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

/// Sets the global value (system settings).
pub async fn set_value(
    pool: &SqlitePool,
    setting_id: i64,
    value: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE settings SET value = ? WHERE id = ?")
        .bind(value)
        .bind(setting_id)
        .execute(pool)
        .await?;
    Ok(())
}
