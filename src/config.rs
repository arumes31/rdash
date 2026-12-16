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
}

impl Config {
    pub fn new(config_dir: impl AsRef<Path>) -> Self {
        Self {
            config_dir: config_dir.as_ref().to_path_buf(),
            launcher: crate::launcher::enabled(),
            ruptime: crate::uptime::configured(),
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

pub fn listen_addr() -> String {
    std::env::var("RDASH_LISTEN").unwrap_or_else(|_| "0.0.0.0:80".into())
}

pub fn config_dir() -> PathBuf {
    std::env::var("RDASH_CONFIG")
        .unwrap_or_else(|_| "/config".into())
        .into()
}
