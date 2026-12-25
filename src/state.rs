use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::FromRef;
use axum_extra::extract::cookie::Key;
use sqlx::SqlitePool;

use crate::config::Config;
use crate::i18n::I18n;

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub config: Arc<Config>,
    pub cookie_key: Key,
    pub i18n: &'static I18n,
    pub http: reqwest::Client,
    pub limiter: Arc<RateLimiter>,
    pub apps: Arc<crate::enhanced::applist::Apps>,
    pub revoked: Arc<crate::auth::Revoked>,
    pub search_providers: Arc<crate::search::ProviderCache>,
    pub uptime: Arc<crate::uptime::UptimeCache>,
}

impl FromRef<AppState> for Key {
    fn from_ref(state: &AppState) -> Self {
        state.cookie_key.clone()
    }
}

/// Maximum distinct keys tracked by [`RateLimiter`] at once.
const MAX_KEYS: usize = 16_384;
const SWEEP_THRESHOLD: usize = 256;

/// Fixed-window limiter like Laravel's RateLimiter: the window starts at the first hit.
#[derive(Default)]
pub struct RateLimiter {
    hits: Mutex<HashMap<String, (Instant, u32)>>,
}

impl RateLimiter {
    /// Counts a hit for `key` and returns false once `max` hits fell inside `window`.
    pub fn hit(&self, key: &str, max: u32, window: Duration) -> bool {
        let mut hits = self.hits.lock().unwrap();
        let now = Instant::now();
        if let Some((expires, count)) = hits.get_mut(key) {
            if *expires > now {
                if *count >= max {
                    return false;
                }
                *count += 1;
                return true;
            }
            *expires = now + window;
            *count = 1;
            return max > 0;
        }
        if hits.len() >= SWEEP_THRESHOLD {
            hits.retain(|_, (expires, _)| *expires > now);
        }
        // Fail closed for new keys at capacity instead of evicting another caller's live limit.
        if hits.len() >= MAX_KEYS || max == 0 {
            return false;
        }
        hits.insert(key.to_string(), (now + window, 1));
        true
    }

    pub fn clear(&self, key: &str) {
        self.hits.lock().unwrap().remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_blocks_after_max() {
        let l = RateLimiter::default();
        let w = Duration::from_secs(60);
        assert!(l.hit("k", 2, w));
        assert!(l.hit("k", 2, w));
        assert!(!l.hit("k", 2, w));
        l.clear("k");
        assert!(l.hit("k", 2, w));
    }

    #[test]
    fn limiter_keeps_independent_windows_and_caps_size() {
        let l = RateLimiter::default();
        assert!(l.hit("long", 1, Duration::from_secs(60)));
        assert!(l.hit("short", 1, Duration::from_millis(1)));
        std::thread::sleep(Duration::from_millis(5));
        assert!(l.hit("short", 1, Duration::from_secs(60)));
        assert!(!l.hit("long", 1, Duration::from_secs(60)));
        // Filled directly up to the last slot: thousands of hit() calls would each scan the whole map.
        let mut hits = l.hits.lock().unwrap();
        let live = (Instant::now() + Duration::from_secs(60), 1);
        for i in 0..(MAX_KEYS - hits.len() - 1) {
            hits.insert(format!("k{i}"), live);
        }
        drop(hits);
        assert!(l.hit("last", 1, Duration::from_secs(60)));
        assert!(!l.hit("overflow", 1, Duration::from_secs(60)));
        assert!(!l.hit("long", 1, Duration::from_secs(60)));
        assert_eq!(l.hits.lock().unwrap().len(), MAX_KEYS);
    }
}
