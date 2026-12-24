//! Native enhanced apps (ADR-006): Heimdall's `SupportedApps` classes ported to Rust.
//!
//! An app implements [`EnhancedApp`]; adding one = one module plus a line in [`APPS`].
//! Item config stays Heimdall's JSON in `items.description`. Credentials from it are
//! only sent to the upstream app, never to the browser or the log.

pub mod applist;
mod npm;
mod portainer;
mod rdockr;
mod speedtest;
mod tautulli;

use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;
use std::time::Duration;

use askama::Template;
use serde_json::{Map, Value};

use crate::db::items::{Item, php_bool};
pub use crate::view::esc;
use crate::view::php_string;

/// Every upstream request gives up after this long.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// Largest upstream reply read; a bigger one counts as a failed request.
pub(super) const MAX_REPLY: usize = 4 * 1024 * 1024;

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What `livestats()` hands to its `livestats.blade.php`.
pub struct Stats {
    /// `active` makes liveStatRefresh.js poll every 5 s instead of 30 s.
    pub status: &'static str,
    /// `(title, value)` per `<li>`; the value is HTML (callers escape upstream data).
    pub rows: Vec<(String, String)>,
}

/// One input of the ported `config.blade.php`.
pub enum Field {
    /// `config[override_url]`, labelled with the uppercased `app.url`.
    OverrideUrl,
    /// A hidden config item with a fixed value (Portainer's `dataonly`).
    Hidden(&'static str, &'static str),
    /// Text input: key, label (translated when it starts with `app.`).
    Text(&'static str, &'static str),
    /// Password input; never pre-filled.
    /// A secret (`password`, `apikey`): a password input, never echoed back.
    Password(&'static str, &'static str),
    /// Checkbox with a hidden `0` fallback: key, label.
    Toggle(&'static str, &'static str),
    /// Multiple select `config[key][]`: key, label, (value, label) options.
    Multi(
        &'static str,
        &'static str,
        &'static [(&'static str, &'static str)],
    ),
}

/// A Heimdall `SupportedApps\<Name>` class that implements `EnhancedApps`.
pub trait EnhancedApp: Sync {
    /// The `appid` of app.json / `items.appid` / `applications.appid`.
    fn appid(&self) -> &'static str;
    /// Class name (`className($name)`), e.g. `NginxProxyManager`.
    fn name(&self) -> &'static str;
    /// The inputs of `config.blade.php`, in order.
    fn fields(&self) -> &'static [Field];
    /// `test()`: the message `POST /test_config` answers with.
    fn test<'a>(&'a self, up: &'a Upstream) -> BoxFut<'a, String>;
    /// `livestats()`; an error becomes the inactive empty tile.
    fn livestats<'a>(&'a self, up: &'a Upstream) -> BoxFut<'a, anyhow::Result<Stats>>;
}

pub static APPS: &[&dyn EnhancedApp] = &[
    &tautulli::Tautulli,
    &speedtest::SpeedtestTracker,
    &npm::NginxProxyManager,
    &portainer::Portainer,
    &rdockr::Rdockr,
];

pub fn find(appid: &str) -> Option<&'static dyn EnhancedApp> {
    APPS.iter().copied().find(|a| a.appid() == appid)
}

pub fn find_by_name(name: &str) -> Option<&'static dyn EnhancedApp> {
    APPS.iter().copied().find(|a| a.name() == name)
}

/// `Item::getconfig()`: the stored JSON plus `url` (override_url wins over the item URL).
pub fn item_config(item: &Item) -> Map<String, Value> {
    let mut c = match item.config() {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let url = destination(&c, &item.url);
    c.insert("url".into(), Value::String(url));
    c
}

/// The URL an app config talks to: its `override_url`, else the item URL. Stored credentials are
/// only ever kept for the destination they were saved for.
pub fn destination(cfg: &Map<String, Value>, item_url: &str) -> String {
    match cfg.get("override_url").map(php_string) {
        Some(o) if !o.is_empty() => o,
        _ => item_url.to_string(),
    }
}

/// Restricted clients: no proxy environment or redirects that could change the
/// destination after it was approved. Preserve optional local self-signed TLS.
fn integration_client(insecure: bool) -> reqwest::Client {
    static VERIFIED: OnceLock<reqwest::Client> = OnceLock::new();
    static INSECURE: OnceLock<reqwest::Client> = OnceLock::new();
    (if insecure { &INSECURE } else { &VERIFIED })
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent(concat!("rdash/", env!("CARGO_PKG_VERSION")))
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .tls_danger_accept_invalid_certs(insecure)
                .build()
                .expect("integration HTTP client")
        })
        .clone()
}

/// An app's config (`$this->config`) plus the HTTP client its requests go through.
pub struct Upstream {
    cfg: Map<String, Value>,
    client: reqwest::Client,
    origins: Vec<reqwest::Url>,
    insecure: bool,
}

/// A finished upstream request (Guzzle with `http_errors => false`).
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
    /// `json_decode($body)`: None when the body is not JSON.
    pub fn json(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }
}

impl Upstream {
    /// `skip_tls` is Heimdall's global `skip_tls_verification` setting.
    pub fn new(cfg: Map<String, Value>, origins: &[reqwest::Url], skip_tls: bool) -> Self {
        let insecure = skip_tls || cfg.get("ignore_tls").is_some_and(php_bool);
        Upstream {
            cfg,
            client: integration_client(insecure),
            origins: origins.to_vec(),
            insecure,
        }
    }

    pub(super) fn is_insecure(&self) -> bool {
        self.insecure
    }

    /// A config value as PHP prints it; empty when missing.
    pub fn get(&self, key: &str) -> String {
        self.cfg.get(key).map(php_string).unwrap_or_default()
    }

    pub fn value(&self, key: &str) -> Option<&Value> {
        self.cfg.get(key)
    }

    /// `normaliseurl($this->config->url) . $endpoint`.
    pub fn url(&self, endpoint: &str) -> String {
        format!("{}/{endpoint}", self.get("url").trim_end_matches('/'))
    }

    pub fn request(&self, method: reqwest::Method, url: &str) -> reqwest::RequestBuilder {
        self.client.request(method, url).timeout(TIMEOUT)
    }

    /// Only http(s) URLs without embedded credentials on an operator-approved exact origin.
    pub(super) fn permits(&self, url: &reqwest::Url) -> bool {
        matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none()
            && self
                .origins
                .iter()
                .any(|origin| origin.origin() == url.origin())
    }

    /// `execute()`: None when the request failed (Heimdall returns null and logs).
    /// Only operator-approved exact origins are fetched; URLs may carry API
    /// keys, so neither the URL nor transport errors are logged.
    pub async fn send(&self, req: reqwest::RequestBuilder) -> Option<Reply> {
        let req = req.build().ok()?;
        if !self.permits(req.url()) {
            return None;
        }
        let res = self.client.execute(req).await.ok()?;
        let status = res.status().as_u16();
        let body = crate::uploads::read_capped(res, MAX_REPLY).await?;
        Some(Reply { status, body })
    }

    /// `appTest($url)`: `(reply, status message)`.
    pub async fn app_test(&self, url: &str) -> (Option<Reply>, String) {
        if self.get("url").is_empty() {
            return (None, "No URL has been specified".into());
        }
        let Some(r) = self.send(self.request(reqwest::Method::GET, url)).await else {
            return (None, "General error connecting with API".into());
        };
        let status = match r.status {
            200 => "Successfully communicated with the API".into(),
            401 => "Failed: Invalid credentials".into(),
            404 => {
                "Failed: Please make sure your URL is correct and that there is a trailing slash"
                    .into()
            }
            c => format!("Something went wrong... Code: {c}"),
        };
        (Some(r), status)
    }
}

/// A config key that holds a secret (`password`, `apikey`, `token`, `client_secret`, `api_key`, ...),
/// also in configs Heimdall wrote for apps rdash has no native port of. Secrets are never sent to the
/// browser or exported, and are kept on edit only for the destination they were saved for.
pub fn is_secret(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    ["pass", "token", "secret", "apikey", "api_key", "api-key"]
        .iter()
        .any(|s| k.contains(s))
        || k.ends_with("key")
}

/// Item config JSON without its secrets (ADR-006): what `/appload` and `/api/item` hand out.
/// Text that is not a JSON object, or has no secret, is unchanged.
pub fn strip_password(desc: &str) -> String {
    match serde_json::from_str::<Value>(desc) {
        Ok(Value::Object(mut m)) if m.keys().any(|k| is_secret(k)) => {
            m.retain(|k, _| !is_secret(k));
            Value::Object(m).to_string()
        }
        _ => desc.to_string(),
    }
}

/// PHP `number_format($n, $decimals)`: half away from zero, `,` thousands, `.` decimals.
pub fn number_format(n: f64, decimals: usize) -> String {
    let p = 10f64.powi(decimals as i32);
    let s = format!("{:.*}", decimals, (n.abs() * p).round() / p);
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    let sign = if n < 0.0 && s.chars().any(|c| c.is_ascii_digit() && c != '0') {
        "-"
    } else {
        ""
    };
    if frac.is_empty() {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped}.{frac}")
    }
}

/// A JSON number or numeric string as f64 (PHP's loose numeric conversion).
pub fn as_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

#[derive(Template)]
#[template(path = "enhanced/livestats.html")]
struct LivestatsTemplate<'a> {
    rows: &'a [(String, String)],
}

/// Renders `livestats.blade.php`.
pub fn render_stats(stats: &Stats) -> String {
    LivestatsTemplate { rows: &stats.rows }
        .render()
        .unwrap_or_default()
}

/// One rendered input of the config form.
struct FieldView {
    kind: &'static str,
    key: &'static str,
    label: String,
    placeholder: String,
    value: String,
    checked: bool,
    options: Vec<(&'static str, &'static str, bool)>,
}

#[derive(Template)]
#[template(path = "enhanced/config.html")]
struct ConfigTemplate {
    config: String,
    optional: String,
    enable: String,
    enabled: bool,
    fields: Vec<FieldView>,
}

/// The app's config form, filled from `item` like Heimdall does (stored passwords are
/// never echoed; other values, API keys included, are, as in Heimdall). None when the
/// app has no native enhanced implementation.
pub fn config_form_lang(appid: &str, item: Option<&Item>, lang: &str) -> Option<String> {
    let app = find(appid)?;
    let t = |k: &str| crate::i18n::get().t(lang, k);
    let cfg = item.map(item_config).unwrap_or_default();
    let get = |k: &str| cfg.get(k).map(php_string).unwrap_or_default();
    let fields = app
        .fields()
        .iter()
        .map(|f| {
            let mut v = FieldView {
                kind: "text",
                key: "",
                label: String::new(),
                placeholder: String::new(),
                value: String::new(),
                checked: false,
                options: vec![],
            };
            match f {
                Field::OverrideUrl => {
                    v.kind = "url";
                    v.key = "override_url";
                    v.label = t("app.url").to_uppercase();
                    v.placeholder = t("app.apps.override");
                    v.value = get("override_url");
                }
                Field::Hidden(k, val) => {
                    v.kind = "hidden";
                    v.key = k;
                    v.value = val.to_string();
                }
                Field::Text(k, label) => {
                    v.key = k;
                    v.label = t(label);
                    v.placeholder = v.label.clone();
                    v.value = get(k);
                }
                Field::Password(k, label) => {
                    v.kind = "password";
                    v.key = k;
                    v.label = t(label);
                    v.placeholder = v.label.clone();
                }
                Field::Toggle(k, label) => {
                    v.kind = "toggle";
                    v.key = k;
                    v.label = t(label);
                    v.checked = cfg.get(*k).is_some_and(php_bool);
                }
                Field::Multi(k, label, opts) => {
                    v.kind = "multi";
                    v.key = k;
                    v.label = t(label);
                    let selected: Vec<String> = match cfg.get(*k) {
                        Some(Value::Array(a)) => a.iter().map(php_string).collect(),
                        _ => vec![],
                    };
                    v.options = opts
                        .iter()
                        .map(|(val, l)| (*val, *l, selected.iter().any(|s| s == val)))
                        .collect();
                }
            }
            v
        })
        .collect();
    ConfigTemplate {
        config: t("app.apps.config"),
        optional: t("app.optional"),
        enable: t("app.apps.enable"),
        enabled: item.is_some_and(Item::enabled),
        fields,
    }
    .render()
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_format_matches_php() {
        assert_eq!(number_format(1234.5, 0), "1,235");
        assert_eq!(number_format(0.5, 0), "1");
        assert_eq!(number_format(999.95, 1), "1,000.0");
        assert_eq!(number_format(1234567.891, 1), "1,234,567.9");
        assert_eq!(number_format(-1234.4, 0), "-1,234");
        assert_eq!(number_format(-0.2, 0), "0");
        assert_eq!(number_format(12.0, 0), "12");
    }

    #[test]
    fn strip_password_keeps_other_text() {
        assert_eq!(
            strip_password(
                r#"{"email":"e","apikey":"k","password":"p","token":"t","client_secret":"s","api_key":"a","enabled":"1"}"#
            ),
            r#"{"email":"e","enabled":"1"}"#
        );
        assert_eq!(strip_password(r#"{"a":"x\/y"}"#), r#"{"a":"x\/y"}"#);
        assert_eq!(strip_password("plain"), "plain");
    }

    #[test]
    fn registry_ids() {
        assert_eq!(
            find("93ce76191583a25ac33c1918c5ad0b8a5f260451").map(|a| a.name()),
            Some("Tautulli")
        );
        assert_eq!(
            find_by_name("NginxProxyManager").map(|a| a.appid()),
            Some("cbfad988a16a9fbcc1812bc206afcc1f73dd36de")
        );
        assert!(find("nope").is_none());
    }
}
