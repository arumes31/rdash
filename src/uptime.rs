//! Availability from ruptime (its `GET /api/uptime` with an API key).
//!
//! Set `RDASH_RUPTIME_URL` (e.g. `http://ruptime:3001`) and `RDASH_RUPTIME_API_KEY`. `GET /uptime.json`
//! then maps the user's items to ruptime monitors: by the host of the item URL, then by name. The key
//! is only sent to ruptime; the browser gets status and uptime per item id.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::auth::AllowPublic;
use crate::db::items::{self, Item};
use crate::state::AppState;
use crate::view::AppError;

/// ruptime is asked at most this often; every dashboard shares the answer.
const TTL: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    pub name: String,
    #[serde(default)]
    pub active: bool,
    pub host: Option<String>,
    /// 0 down, 1 up, 2 pending, 3 maintenance; None before the first check.
    pub status: Option<u8>,
    #[serde(default)]
    pub uptime24h: f64,
    pub ping: Option<f64>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct ItemStatus {
    pub status: &'static str,
    /// 0..=1 over the last 24 hours.
    pub uptime: f64,
    pub ping: Option<f64>,
    pub monitor: String,
}

/// `(url, api key)` when both env vars are set.
pub fn configured() -> Option<(String, String)> {
    let url = std::env::var("RDASH_RUPTIME_URL")
        .ok()
        .filter(|u| !u.is_empty())?;
    let key = std::env::var("RDASH_RUPTIME_API_KEY")
        .ok()
        .filter(|k| !k.is_empty())?;
    Some((url, key))
}

/// When the list was fetched, and the list.
type Cached = Mutex<Option<(Instant, Vec<Monitor>)>>;

fn cache() -> &'static Cached {
    static C: OnceLock<Cached> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// The monitor list, fresh at most [`TTL`] ago. A failed fetch keeps the last good list.
async fn monitors(http: &reqwest::Client, url: &str, key: &str) -> Vec<Monitor> {
    let mut c = cache().lock().await;
    if let Some((at, list)) = c.as_ref()
        && at.elapsed() < TTL
    {
        return list.clone();
    }
    #[derive(Deserialize)]
    struct Reply {
        uptime: Vec<Monitor>,
    }
    let fetched = async {
        let r = http
            .get(format!("{}/api/uptime", url.trim_end_matches('/')))
            .bearer_auth(key)
            .timeout(crate::enhanced::TIMEOUT)
            .send()
            .await
            .ok()?;
        r.error_for_status().ok()?.json::<Reply>().await.ok()
    }
    .await;
    match fetched {
        Some(r) => {
            *c = Some((Instant::now(), r.uptime.clone()));
            r.uptime
        }
        None => {
            // Not logged with the URL in case it carries credentials; retry after the TTL.
            tracing::warn!("ruptime status fetch failed");
            let old = c.as_ref().map(|(_, l)| l.clone()).unwrap_or_default();
            *c = Some((Instant::now(), old.clone()));
            old
        }
    }
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn host(url: &str) -> Option<String> {
    reqwest::Url::parse(url)
        .ok()?
        .host_str()
        .map(str::to_ascii_lowercase)
}

/// The monitor for an item: same host (a same-named one first), else the same name.
/// Paused monitors are skipped.
pub fn pick<'a>(item: &Item, monitors: &'a [Monitor]) -> Option<&'a Monitor> {
    let title = norm(&item.title);
    let live = || monitors.iter().filter(|m| m.active);
    let same_name = |m: &&Monitor| !title.is_empty() && norm(&m.name) == title;
    if let Some(h) = host(&item.url) {
        let mut by_host =
            live().filter(|m| m.host.as_deref().map(str::to_ascii_lowercase) == Some(h.clone()));
        let first = by_host.next();
        if let Some(m) = first.into_iter().chain(by_host).find(same_name).or(first) {
            return Some(m);
        }
    }
    live().find(same_name)
}

pub fn status_of(item: &Item, monitors: &[Monitor]) -> Option<ItemStatus> {
    let m = pick(item, monitors)?;
    Some(ItemStatus {
        status: match m.status {
            Some(0) => "down",
            Some(1) => "up",
            Some(3) => "maintenance",
            _ => "pending",
        },
        uptime: m.uptime24h,
        ping: m.ping,
        monitor: m.name.clone(),
    })
}

/// `GET /uptime.json`: `{ "<item id>": ItemStatus }`, empty when ruptime is not configured.
pub async fn uptime_json(
    State(state): State<AppState>,
    AllowPublic(user): AllowPublic,
) -> Result<Json<HashMap<i64, ItemStatus>>, AppError> {
    let Some((url, key)) = configured() else {
        return Ok(Json(HashMap::new()));
    };
    let list = monitors(&state.http, &url, &key).await;
    // Tags mode shows only pinned apps, so anonymous visitors must not learn about the rest.
    let tags = crate::db::settings::effective(&state.db, user.id)
        .await?
        .get("treat_tags_as")
        == Some("tags");
    let apps = items::apps(&state.db, user.id, tags).await?;
    Ok(Json(
        apps.iter()
            .filter_map(|i| status_of(i, &list).map(|s| (i.id, s)))
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(title: &str, url: &str) -> Item {
        Item {
            id: 1,
            title: title.into(),
            colour: None,
            icon: None,
            url: url.into(),
            description: None,
            pinned: true,
            order: 0,
            deleted_at: None,
            created_at: None,
            updated_at: None,
            item_type: 0,
            user_id: 1,
            class: None,
            appid: None,
            appdescription: None,
            role: None,
        }
    }

    #[test]
    fn keeps_non_ascii_names() {
        let m = [mon("東京", Some("a.example"), Some(1), true)];
        assert!(pick(&item("東京", "https://b.example"), &m).is_some());
    }

    fn mon(name: &str, host: Option<&str>, status: Option<u8>, active: bool) -> Monitor {
        Monitor {
            name: name.into(),
            active,
            host: host.map(Into::into),
            status,
            uptime24h: 0.99,
            ping: Some(12.0),
        }
    }

    #[test]
    fn matches_by_host_then_name() {
        let ms = [
            mon("Cloud web", Some("cloud.example.com"), Some(1), true),
            mon("Cloud", Some("cloud.example.com"), Some(0), true),
            mon("Plex", Some("10.0.0.5"), Some(1), true),
            mon("Grafana", None, Some(3), true),
            mon("Old", Some("old.example.com"), Some(1), false),
        ];
        // Several monitors on one host: the same-named one wins.
        assert_eq!(
            status_of(&item("Cloud", "https://Cloud.example.com/x"), &ms)
                .unwrap()
                .status,
            "down"
        );
        assert_eq!(
            pick(&item("Files", "https://cloud.example.com"), &ms)
                .unwrap()
                .name,
            "Cloud web"
        );
        assert_eq!(
            pick(&item("Media", "http://10.0.0.5:32400/web"), &ms)
                .unwrap()
                .name,
            "Plex"
        );
        // No host match: by name, ignoring case and punctuation.
        assert_eq!(
            status_of(&item("grafana", "https://g.example.com"), &ms)
                .unwrap()
                .status,
            "maintenance"
        );
        // Paused monitors and unknown apps give nothing.
        assert!(pick(&item("Old", "https://old.example.com"), &ms).is_none());
        assert!(pick(&item("Nope", "not a url"), &ms).is_none());
    }

    #[test]
    fn parses_ruptime_reply() {
        let m: Monitor = serde_json::from_str(
            r#"{"id":3,"name":"Plex","type":"http","active":true,"pathName":"Plex","tags":[],"host":"plex.lan",
               "status":null,"lastCheck":null,"ping":null,"uptime24h":1,"uptime30d":1,"avgPing24h":null,"certExpiryDays":null}"#,
        )
        .unwrap();
        assert_eq!(
            (m.status, m.host.as_deref(), m.uptime24h),
            (None, Some("plex.lan"), 1.0)
        );
    }
}
