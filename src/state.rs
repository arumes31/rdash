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
}

impl FromRef<AppState> for Key {
    fn from_ref(state: &AppState) -> Self {
        state.cookie_key.clone()
    }
}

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
        hits.retain(|_, (start, _)| now.duration_since(*start) < window);
        let entry = hits.entry(key.to_string()).or_insert((now, 0));
        if entry.1 >= max {
            return false;
        }
        entry.1 += 1;
        true
    }

    /// True when `key` already used up `max` hits in the current window (does not count).
    pub fn too_many(&self, key: &str, max: u32, window: Duration) -> bool {
        let hits = self.hits.lock().unwrap();
        hits.get(key)
            .is_some_and(|(start, n)| start.elapsed() < window && *n >= max)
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
        assert!(l.too_many("k", 2, w));
        assert!(!l.hit("k", 2, w));
        l.clear("k");
        assert!(l.hit("k", 2, w));
    }
}
