pub mod assets;
pub mod auth;
pub mod config;
pub mod db;
pub mod enhanced;
pub mod hive;
pub mod i18n;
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
    init_tls();
    let config = Config::new(config_dir);
    let db = db::open(&config.db_path()).await?;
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
    Router::new()
        .merge(assets::routes().with_state(state))
        .fallback_service(app)
        .layer(TraceLayer::new_for_http())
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
    // Written aside, then renamed: a failed write never leaves a truncated key behind.
    let tmp = path.with_extension("key.tmp");
    let _ = std::fs::remove_file(&tmp);
    write_private(&tmp, key.master())
        .and_then(|()| std::fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(key)
}

#[cfg(unix)]
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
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
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, data)
}
