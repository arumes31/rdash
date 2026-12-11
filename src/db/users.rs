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

/// Fields UserController writes. `password`/`avatar` None keeps the stored value.
pub struct UserInput<'a> {
    pub username: &'a str,
    pub email: &'a str,
    pub password: Option<String>,
    pub avatar: Option<String>,
    pub autologin: Option<String>,
    pub public_front: bool,
}

pub async fn insert(pool: &SqlitePool, u: &UserInput<'_>) -> sqlx::Result<i64> {
    let res = sqlx::query(
        "INSERT INTO users (username, email, password, avatar, autologin, public_front, \
         created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, datetime('now'), datetime('now'))",
    )
    .bind(u.username)
    .bind(u.email)
    .bind(&u.password)
    .bind(&u.avatar)
    .bind(&u.autologin)
    .bind(u.public_front)
    .execute(pool)
    .await?;
    Ok(res.last_insert_rowid())
}

pub async fn update(pool: &SqlitePool, id: i64, u: &UserInput<'_>) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE users SET username = ?, email = ?, password = COALESCE(?, password), \
         avatar = COALESCE(?, avatar), autologin = ?, public_front = ?, \
         updated_at = datetime('now') WHERE id = ?",
    )
    .bind(u.username)
    .bind(u.email)
    .bind(&u.password)
    .bind(&u.avatar)
    .bind(&u.autologin)
    .bind(u.public_front)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// UserController::destroy: hard-deletes the user's own items (item_tag and
/// setting_user rows cascade), then the user. Returns the uploads (`icons/...`, `avatars/...`,
/// `backgrounds/...`) the user had that nothing references any more, for the caller to remove.
pub async fn delete(pool: &SqlitePool, id: i64) -> sqlx::Result<Vec<String>> {
    let mut tx = pool.begin().await?;
    let files: Vec<String> = sqlx::query_scalar(
        "SELECT avatar FROM users WHERE id = ?1 AND avatar IS NOT NULL \
         UNION SELECT icon FROM items WHERE user_id = ?1 AND icon IS NOT NULL \
         UNION SELECT uservalue FROM setting_user WHERE user_id = ?1 AND uservalue IS NOT NULL \
           AND setting_id IN (SELECT id FROM settings WHERE type = 'image')",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM items WHERE user_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let mut orphans = Vec::new();
    for f in files {
        // Item::icon_url serves `supportedapps/x` as `icons/x`: compare the served paths.
        let used: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM items \
               WHERE REPLACE(icon, 'supportedapps', 'icons') = REPLACE(?1, 'supportedapps', 'icons')) \
             OR EXISTS(SELECT 1 FROM applications \
               WHERE REPLACE(icon, 'supportedapps', 'icons') = REPLACE(?1, 'supportedapps', 'icons')) \
             OR EXISTS(SELECT 1 FROM users WHERE avatar = ?1) \
             OR EXISTS(SELECT 1 FROM setting_user WHERE uservalue = ?1) \
             OR EXISTS(SELECT 1 FROM settings WHERE value = ?1)",
        )
        .bind(&f)
        .fetch_one(&mut *tx)
        .await?;
        if !used {
            orphans.push(f);
        }
    }
    tx.commit().await?;
    Ok(orphans)
}
