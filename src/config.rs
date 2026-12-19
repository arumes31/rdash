use std::path::{Path, PathBuf};

/// Paths inside the Heimdall-compatible `/config` volume, and the dashboard layout.
#[derive(Clone, Debug)]
pub struct Config {
    pub config_dir: PathBuf,
    /// The dashboard is the launcher, drawn from the JSON island, rather than Heimdall's tiles
    /// (`RDASH_LAYOUT=tiles`).
    pub launcher: bool,
    /// ruptime's `(url, api key)` (`RDASH_RUPTIME_URL`, `RDASH_RUPTIME_API_KEY`), when both are set.
    pub ruptime: Option<(String, String)>,
    /// Explicit operator-controlled network targets for enhanced apps.
    pub integration_origins: Vec<reqwest::Url>,
    /// Operator opt-in before any saved dashboard JavaScript may run.
    pub allow_admin_js: bool,
}

impl Config {
    pub fn new(config_dir: impl AsRef<Path>) -> Self {
        Self {
            config_dir: config_dir.as_ref().to_path_buf(),
            launcher: crate::launcher::enabled(),
            ruptime: crate::uptime::configured(),
            integration_origins: std::env::var("RDASH_INTEGRATION_ORIGINS")
                .unwrap_or_default()
                .split(',')
                .filter_map(integration_origin)
                .collect(),
            allow_admin_js: std::env::var("RDASH_ALLOW_ADMIN_JS").as_deref() == Ok("true"),
        }
    }

    /// `<config>/www`, Heimdall's storage root (`/storage/*` is served from here).
    pub fn www_dir(&self) -> PathBuf {
        self.config_dir.join("www")
    }

    pub fn db_path(&self) -> PathBuf {
        self.www_dir().join("app.sqlite")
    }

    pub fn key_path(&self) -> PathBuf {
        self.config_dir.join("rdash.key")
    }

    /// Optional user copy of the search providers; the embedded default is used otherwise.
    pub fn searchproviders_path(&self) -> PathBuf {
        self.www_dir().join("searchproviders.yaml")
    }
}

/// Only an HTTP(S) origin, never credentials, path/query or a wildcard.
pub(crate) fn integration_origin(value: &str) -> Option<reqwest::Url> {
    let url = reqwest::Url::parse(value.trim()).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| !host.contains('*'))
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

pub fn listen_addr() -> String {
    std::env::var("RDASH_LISTEN").unwrap_or_else(|_| "0.0.0.0:80".into())
}

pub fn config_dir() -> PathBuf {
    std::env::var("RDASH_CONFIG")
        .unwrap_or_else(|_| "/config".into())
        .into()
}
