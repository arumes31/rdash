//! `SupportedApps\NginxProxyManager`: token login, then `api/reports/hosts`.

use anyhow::Context;
use reqwest::Method;
use serde_json::json;

use super::{BoxFut, EnhancedApp, Field, Stats, Upstream, esc};
use crate::view::php_string;

pub struct NginxProxyManager;

impl EnhancedApp for NginxProxyManager {
    fn appid(&self) -> &'static str {
        "cbfad988a16a9fbcc1812bc206afcc1f73dd36de"
    }

    fn name(&self) -> &'static str {
        "NginxProxyManager"
    }

    fn fields(&self) -> &'static [Field] {
        &[
            Field::OverrideUrl,
            Field::Text("email", "Email address"),
            Field::Password("password", "app.apps.password"),
        ]
    }

    fn test<'a>(&'a self, up: &'a Upstream) -> BoxFut<'a, String> {
        Box::pin(async move { up.app_test(&up.url("api")).await.1 })
    }

    fn livestats<'a>(&'a self, up: &'a Upstream) -> BoxFut<'a, anyhow::Result<Stats>> {
        Box::pin(async move {
            let login = up
                .request(Method::POST, &up.url("api/tokens"))
                .header("Accept", "application/json")
                .json(&json!({"identity": up.get("email"), "secret": up.get("password")}));
            let token = up
                .send(login)
                .await
                .filter(|r| (200..300).contains(&r.status))
                .and_then(|r| r.json())
                .and_then(|j| j.get("token").map(php_string))
                .filter(|t| !t.is_empty())
                .context("NPM login failed")?;
            let hosts = up
                .request(Method::GET, &up.url("api/reports/hosts"))
                .header("Accept", "application/json")
                .bearer_auth(token);
            let data = up
                .send(hosts)
                .await
                .filter(|r| (200..300).contains(&r.status))
                .and_then(|r| r.json())
                .context("NPM hosts report failed")?;
            let field = |k: &str| {
                data.get(k)
                    .map(|v| esc(&php_string(v)))
                    .with_context(|| format!("NPM report has no {k}"))
            };
            Ok(Stats {
                status: "inactive",
                rows: vec![
                    ("Proxy Hosts".into(), field("proxy")?),
                    ("Redirection Hosts".into(), field("redirection")?),
                ],
            })
        })
    }
}
