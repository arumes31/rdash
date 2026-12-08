//! Heimdall's `lang/<code>/app.php`, converted to `assets/lang/<code>.json` by
//! `scripts/import-heimdall.sh` and embedded.

use std::collections::HashMap;
use std::sync::LazyLock;

use rust_embed::Embed;

#[derive(Embed)]
#[folder = "assets/lang/"]
struct LangFiles;

pub struct I18n {
    langs: HashMap<String, HashMap<String, String>>,
}

static I18N: LazyLock<I18n> = LazyLock::new(|| {
    let mut langs = HashMap::new();
    for name in LangFiles::iter() {
        let Some(code) = name.strip_suffix(".json") else {
            continue;
        };
        let file = LangFiles::get(&name).expect("embedded lang file");
        let map: HashMap<String, serde_json::Value> =
            serde_json::from_slice(&file.data).expect("valid lang json");
        let map = map
            .into_iter()
            .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
            .collect();
        langs.insert(code.to_string(), map);
    }
    I18n { langs }
});

pub fn get() -> &'static I18n {
    &I18N
}

impl I18n {
    /// Laravel `__()`: `key` is `app.<name>`; falls back to `en`, then to the key itself.
    pub fn t(&self, lang: &str, key: &str) -> String {
        let Some(short) = key.strip_prefix("app.") else {
            return key.to_string();
        };
        [lang, "en"]
            .iter()
            .find_map(|l| self.langs.get(*l)?.get(short))
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }

    /// `__()` with `:name` replacements (Laravel also applies `:Name` and `:NAME`).
    pub fn t_with(&self, lang: &str, key: &str, replace: &[(&str, &str)]) -> String {
        let mut s = self.t(lang, key);
        for (k, v) in replace {
            s = s.replace(&format!(":{}", k.to_uppercase()), &v.to_uppercase());
            s = s.replace(&format!(":{}", ucfirst(k)), &ucfirst(v));
            s = s.replace(&format!(":{k}"), v);
        }
        s
    }

    pub fn has(&self, lang: &str) -> bool {
        self.langs.contains_key(lang)
    }
}

pub fn ucfirst(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_and_fallback() {
        let i = get();
        assert!(i.has("en") && i.has("de"));
        assert_eq!(i.t("en", "app.dashboard"), "Home dashboard");
        assert_eq!(i.t("xx", "app.dashboard"), "Home dashboard");
        assert_eq!(i.t("en", "app.nope"), "app.nope");
        assert_eq!(i.t("en", "auth.failed"), "auth.failed");
        assert_eq!(
            i.t_with("en", "app.dash.no_apps", &[("link1", "A"), ("link2", "B")]),
            "There are currently no pinned applications, A or B"
        );
    }
}
