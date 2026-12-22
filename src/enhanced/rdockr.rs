//! Built-in `rdockr` app: Portainer-compatible `api/auth` + `api/endpoints`, with JWT caching
//! so polling does not flood rdockr's activity log or bcrypt pool.

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use reqwest::Method;
use serde_json::json;

use super::{BoxFut, EnhancedApp, Field, Reply, Stats, Upstream, as_number, esc};

pub const APPID: &str = "c7dd72a3ec37da753afb67bff74d8f0cb3243f80";

const TOKEN_TTL: Duration = Duration::from_secs(600);
const MAX_CACHE: usize = 64;

type CacheKey = (String, String, u64, u64);

static HASHERS: OnceLock<(RandomState, RandomState)> = OnceLock::new();
static TOKENS: OnceLock<Mutex<HashMap<CacheKey, (String, Instant)>>> = OnceLock::new();

fn tokens() -> &'static Mutex<HashMap<CacheKey, (String, Instant)>> {
    TOKENS.get_or_init(Default::default)
}

fn password_digest(password: &str) -> (u64, u64) {
    let (s1, s2) = HASHERS.get_or_init(|| (RandomState::new(), RandomState::new()));
    (s1.hash_one(password), s2.hash_one(password))
}

fn cache_key(up: &Upstream) -> CacheKey {
    let (h1, h2) = password_digest(&up.get("password"));
    (up.url("api/auth"), up.get("username"), h1, h2)
}

fn cached_token(key: &CacheKey) -> Option<String> {
    let mut map = tokens().lock().unwrap_or_else(|e| e.into_inner());
    match map.get(key) {
        Some((jwt, issued_at)) if issued_at.elapsed() < TOKEN_TTL => Some(jwt.clone()),
        Some(_) => {
            map.remove(key);
            None
        }
        None => None,
    }
}

fn store_token(key: CacheKey, jwt: String) {
    let mut map = tokens().lock().unwrap_or_else(|e| e.into_inner());
    if map.len() >= MAX_CACHE {
        map.retain(|_, (_, issued_at)| issued_at.elapsed() < TOKEN_TTL);
        if map.len() >= MAX_CACHE {
            map.clear();
        }
    }
    map.insert(key, (jwt, Instant::now()));
}

fn evict_token(key: &CacheKey) {
    tokens()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(key);
}

pub struct Rdockr;

impl Rdockr {
    async fn login(up: &Upstream) -> Result<String, &'static str> {
        let req = up
            .request(Method::POST, &up.url("api/auth"))
            .json(&json!({"username": up.get("username"), "password": up.get("password")}));
        let reply = up.send(req).await.ok_or("Could not connect to rdockr")?;
        if reply.status == 429 {
            return Err("Too many failed login attempts");
        }
        if !(200..300).contains(&reply.status) {
            return Err("Invalid credentials");
        }
        reply
            .json()
            .and_then(|j| j.get("jwt")?.as_str().map(str::to_string))
            .filter(|t| !t.is_empty())
            .ok_or("Invalid credentials")
    }

    async fn fetch_endpoints(up: &Upstream, token: &str) -> anyhow::Result<Reply> {
        let req = up
            .request(Method::GET, &up.url("api/endpoints"))
            .header("Accept", "application/json")
            .bearer_auth(token);
        up.send(req).await.context("Could not connect to rdockr")
    }
}

impl EnhancedApp for Rdockr {
    fn appid(&self) -> &'static str {
        APPID
    }

    fn name(&self) -> &'static str {
        "rdockr"
    }

    fn fields(&self) -> &'static [Field] {
        &[
            Field::Hidden("dataonly", "1"),
            Field::OverrideUrl,
            Field::Text("username", "app.apps.username"),
            Field::Password("password", "app.apps.password"),
            Field::Toggle("ignore_tls", "Skip TLS verification"),
        ]
    }

    fn test<'a>(&'a self, up: &'a Upstream) -> BoxFut<'a, String> {
        Box::pin(async move {
            let key = cache_key(up);
            match Self::login(up).await {
                Ok(jwt) => {
                    store_token(key, jwt);
                    "Successfully communicated with the API".into()
                }
                Err(e) => {
                    evict_token(&key);
                    e.into()
                }
            }
        })
    }

    fn livestats<'a>(&'a self, up: &'a Upstream) -> BoxFut<'a, anyhow::Result<Stats>> {
        Box::pin(async move {
            let key = cache_key(up);
            let (token, used_cache) = match cached_token(&key) {
                Some(t) => (t, true),
                None => {
                    let t = Self::login(up).await.map_err(anyhow::Error::msg)?;
                    store_token(key.clone(), t.clone());
                    (t, false)
                }
            };
            let mut reply = Self::fetch_endpoints(up, &token).await?;
            // A cached JWT may have been revoked or rotated by a restart; retry login once.
            if reply.status == 401 && used_cache {
                evict_token(&key);
                let fresh = Self::login(up).await.map_err(anyhow::Error::msg)?;
                store_token(key, fresh.clone());
                reply = Self::fetch_endpoints(up, &fresh).await?;
            }
            anyhow::ensure!(
                (200..300).contains(&reply.status),
                "rdockr answered {}",
                reply.status
            );
            let endpoints = reply
                .json()
                .and_then(|j| j.as_array().cloned())
                .context("No endpoints")?;
            if endpoints.is_empty() {
                bail!("No endpoints");
            }
            let (mut snapshotted, mut running, mut stopped, mut unhealthy) =
                (0usize, 0f64, 0f64, 0f64);
            for e in &endpoints {
                let Some(snap) = e
                    .get("Snapshots")
                    .and_then(|s| s.get(0))
                    .filter(|s| s.is_object())
                else {
                    // Kubernetes or newly added environments in rdockr omit Snapshots.
                    continue;
                };
                snapshotted += 1;
                let count = |k: &str| snap.get(k).and_then(as_number).unwrap_or(0.0);
                running += count("RunningContainerCount");
                stopped += count("StoppedContainerCount");
                unhealthy += count("UnhealthyContainerCount");
            }
            if snapshotted == 0 {
                bail!("No snapshots");
            }
            let mut rows = vec![
                ("Running".into(), esc(&running.to_string())),
                ("Stopped".into(), esc(&stopped.to_string())),
            ];
            if unhealthy > 0.0 {
                rows.push(("Unhealthy".into(), esc(&unhealthy.to_string())));
            }
            Ok(Stats {
                status: if running != 0.0 || stopped != 0.0 {
                    "active"
                } else {
                    "inactive"
                },
                rows,
            })
        })
    }
}
