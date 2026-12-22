//! The public app list (ADR-007, Heimdall's `ProcessApps` / `Application::single`).
//!
//! Like Heimdall, rdash ships the list (`assets/supportedapps.json`, Heimdall's bundled
//! `storage/app/supportedapps.json`) and reads apps from it, so the item form and
//! `/single/{appid}` work offline. A refresh from `appslist.heimdall.site` replaces the
//! in-memory list and upserts it into `applications`; the table otherwise only holds the
//! apps Heimdall saved (and private apps). Network failures are logged and ignored.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::applications::{self, Application};
use crate::state::AppState;
use crate::uploads::{MAX_IMAGE, read_capped};

/// `config('app.appsource')`.
pub const APPSOURCE: &str = "https://appslist.heimdall.site/";
const BUNDLED: &[u8] = include_bytes!("../../assets/supportedapps.json");
const RDOCKR_ICON: &[u8] = include_bytes!("../../assets/icons/rdockr.svg");
/// Largest list.json accepted (the bundled one is ~320 KB).
const MAX_LIST: usize = 10 * 1024 * 1024;
/// Request-triggered refreshes run at most this often.
const MIN_REFRESH: Duration = Duration::from_secs(300);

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
    /// Generic enhanced-app definition some list entries carry; echoed as is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<Value>,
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

/// The list in memory (bundled until a refresh replaces it) and the refresh guard.
pub struct Apps {
    list: RwLock<Arc<Vec<ListApp>>>,
    last_refresh: tokio::sync::Mutex<Option<Instant>>,
}

impl Default for Apps {
    fn default() -> Self {
        let apps = parse(BUNDLED).expect("bundled supportedapps.json").apps;
        Apps {
            list: RwLock::new(Arc::new(sorted(apps))),
            last_refresh: Default::default(),
        }
    }
}

impl Apps {
    pub fn list(&self) -> Arc<Vec<ListApp>> {
        self.list.read().unwrap().clone()
    }

    fn replace(&self, apps: Vec<ListApp>) {
        *self.list.write().unwrap() = Arc::new(sorted(apps));
    }
}

/// `Application::apps()` order.
/// shortcut: case-insensitive, not PHP's natural sort; only "App 2" vs "App 10" differ.
fn sorted(mut apps: Vec<ListApp>) -> Vec<ListApp> {
    apps.sort_by_cached_key(|a| a.name.to_lowercase());
    apps
}

/// helper.php `className()`.
pub fn class_name(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// `Application::class()` / `classFromName()`: `App\SupportedApps\<Name>\<Name>`.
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

/// GET `url` with a size cap; None (logged) on any failure.
async fn fetch(http: &reqwest::Client, url: &str, max: usize) -> Option<Vec<u8>> {
    let res = http
        .get(url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status);
    let body = match res {
        Ok(r) => read_capped(r, max).await,
        Err(e) => {
            tracing::warn!("fetching {url}: {e}");
            return None;
        }
    };
    if body.is_none() {
        tracing::warn!("fetching {url}: failed or larger than {max} bytes");
    }
    body
}

/// Downloads `<source>icons/<icon>` to `<www>/icons/<icon>` unless it is already there.
pub async fn download_icon(http: &reqwest::Client, www: &Path, source: &str, icon: &str) {
    let Some(icon) = safe_icon(icon.trim_start_matches("icons/")) else {
        return;
    };
    let dest = www.join("icons").join(icon);
    if tokio::fs::try_exists(&dest).await.unwrap_or(false) {
        return;
    }
    let Some(b) = fetch(http, &format!("{source}icons/{icon}"), MAX_IMAGE).await else {
        return;
    };
    if crate::uploads::sniff_image(&b, true).is_none() {
        tracing::warn!("icon {icon} is not a valid image");
        return;
    }
    let _ = tokio::fs::create_dir_all(dest.parent().unwrap()).await;
    let tmp = dest.with_extension(format!("{}.tmp", crate::auth::random_token()));
    if let Err(e) = tokio::fs::write(&tmp, &b).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        tracing::warn!("saving icon {icon}: {e}");
        return;
    }
    if let Err(e) = tokio::fs::rename(&tmp, &dest).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        tracing::warn!("saving icon {icon}: {e}");
    }
}

/// `ProcessApps`: replace the list from `<source>list.json`, upsert it into
/// `applications` and fetch the icons of apps that items use. Returns the app count.
pub async fn sync(state: &AppState, source: &str) -> anyhow::Result<usize> {
    let url = format!("{source}list.json");
    let body = fetch(&state.http, &url, MAX_LIST)
        .await
        .ok_or_else(|| anyhow::anyhow!("could not fetch {url}"))?;
    let list = parse(&body)?;
    // One transaction: hundreds of separate commits (an fsync each with Heimdall's rollback
    // journal) would keep the database locked for readers for seconds.
    let mut tx = state.db.begin().await?;
    let mut synced = Vec::with_capacity(list.apps.len());
    for app in list.apps {
        let row = to_row(&app);
        if applications::has_conflict(&mut *tx, &row).await? {
            tracing::warn!(
                appid = %row.appid,
                name = %row.name,
                "skipping conflicting app list entry"
            );
            continue;
        }
        applications::upsert(&mut *tx, &row).await?;
        synced.push(app);
    }
    tx.commit().await?;
    let used: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT appid FROM items WHERE appid IS NOT NULL")
            .fetch_all(&state.db)
            .await?;
    let www = state.config.www_dir();
    for app in synced.iter().filter(|a| used.contains(&a.appid)) {
        if let Some(icon) = &app.icon {
            download_icon(&state.http, &www, source, icon).await;
        }
    }
    let n = synced.len();
    state.apps.replace(synced);
    Ok(n)
}

/// [`sync`] from `appslist.heimdall.site`, one at a time and at most every 5 minutes;
/// only logs failures. Runs on boot (always, so an existing database gets new apps too)
/// and on `check_app_list`.
pub async fn refresh(state: &AppState) {
    // Held during the sync: a concurrent refresh finds it locked and returns.
    let Ok(mut last) = state.apps.last_refresh.try_lock() else {
        return;
    };
    if !due(&mut last) {
        return;
    }
    match sync(state, APPSOURCE).await {
        Ok(n) => tracing::info!("app list updated: {n} apps"),
        Err(e) => tracing::warn!("app list update failed: {e:#}"),
    }
}

/// True (and records the attempt) when the last refresh is [`MIN_REFRESH`] ago or never ran.
fn due(last: &mut Option<Instant>) -> bool {
    if last.is_some_and(|t| t.elapsed() < MIN_REFRESH) {
        return false;
    }
    *last = Some(Instant::now());
    true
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

/// An `applications` row as list.json spells it: list apps keep their bare icon file
/// name; private apps (no sha) keep `icons/...`.
fn from_row(a: Application) -> ListApp {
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
        config: None,
        sha: a.sha,
    }
}

/// Built-in apps shipped by rdash that are absent from Heimdall's public list.
fn builtins() -> Vec<ListApp> {
    vec![ListApp {
        appid: super::rdockr::APPID.into(),
        name: "rdockr".into(),
        website: Some("https://github.com/arumes31/rdockr".into()),
        license: Some("MIT".into()),
        description: Some(
            "Lightweight Docker and Kubernetes management UI, Portainer API compatible.".into(),
        ),
        enhanced: true,
        tile_background: dark(),
        icon: Some("icons/rdockr.svg".into()),
        config: None,
        sha: None,
        class: Some(class_of("rdockr")),
    }]
}

/// True when `icon` names a built-in icon owned by rdash rather than a user upload.
pub fn is_builtin_icon(icon: &str) -> bool {
    matches!(icon.trim_start_matches("icons/"), "rdockr.svg")
}

/// Copies a built-in app icon to `<www>/icons/<icon>` when it is not yet on disk.
pub async fn ensure_builtin_icon(www: &Path, icon: &str) {
    let (file, bytes) = match icon.trim_start_matches("icons/") {
        "rdockr.svg" => ("rdockr.svg", RDOCKR_ICON),
        _ => return,
    };
    let dest = www.join("icons").join(file);
    if tokio::fs::try_exists(&dest).await.unwrap_or(false) {
        return;
    }
    let _ = tokio::fs::create_dir_all(dest.parent().unwrap()).await;
    let tmp = dest.with_extension(format!("{}.tmp", crate::auth::random_token()));
    if let Err(e) = tokio::fs::write(&tmp, bytes).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        tracing::warn!("saving built-in icon {file}: {e}");
        return;
    }
    if let Err(e) = tokio::fs::rename(&tmp, &dest).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        tracing::warn!("saving built-in icon {file}: {e}");
    }
}

/// `Application::single($appid)`: the list entry, built-in apps, else a private app from the
/// database, with its class.
pub async fn single(state: &AppState, appid: &str) -> sqlx::Result<Option<ListApp>> {
    if let Some(app) = state.apps.list().iter().find(|a| a.appid == appid) {
        return Ok(Some(ListApp {
            class: Some(class_of(&app.name)),
            ..app.clone()
        }));
    }
    if let Some(app) = builtins().into_iter().find(|a| a.appid == appid) {
        return Ok(Some(app));
    }
    Ok(applications::find_by_appid(&state.db, appid)
        .await?
        .map(from_row))
}

/// `Application::applist()`: the list merged with built-in apps by name, then private apps from
/// the database.
pub async fn all(state: &AppState) -> sqlx::Result<Vec<ListApp>> {
    let mut apps: Vec<ListApp> = state.apps.list().as_ref().clone();
    for b in builtins() {
        if !apps.iter().any(|a| a.appid == b.appid) {
            apps.push(b);
        }
    }
    apps = sorted(apps);
    let known: HashSet<String> = apps.iter().map(|a| a.appid.clone()).collect();
    for row in applications::all(&state.db).await? {
        if !known.contains(&row.appid) {
            apps.push(from_row(row));
        }
    }
    for a in &mut apps {
        a.class = Some(class_of(&a.name));
    }
    Ok(apps)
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
    fn bundled_list_parses_sorted() {
        let list = Apps::default().list();
        assert!(list.len() > 600);
        assert!(
            list.windows(2)
                .all(|w| w[0].name.to_lowercase() <= w[1].name.to_lowercase())
        );
        let bazarr = list.iter().find(|a| a.name == "Bazarr").unwrap();
        assert!(bazarr.config.is_some());
    }

    #[test]
    fn refreshes_are_spaced_out() {
        let mut last = None;
        assert!(due(&mut last));
        assert!(!due(&mut last));
        last = Instant::now().checked_sub(MIN_REFRESH);
        assert!(due(&mut last));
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
