pub mod assets;
pub mod auth;
pub mod config;
pub mod db;
pub mod enhanced;
pub mod i18n;
pub mod launcher;
pub mod routes;
pub mod search;
pub mod state;
pub mod uploads;
pub mod uptime;
pub mod view;

use std::path::Path;
use std::sync::Arc;

use anyhow::Context;
use axum::Router;
use axum::http::{HeaderValue, header};
use axum_extra::extract::cookie::Key;
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

use crate::config::Config;
use crate::state::AppState;

/// Installs ring as rustls' crypto provider; reqwest is built without one (`rustls-no-provider`)
/// so static musl builds need no aws-lc C toolchain. Call before building any reqwest client.
// ring is deprecated in rustls 0.23.48 only for lacking post-quantum key exchange.
#[allow(deprecated)]
pub fn init_tls() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Builds the whole app for a config directory (opens/creates the database).
pub async fn build_app(config_dir: impl AsRef<Path>) -> anyhow::Result<Router> {
    Ok(router(build_state(config_dir).await?))
}

/// The shared state for a config directory (opens/creates the database).
pub async fn build_state(config_dir: impl AsRef<Path>) -> anyhow::Result<AppState> {
    build_state_with(Config::new(config_dir)).await
}

/// The shared state for a given config (tests pick the layout here instead of via the environment).
pub async fn build_state_with(config: Config) -> anyhow::Result<AppState> {
    init_tls();
    let db = db::open(&config.db_path()).await?;
    let revoked = auth::Revoked::load(config.config_dir.join("revoked-sessions.json"));
    Ok(AppState {
        db,
        cookie_key: load_or_create_key(&config.key_path())?,
        config: Arc::new(config),
        i18n: i18n::get(),
        http: reqwest::Client::builder()
            .user_agent(concat!("rdash/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(15))
            .build()?,
        limiter: Default::default(),
        apps: Default::default(),
        revoked: Arc::new(revoked),
        search_providers: Default::default(),
        uptime: Default::default(),
    })
}

/// The HTTP app over a state.
pub fn router(state: AppState) -> Router {
    // The session middleware wraps a router that has only a fallback, so it runs
    // before routing and `_method` spoofing can change which route matches.
    let app = Router::new()
        .fallback_service(routes::router(state.clone()))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::session_middleware,
        ))
        // Laravel's default on every dynamic response.
        .layer(SetResponseHeaderLayer::if_not_present(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-cache, private"),
        ));
    let set =
        |name, value| SetResponseHeaderLayer::if_not_present(name, HeaderValue::from_static(value));
    Router::new()
        .merge(assets::routes().with_state(state))
        .fallback_service(app)
        // No framing by other sites (clickjacking), no MIME sniffing, no full URLs to linked apps.
        // A script CSP is left out: Heimdall's pages and custom JS rely on inline scripts.
        .layer(set(header::X_FRAME_OPTIONS, "SAMEORIGIN"))
        .layer(set(
            header::CONTENT_SECURITY_POLICY,
            "frame-ancestors 'self'",
        ))
        .layer(set(header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(set(header::REFERRER_POLICY, "same-origin"))
        .layer(TraceLayer::new_for_http())
}

/// What [`secure_fresh_admin`] did.
#[derive(Debug, PartialEq)]
pub enum AdminSetup {
    /// The database is in use (more users, a password, or any item): nothing changed.
    InUse,
    /// The password came from `RDASH_ADMIN_PASSWORD`.
    FromEnv,
    /// A random password was written to this owner-only file.
    File(std::path::PathBuf),
}

/// An untouched database (only the seeded `admin`, still without a password, and no items) gets an
/// admin password, so nobody who reaches a new instance can manage it. Checked on every start, so an
/// empty database file or a start that died after creating the schema is covered too.
/// `RDASH_ADMIN_PASSWORD` can also secure an imported passwordless admin; it never
/// changes an existing password. Otherwise only an untouched admin gets an
/// owner-only random password file, never printed in the log.
pub async fn secure_fresh_admin(
    state: &AppState,
    password: Option<String>,
) -> anyhow::Result<AdminSetup> {
    let untouched: bool = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM users) = 1 \
         AND EXISTS(SELECT 1 FROM users WHERE id = 1 AND password IS NULL) \
         AND NOT EXISTS(SELECT 1 FROM items WHERE id != 0)",
    )
    .fetch_one(&state.db)
    .await?;
    let supplied = password.filter(|p| !p.is_empty());
    let lacks_password: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM users WHERE id = 1 AND COALESCE(password, '') = '')",
    )
    .fetch_one(&state.db)
    .await?;
    if !(untouched || lacks_password && supplied.is_some()) {
        return Ok(AdminSetup::InUse);
    }
    let (password, setup) = match supplied {
        Some(p) => (p, AdminSetup::FromEnv),
        None => (
            auth::random_token()[..24].to_string(),
            AdminSetup::File(state.config.config_dir.join("initial-admin-password")),
        ),
    };
    let hash = tokio::task::spawn_blocking({
        let p = password.clone();
        move || db::users::hash_password(&p)
    })
    .await??;
    // The file is written first (a password nobody can read must never reach the database) and
    // goes live only if this start set the password: two starts at once cannot leave a file that
    // does not match.
    let tmp = matches!(setup, AdminSetup::File(_)).then(|| {
        state
            .config
            .config_dir
            .join(format!("initial-admin-password.{}", auth::random_token()))
    });
    if let Some(tmp) = &tmp {
        write_private(tmp, format!("{password}\n").as_bytes())
            .with_context(|| format!("writing {}", tmp.display()))?;
    }
    let set = sqlx::query("UPDATE users SET password = ?, autologin = NULL WHERE id = 1 AND COALESCE(password, '') = ''")
        .bind(&hash)
        .execute(&state.db)
        .await;
    let set = match set {
        Ok(r) => r.rows_affected() == 1,
        Err(e) => {
            if let Some(tmp) = &tmp {
                let _ = std::fs::remove_file(tmp);
            }
            return Err(e.into());
        }
    };
    if !set {
        if let Some(tmp) = &tmp {
            let _ = std::fs::remove_file(tmp);
        }
        return Ok(AdminSetup::InUse);
    }
    if let (AdminSetup::File(path), Some(tmp)) = (&setup, &tmp)
        && let Err(e) = std::fs::rename(tmp, path)
    {
        // Unpublished, the password is lost: undo it (only if still ours), so the next start retries.
        // The temp file goes only once the undo worked; until then it is the password's only copy.
        let undo = sqlx::query("UPDATE users SET password = NULL WHERE id = 1 AND password = ?")
            .bind(&hash)
            .execute(&state.db)
            .await;
        let err = anyhow::Error::new(e).context(format!("writing {}", path.display()));
        return Err(match undo {
            Ok(_) => {
                let _ = std::fs::remove_file(tmp);
                err
            }
            Err(u) => err.context(format!(
                "undoing the admin password failed ({u}); it is in {}",
                tmp.display()
            )),
        });
    }
    Ok(setup)
}

/// The cookie encryption key in `<config>/rdash.key`, generated on first start.
fn load_or_create_key(path: &Path) -> anyhow::Result<Key> {
    match std::fs::read(path) {
        Ok(bytes) => {
            return Key::try_from(bytes.as_slice())
                .context("rdash.key is invalid; delete it to regenerate");
        }
        // Only a missing key is generated: any other read error must not replace it.
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(e).with_context(|| format!("reading {}", path.display()));
        }
        Err(_) => {}
    }
    let key = Key::generate();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Written aside, then linked atomically: a concurrent start never overwrites another's key.
    let tmp = path.with_extension(format!("key.{}.tmp", auth::random_token()));
    let created = write_private(&tmp, key.master()).and_then(|()| {
        #[cfg(unix)]
        {
            match std::fs::hard_link(&tmp, path) {
                Ok(()) => {
                    let _ = std::fs::remove_file(&tmp);
                    Ok(true)
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let _ = std::fs::remove_file(&tmp);
                    Ok(false)
                }
                Err(e) if e.kind() == std::io::ErrorKind::Unsupported => {
                    std::fs::rename(&tmp, path).map(|()| true)
                }
                Err(e) => Err(e),
            }
        }
        #[cfg(not(unix))]
        {
            std::fs::rename(&tmp, path).map(|()| true)
        }
    });
    match created {
        Ok(true) => Ok(key),
        Ok(false) => {
            let bytes =
                std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
            Key::try_from(bytes.as_slice()).context("rdash.key is invalid; delete it to regenerate")
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e).with_context(|| format!("writing {}", path.display()))
        }
    }
}

#[cfg(unix)]
pub(crate) fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?
        .write_all(data)
}

#[cfg(not(unix))]
pub(crate) fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, data)
}
