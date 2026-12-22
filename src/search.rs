//! Search providers (`searchproviders.yaml`) and the homepage search form (App\Search::form).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use serde::Deserialize;

use crate::db::settings::Settings;
use crate::state::AppState;
use crate::view::esc;

const DEFAULT_PROVIDERS: &str = include_str!("../assets/searchproviders.yaml");

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Provider {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub url: Option<String>,
    pub method: Option<String>,
    pub target: Option<String>,
    pub query: Option<String>,
    pub autocomplete: Option<String>,
}

type Cached = (PathBuf, Option<(SystemTime, u64)>, Arc<Providers>);

/// Per-`AppState` cache of parsed `searchproviders.yaml`.
#[derive(Default)]
pub struct ProviderCache(Mutex<Option<Cached>>);

/// Standard providers in file order, keyed by their YAML key. Reads
/// `<config>/www/searchproviders.yaml` when present, else Heimdall's default.
/// shortcut: enhanced apps acting as search providers are not listed yet (wave 2).
/// Parsed once per file version: cached by path, modification time and size, so edits apply.
pub fn providers(state: &AppState) -> Arc<Providers> {
    let path = state.config.searchproviders_path();
    let stamp = std::fs::metadata(&path)
        .ok()
        .map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()));
    let mut cache = state.search_providers.0.lock().unwrap();
    if let Some((p, t, list)) = cache.as_ref()
        && *p == path
        && *t == stamp
    {
        return list.clone();
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| DEFAULT_PROVIDERS.to_string());
    let list = Arc::new(parse(&text).unwrap_or_else(|e| {
        tracing::warn!("searchproviders.yaml: {e}; using the default list");
        parse(DEFAULT_PROVIDERS).unwrap_or_default()
    }));
    *cache = Some((path, stamp, list.clone()));
    list
}

pub type Providers = Vec<(String, Provider)>;

fn parse(text: &str) -> Result<Vec<(String, Provider)>, serde_yaml_ng::Error> {
    let map: serde_yaml_ng::Mapping = serde_yaml_ng::from_str(text)?;
    map.into_iter()
        .map(|(k, v)| {
            let key = match k {
                serde_yaml_ng::Value::String(s) => s,
                other => serde_yaml_ng::to_string(&other)?.trim().to_string(),
            };
            Ok((key, serde_yaml_ng::from_value(v)?))
        })
        .collect()
}

/// The search form HTML, or "" when homepage search is off. `p` and `q` are the
/// request's query parameters of the same names.
pub fn form(
    state: &AppState,
    settings: &Settings,
    lang: &str,
    p: Option<&str>,
    q: Option<&str>,
) -> String {
    if !settings.is_true("homepage_search") || !settings.exists("search_provider") {
        return String::new();
    }
    let mut selected = p
        .or(settings.get("search_provider"))
        .unwrap_or("none")
        .to_string();
    if !crate::db::truthy(Some(&selected)) {
        return String::new();
    }
    let providers = providers(state);
    if providers.len() == 1 {
        selected = providers[0].0.clone();
    }
    let i18n = crate::i18n::get();
    let search = i18n.t(lang, "app.settings.search");
    let target = match settings.get("window_target") {
        Some("current") => String::new(),
        t => format!(" target=\"{}\"", esc(t.unwrap_or(""))),
    };
    let mut out = String::from("<div class=\"searchform\">");
    out += &format!("<form action=\"/search\"{target} method=\"get\">");
    out += "<div id=\"search-container\" class=\"input-container\">";
    if providers.len() > 1 {
        out += "<select name=\"provider\">";
        for (key, prov) in providers.iter() {
            let sel = if *key == selected {
                " selected=\"selected\""
            } else {
                ""
            };
            out += &format!(
                "<option value=\"{}\"{sel}>{}</option>",
                esc(key),
                esc(&prov.name)
            );
        }
        out += "</select>";
    } else {
        out += &format!(
            "<input type=\"hidden\" name=\"provider\" value=\"{}\" />",
            esc(&selected)
        );
    }
    out += &format!(
        "<input type=\"text\" name=\"q\" value=\"{}\" class=\"homesearch\" autofocus placeholder=\"{}...\" />",
        esc(q.unwrap_or("")),
        esc(&search)
    );
    out += &format!(
        "<button type=\"submit\">{}</button>",
        esc(&ucwords(&search))
    );
    out += "</div></form></div>";
    out
}

fn ucwords(s: &str) -> String {
    s.split(' ')
        .map(crate::i18n::ucfirst)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_providers_parse_in_order() {
        let p = parse(DEFAULT_PROVIDERS).unwrap();
        let keys: Vec<_> = p.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            ["tiles", "baidu", "bing", "ddg", "google", "startpage"]
        );
        assert_eq!(p[4].1.query.as_deref(), Some("q"));
    }
}
