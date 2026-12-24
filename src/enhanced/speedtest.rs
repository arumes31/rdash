//! `SupportedApps\SpeedtestTracker`: the chosen stats of `api/speedtest/latest/`.

use anyhow::Context;
use reqwest::Method;
use serde_json::Value;

use super::{BoxFut, EnhancedApp, Field, Stats, Upstream, as_number, esc, number_format};
use crate::view::php_string;

pub struct SpeedtestTracker;

/// `getAvailableStats()`.
const AVAILABLE: &[(&str, &str)] = &[
    ("ping", "Ping"),
    ("download", "Down"),
    ("upload", "Up"),
    ("created_at", "Time"),
];

/// `formatUsingStat()`; an unparsable time is an error like PHP's DateTime exception.
fn format_stat(stat: &str, v: Option<&Value>) -> anyhow::Result<String> {
    let Some(v) = v.filter(|v| !v.is_null()) else {
        return Ok("N/A".into());
    };
    let num = || as_number(v).map_or_else(|| "0".into(), |n| number_format(n, 0));
    Ok(match stat {
        "download" | "upload" => format!("{}<span>Mbit/s</span>", num()),
        "ping" => format!("{}<span>ms</span>", num()),
        // shortcut: prints the HH:MM written in the timestamp (no time zone conversion,
        // like PHP for a zone-less string); upgrade if Speedtest Tracker sends other formats.
        "created_at" => {
            let s = php_string(v);
            let t = s
                .split(['T', ' '])
                .nth(1)
                .and_then(|t| t.get(..5))
                .filter(|t| t.as_bytes().get(2) == Some(&b':'))
                .context("bad created_at")?;
            esc(t)
        }
        _ => esc(&php_string(v)),
    })
}

impl EnhancedApp for SpeedtestTracker {
    fn appid(&self) -> &'static str {
        "c106a4464d1b08d0e35edb92ddfabae6f9dc765f"
    }

    fn name(&self) -> &'static str {
        "SpeedtestTracker"
    }

    fn fields(&self) -> &'static [Field] {
        &[
            Field::OverrideUrl,
            Field::Multi("availablestats", "Stats to show", AVAILABLE),
        ]
    }

    fn test<'a>(&'a self, up: &'a Upstream) -> BoxFut<'a, String> {
        Box::pin(async move { up.app_test(&up.url("api/speedtest/latest/")).await.1 })
    }

    fn livestats<'a>(&'a self, up: &'a Upstream) -> BoxFut<'a, anyhow::Result<Stats>> {
        Box::pin(async move {
            let req = up.request(Method::GET, &up.url("api/speedtest/latest/"));
            let reply = up
                .send(req)
                .await
                .context("Speedtest Tracker unreachable")?;
            anyhow::ensure!(
                (200..300).contains(&reply.status),
                "Speedtest Tracker answered {}",
                reply.status
            );
            let details = reply.json().context("Speedtest Tracker sent no JSON")?;
            let data = details.get("data").context("no data")?;
            let chosen = up
                .value("availablestats")
                .and_then(Value::as_array)
                .context("no stats chosen")?;
            let mut rows = vec![];
            for stat in chosen.iter().map(php_string) {
                if let Some((_, title)) = AVAILABLE.iter().find(|(k, _)| *k == stat) {
                    rows.push((title.to_string(), format_stat(&stat, data.get(&stat))?));
                }
            }
            Ok(Stats {
                status: "inactive",
                rows,
            })
        })
    }
}
