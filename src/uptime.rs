//! Availability from ruptime (its `GET /api/uptime` with an API key).
//!
//! Set `RDASH_RUPTIME_URL` (e.g. `http://ruptime:3001`) and `RDASH_RUPTIME_API_KEY`. `GET /uptime.json`
//! then maps the user's items to ruptime monitors: by the host of the item URL, then by name. The key
//! is only sent to ruptime; the browser gets status and uptime per item id.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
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

/// Largest ruptime `/api/uptime` reply accepted.
const MAX_REPLY: usize = 4 * 1024 * 1024;

type Cached = (Instant, String, Vec<Monitor>, bool);

/// Per-`AppState` cache of ruptime's monitor list: `(fetched_at, url, monitors, stale)`.
#[derive(Default)]
pub struct UptimeCache(Mutex<Option<Cached>>);

/// The monitor list, fresh at most [`TTL`] ago, plus whether it is stale after a failed fetch.
/// A failed or oversized fetch keeps the last good list and marks it stale.
async fn monitors(
    cache: &UptimeCache,
    http: &reqwest::Client,
    url: &str,
    key: &str,
) -> (Vec<Monitor>, bool) {
    let mut c = cache.0.lock().await;
    if let Some((at, from, list, stale)) = c.as_ref()
        && from == url
        && at.elapsed() < TTL
    {
        return (list.clone(), *stale);
    }
    #[derive(Deserialize)]
    struct Reply {
        uptime: Vec<Monitor>,
    }
    let mut oversized = false;
    let fetched = async {
        let r = http
            .get(format!("{}/api/uptime", url.trim_end_matches('/')))
            .bearer_auth(key)
            .timeout(crate::enhanced::TIMEOUT)
            .send()
            .await
            .ok()?;
        let r = r.error_for_status().ok()?;
        let Some(body) = crate::uploads::read_capped(r, MAX_REPLY).await else {
            oversized = true;
            return None;
        };
        serde_json::from_slice::<Reply>(&body).ok()
    }
    .await;
    match fetched {
        Some(r) => {
            *c = Some((Instant::now(), url.to_string(), r.uptime.clone(), false));
            (r.uptime, false)
        }
        None => {
            // Not logged with the URL in case it carries credentials; retry after the TTL.
            if oversized {
                tracing::warn!("ruptime status reply failed or exceeded {MAX_REPLY} bytes");
            } else {
                tracing::warn!("ruptime status fetch failed");
            }
            let old = c
                .as_ref()
                .filter(|(_, from, _, _)| from == url)
                .map(|(_, _, l, _)| l.clone())
                .unwrap_or_default();
            *c = Some((Instant::now(), url.to_string(), old.clone(), true));
            (old, true)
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
    reqwest::Url::parse(url).ok()?.host_str().map(|h| {
        h.trim_start_matches('[')
            .trim_end_matches(']')
            .to_ascii_lowercase()
    })
}

/// The monitor for an item: same host (a same-named one first), else the same name.
/// Paused monitors are skipped. `alone`: no other app of the user is on this host. Monitors carry
/// no port, so an app that shares its host (`ip:8989`, `ip:7878`) only matches by name, never
/// another app's monitor.
pub fn pick<'a>(item: &Item, monitors: &'a [Monitor], alone: bool) -> Option<&'a Monitor> {
    let title = norm(&item.title);
    let live = || monitors.iter().filter(|m| m.active);
    let same_name = |m: &&Monitor| !title.is_empty() && norm(&m.name) == title;
    if let Some(h) = host(&item.url) {
        let mut by_host =
            live().filter(|m| m.host.as_deref().map(str::to_ascii_lowercase) == Some(h.clone()));
        let first = by_host.next();
        let fallback = first.filter(|_| alone);
        if let Some(m) = first
            .into_iter()
            .chain(by_host)
            .find(same_name)
            .or(fallback)
        {
            return Some(m);
        }
    }
    live().find(same_name)
}

pub fn status_of(item: &Item, monitors: &[Monitor], alone: bool) -> Option<ItemStatus> {
    let m = pick(item, monitors, alone)?;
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
/// Sets `X-Rdash-Uptime: stale` when serving cached or empty data after a failed/oversized fetch.
pub async fn uptime_json(
    State(state): State<AppState>,
    AllowPublic(user): AllowPublic,
) -> Result<Response, AppError> {
    let Some((url, key)) = &state.config.ruptime else {
        return Ok(Json(HashMap::<i64, ItemStatus>::new()).into_response());
    };
    let (list, stale) = monitors(&state.uptime, &state.http, url, key).await;
    let apps = items::apps(&state.db, user.id, false).await?;
    let mut on_host: HashMap<String, usize> = HashMap::new();
    for h in apps.iter().filter_map(|i| host(&i.url)) {
        *on_host.entry(h).or_default() += 1;
    }
    let alone = |i: &Item| host(&i.url).is_none_or(|h| on_host[&h] == 1);
    // Every dashboard view shows pinned apps only, so anonymous visitors must not learn about the rest.
    let map: HashMap<i64, ItemStatus> = apps
        .iter()
        .filter(|i| i.pinned)
        .filter_map(|i| status_of(i, &list, alone(i)).map(|s| (i.id, s)))
        .collect();
    let mut res = Json(map).into_response();
    if stale {
        res.headers_mut().insert(
            header::HeaderName::from_static("x-rdash-uptime"),
            HeaderValue::from_static("stale"),
        );
    }
    Ok(res)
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
    fn matches_ipv6_literal_host() {
        let m = [mon("Local", Some("::1"), Some(1), true)];
        assert_eq!(host("http://[::1]:8080/x").as_deref(), Some("::1"));
        assert!(pick(&item("Other", "http://[::1]:8080/x"), &m, true).is_some());
    }

    #[test]
    fn keeps_non_ascii_names() {
        let m = [mon("東京", Some("a.example"), Some(1), true)];
        assert!(pick(&item("東京", "https://b.example"), &m, true).is_some());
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
            status_of(&item("Cloud", "https://Cloud.example.com/x"), &ms, true)
                .unwrap()
                .status,
            "down"
        );
        assert_eq!(
            pick(&item("Files", "https://cloud.example.com"), &ms, true)
                .unwrap()
                .name,
            "Cloud web"
        );
        assert_eq!(
            pick(&item("Media", "http://10.0.0.5:32400/web"), &ms, true)
                .unwrap()
                .name,
            "Plex"
        );
        // No host match: by name, ignoring case and punctuation.
        assert_eq!(
            status_of(&item("grafana", "https://g.example.com"), &ms, true)
                .unwrap()
                .status,
            "maintenance"
        );
        // Paused monitors and unknown apps give nothing.
        assert!(pick(&item("Old", "https://old.example.com"), &ms, true).is_none());
        assert!(pick(&item("Nope", "not a url"), &ms, true).is_none());
        // An app that shares its host with another app never takes a differently named monitor.
        assert!(pick(&item("Files", "https://cloud.example.com:8443"), &ms, false).is_none());
        assert_eq!(
            pick(&item("Cloud", "https://cloud.example.com:8443"), &ms, false)
                .unwrap()
                .name,
            "Cloud"
        );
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
