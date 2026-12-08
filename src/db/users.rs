use sqlx::{FromRow, SqlitePool};

/// A row of `users`. No Debug: it carries the password hash.
#[derive(Clone, FromRow)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub email: String,
    pub avatar: Option<String>,
    pub password: Option<String>,
    pub autologin: Option<String>,
    pub public_front: bool,
    pub remember_token: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

impl User {
    pub fn has_password(&self) -> bool {
        self.password.as_deref().is_some_and(|p| !p.is_empty())
    }

    /// `/storage/<avatar>` or the default Heimdall icon.
    pub fn avatar_url(&self) -> String {
        match self.avatar.as_deref() {
            Some(a) if !a.is_empty() => format!("/storage/{a}"),
            _ => "/img/heimdall-icon-small.png".into(),
        }
    }

    /// Verifies a password against the Laravel bcrypt hash (`$2y$`).
    pub fn verify_password(&self, password: &str) -> bool {
        self.password
            .as_deref()
            .filter(|h| !h.is_empty())
            .is_some_and(|h| bcrypt::verify(password, h).unwrap_or(false))
    }
}

pub async fn all(pool: &SqlitePool) -> sqlx::Result<Vec<User>> {
    sqlx::query_as("SELECT * FROM users").fetch_all(pool).await
}

pub async fn count(pool: &SqlitePool) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await
}

pub async fn find(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<User>> {
    sqlx::query_as("SELECT * FROM users WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
}

pub async fn find_by_username(pool: &SqlitePool, username: &str) -> sqlx::Result<Option<User>> {
    sqlx::query_as("SELECT * FROM users WHERE username = ?")
        .bind(username)
        .fetch_optional(pool)
        .await
}

pub async fn find_by_autologin(pool: &SqlitePool, uuid: &str) -> sqlx::Result<Option<User>> {
    sqlx::query_as("SELECT * FROM users WHERE autologin = ?")
        .bind(uuid)
        .fetch_optional(pool)
        .await
}

/// User::currentUser() without a session: the first public user, else the first user.
pub async fn default_user(pool: &SqlitePool) -> sqlx::Result<Option<User>> {
    if let Some(u) = sqlx::query_as("SELECT * FROM users WHERE public_front = 1 LIMIT 1")
        .fetch_optional(pool)
        .await?
    {
        return Ok(Some(u));
    }
    sqlx::query_as("SELECT * FROM users LIMIT 1")
        .fetch_optional(pool)
        .await
}

/// Laravel's `bcrypt()`: cost 10 with the `$2y$` prefix, so Heimdall can verify it.
pub fn hash_password(password: &str) -> anyhow::Result<String> {
    Ok(bcrypt::hash_with_result(password, 10)?.format_for_version(bcrypt::Version::TwoY))
}
