//! Search providers (`searchproviders.yaml`) and the homepage search form (App\Search::form).

use serde::Deserialize;

use crate::db::settings::Settings;
use crate::state::AppState;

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

/// Standard providers in file order, keyed by their YAML key. Reads
/// `<config>/www/searchproviders.yaml` when present, else Heimdall's default.
/// shortcut: enhanced apps acting as search providers are not listed yet (wave 2).
pub fn providers(state: &AppState) -> Vec<(String, Provider)> {
    let text = std::fs::read_to_string(state.config.searchproviders_path())
        .unwrap_or_else(|_| DEFAULT_PROVIDERS.to_string());
    parse(&text).unwrap_or_else(|e| {
        tracing::warn!("searchproviders.yaml: {e}; using the default list");
        parse(DEFAULT_PROVIDERS).unwrap_or_default()
    })
}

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

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#039;")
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
        for (key, prov) in &providers {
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
