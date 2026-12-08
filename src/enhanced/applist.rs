//! The public app list (ADR-007, Heimdall's `ProcessApps` / `Application::single`).
//!
//! rdash keeps the list in `applications` (Heimdall caches it in
//! `storage/app/supportedapps.json`). Network failures are logged and ignored.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::db::applications::{self, Application};

/// `config('app.appsource')`.
pub const APPSOURCE: &str = "https://appslist.heimdall.site/";

#[derive(Deserialize)]
pub struct AppList {
    pub apps: Vec<ListApp>,
}

/// An entry of `list.json`; also what `/single/{appid}` and `/appload` print.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct ListApp {
    pub appid: String,
    pub name: String,
    pub website: Option<String>,
    pub license: Option<String>,
    pub description: Option<String>,
    #[serde(default)]
    pub enhanced: bool,
    #[serde(default = "dark")]
    pub tile_background: String,
    pub icon: Option<String>,
    pub sha: Option<String>,
    /// Set by `Application::single()`, not part of list.json.
    #[serde(default)]
    pub class: Option<String>,
}

fn dark() -> String {
    "dark".into()
}

pub fn parse(json: &[u8]) -> serde_json::Result<AppList> {
    serde_json::from_slice(json)
}

/// helper.php `className()`.
pub fn class_name(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// `Application::class()`: `App\SupportedApps\<Name>\<Name>`.
pub fn class_of(name: &str) -> String {
    let n = class_name(name);
    format!("App\\SupportedApps\\{n}\\{n}")
}

/// A list file name that is safe to store under `icons/`.
fn safe_icon(icon: &str) -> Option<&str> {
    let ok = !icon.is_empty()
        && !icon.starts_with('.')
        && icon
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    ok.then_some(icon)
}

/// Downloads `<source>icons/<icon>` to `<www>/icons/<icon>` unless it is already there.
pub async fn download_icon(http: &reqwest::Client, www: &Path, source: &str, icon: &str) {
    let Some(icon) = safe_icon(icon.trim_start_matches("icons/")) else {
        return;
    };
    let dest = www.join("icons").join(icon);
    if dest.exists() {
        return;
    }
    let res = http
        .get(format!("{source}icons/{icon}"))
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status);
    let bytes = match res {
        Ok(r) => r.bytes().await,
        Err(e) => Err(e),
    };
    match bytes {
        Ok(b) => {
            let _ = tokio::fs::create_dir_all(dest.parent().unwrap()).await;
            if let Err(e) = tokio::fs::write(&dest, &b).await {
                tracing::warn!("saving icon {icon}: {e}");
            }
        }
        Err(e) => tracing::warn!("downloading icon {icon}: {e}"),
    }
}

/// `ProcessApps`: refresh `applications` from `<source>list.json` and fetch the icons of
/// apps that items use. Returns the number of apps in the list.
pub async fn sync(
    db: &SqlitePool,
    http: &reqwest::Client,
    www: &Path,
    source: &str,
) -> anyhow::Result<usize> {
    let body = http
        .get(format!("{source}list.json"))
        .timeout(Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let list = parse(&body)?;
    for app in &list.apps {
        applications::upsert(db, &to_row(app)).await?;
    }
    let used: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT appid FROM items WHERE appid IS NOT NULL")
            .fetch_all(db)
            .await?;
    for app in list.apps.iter().filter(|a| used.contains(&a.appid)) {
        if let Some(icon) = &app.icon {
            download_icon(http, www, source, icon).await;
        }
    }
    Ok(list.apps.len())
}

/// `SupportedApps::saveApp()`: the `applications` row for a list entry.
fn to_row(app: &ListApp) -> Application {
    Application {
        appid: app.appid.clone(),
        name: app.name.clone(),
        sha: app.sha.clone(),
        icon: app.icon.as_ref().map(|i| format!("icons/{i}")),
        website: app.website.clone(),
        license: app.license.clone(),
        description: app.description.clone(),
        // Heimdall: "the class implements EnhancedApps"; here: a native port exists.
        enhanced: super::find(&app.appid).is_some(),
        tile_background: app.tile_background.clone(),
        created_at: None,
        updated_at: None,
        class: Some(class_of(&app.name)),
    }
}

/// [`sync`] that only logs failures.
pub async fn sync_logged(db: &SqlitePool, http: &reqwest::Client, www: &Path, source: &str) {
    match sync(db, http, www, source).await {
        Ok(n) => tracing::info!("app list updated: {n} apps"),
        Err(e) => tracing::warn!("app list update failed: {e:#}"),
    }
}

/// Heimdall dispatches `ProcessApps` on boot when `applications` is empty; call once at startup.
pub async fn sync_on_boot(config_dir: PathBuf) {
    let config = crate::config::Config::new(config_dir);
    let Ok(db) = crate::db::open(&config.db_path()).await else {
        return;
    };
    if applications::count(&db).await.unwrap_or(1) > 0 {
        return;
    }
    let http = reqwest::Client::builder()
        .user_agent(concat!("rdash/", env!("CARGO_PKG_VERSION")))
        .build();
    if let Ok(http) = http {
        sync_logged(&db, &http, &config.www_dir(), APPSOURCE).await;
    }
}

/// `Application::single($appid)` from the cached list, as list.json spells it:
/// list apps keep their bare icon file name; private apps (no sha) keep `icons/...`.
pub async fn single(db: &SqlitePool, appid: &str) -> sqlx::Result<Option<ListApp>> {
    Ok(applications::find_by_appid(db, appid).await?.map(|a| {
        let icon = match (&a.sha, a.icon) {
            (Some(_), Some(i)) => Some(i.trim_start_matches("icons/").to_string()),
            (_, i) => i,
        };
        ListApp {
            enhanced: super::find(&a.appid).is_some(),
            class: Some(class_of(&a.name)),
            appid: a.appid,
            name: a.name,
            website: a.website,
            license: a.license,
            description: a.description,
            tile_background: a.tile_background,
            icon,
            sha: a.sha,
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sample_list() {
        let list = parse(include_bytes!("../../tests/fixtures/applist-sample.json")).unwrap();
        assert_eq!(list.apps.len(), 5);
        let t = list.apps.iter().find(|a| a.name == "Tautulli").unwrap();
        assert_eq!(t.appid, "93ce76191583a25ac33c1918c5ad0b8a5f260451");
        assert_eq!(t.icon.as_deref(), Some("tautulli.png"));
        assert_eq!(t.tile_background, "light");
        let row = to_row(t);
        assert!(row.enhanced);
        assert_eq!(row.icon.as_deref(), Some("icons/tautulli.png"));
        assert_eq!(
            row.class.as_deref(),
            Some("App\\SupportedApps\\Tautulli\\Tautulli")
        );
        let ackee = list.apps.iter().find(|a| a.name == "Ackee").unwrap();
        assert!(!to_row(ackee).enhanced);
    }

    #[test]
    fn class_names_like_heimdall() {
        assert_eq!(class_name("Nginx Proxy Manager"), "NginxProxyManager");
        assert_eq!(class_name("AdGuard Home"), "AdGuardHome");
        assert_eq!(class_name("Café-Ünï 2"), "CaféÜnï2");
    }

    #[test]
    fn icon_names_are_sanitised() {
        assert_eq!(safe_icon("tautulli.png"), Some("tautulli.png"));
        assert_eq!(safe_icon("../x.png"), None);
        assert_eq!(safe_icon("a/b.png"), None);
        assert_eq!(safe_icon(".htaccess"), None);
    }
}
