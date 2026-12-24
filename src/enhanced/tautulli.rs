//! `SupportedApps\Tautulli`: stream count from `api/v2?cmd=get_activity`.

use reqwest::Method;

use super::{BoxFut, EnhancedApp, Field, Stats, Upstream, esc};
use crate::view::php_string;

pub struct Tautulli;

impl Tautulli {
    fn url(up: &Upstream, cmd: &str) -> String {
        let base = up.url("api/v2");
        match reqwest::Url::parse_with_params(
            &base,
            [("apikey", up.get("apikey")), ("cmd", cmd.to_string())],
        ) {
            Ok(u) => u.into(),
            Err(_) => base,
        }
    }
}

impl EnhancedApp for Tautulli {
    fn appid(&self) -> &'static str {
        "93ce76191583a25ac33c1918c5ad0b8a5f260451"
    }

    fn name(&self) -> &'static str {
        "Tautulli"
    }

    fn fields(&self) -> &'static [Field] {
        &[
            Field::OverrideUrl,
            Field::Password("apikey", "app.apps.apikey"),
        ]
    }

    fn test<'a>(&'a self, up: &'a Upstream) -> BoxFut<'a, String> {
        Box::pin(async move {
            let (reply, mut status) = up.app_test(&Self::url(up, "arnold")).await;
            if let Some(r) = reply.filter(|r| r.status == 200)
                && let Some(err) = r.json().and_then(|j| j.get("error").map(php_string))
                && !err.is_empty()
            {
                status = format!("Failed: {err}");
            }
            status
        })
    }

    fn livestats<'a>(&'a self, up: &'a Upstream) -> BoxFut<'a, anyhow::Result<Stats>> {
        Box::pin(async move {
            let req = up.request(Method::GET, &Self::url(up, "get_activity"));
            let reply = up
                .send(req)
                .await
                .ok_or_else(|| anyhow::anyhow!("Tautulli unreachable"))?;
            // A refused or malformed reply is an error (empty tile), not "0 streams".
            anyhow::ensure!(reply.status == 200, "Tautulli answered {}", reply.status);
            let count = reply
                .json()
                .and_then(|j| j.pointer("/response/data/stream_count").cloned())
                .filter(|v| v.is_number() || v.is_string())
                .map(|v| php_string(&v))
                .ok_or_else(|| anyhow::anyhow!("Tautulli reply has no stream_count"))?;
            Ok(Stats {
                status: "inactive",
                rows: vec![("Stream Count".into(), esc(&count))],
            })
        })
    }
}
