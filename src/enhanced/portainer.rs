//! `SupportedApps\Portainer`: `api/auth`, then container counts from endpoint snapshots.

use anyhow::{Context, bail};
use reqwest::Method;
use serde_json::json;

use super::{BoxFut, EnhancedApp, Field, Stats, Upstream, as_number, esc};

pub struct Portainer;

impl Portainer {
    /// `auth()`: the JWT, or the message Heimdall's exception carries.
    async fn auth(up: &Upstream) -> Result<String, &'static str> {
        let req = up
            .request(Method::POST, &up.url("api/auth"))
            .json(&json!({"username": up.get("username"), "password": up.get("password")}));
        let reply = up.send(req).await.ok_or("Could not connect to Portainer")?;
        if !(200..300).contains(&reply.status) {
            return Err("Invalid credentials");
        }
        reply
            .json()
            .and_then(|j| j.get("jwt")?.as_str().map(str::to_string))
            .filter(|t| !t.is_empty())
            .ok_or("Invalid credentials")
    }
}

impl EnhancedApp for Portainer {
    fn appid(&self) -> &'static str {
        "07b796b3a10eaa8b6f485ed2379187a39400b459"
    }

    fn name(&self) -> &'static str {
        "Portainer"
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
            match Self::auth(up).await {
                Ok(_) => "Successfully communicated with the API".into(),
                Err(e) => e.into(),
            }
        })
    }

    fn livestats<'a>(&'a self, up: &'a Upstream) -> BoxFut<'a, anyhow::Result<Stats>> {
        Box::pin(async move {
            let token = Self::auth(up).await.map_err(anyhow::Error::msg)?;
            let req = up
                .request(Method::GET, &up.url("api/endpoints?limit=100&start=0"))
                .header("Accept", "application/json")
                .bearer_auth(token);
            let reply = up
                .send(req)
                .await
                .context("Could not connect to Portainer")?;
            anyhow::ensure!(
                (200..300).contains(&reply.status),
                "Portainer answered {}",
                reply.status
            );
            let endpoints = reply
                .json()
                .and_then(|j| j.as_array().cloned())
                .context("No endpoints")?;
            if endpoints.is_empty() {
                bail!("No endpoints");
            }
            let (mut running, mut stopped) = (0f64, 0f64);
            let mut seen_snapshot = false;
            for e in &endpoints {
                let Some(snap) = e.get("Snapshots").and_then(|s| s.get(0)) else {
                    continue;
                };
                seen_snapshot = true;
                let count = |k: &str| snap.get(k).and_then(as_number).unwrap_or(0.0);
                running += count("RunningContainerCount");
                stopped += count("StoppedContainerCount");
            }
            anyhow::ensure!(seen_snapshot, "No snapshots");
            Ok(Stats {
                status: if running != 0.0 || stopped != 0.0 {
                    "active"
                } else {
                    "inactive"
                },
                rows: vec![
                    ("Running".into(), esc(&running.to_string())),
                    ("Stopped".into(), esc(&stopped.to_string())),
                ],
            })
        })
    }
}
