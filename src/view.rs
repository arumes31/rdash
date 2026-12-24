//! Template structs and the data `layouts/app.blade.php` needs on every page.
//!
//! A page template embeds `page: Page` (built with [`Page::load`]) and extends
//! `layouts/app.html`; translate with `{{ page.t("app.key") }}`.

use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};

use crate::auth::{self, Flash, Session};
use crate::db::items::{self, Item};
use crate::db::settings::{self, Settings};
use crate::db::users::{self, User};
use crate::state::AppState;

/// Heimdall version this build is compatible with (asset cache buster, `version` setting).
pub const HEIMDALL_VERSION: &str = "2.8.5";

/// Handler error: logs the cause and answers 500.
#[derive(Debug)]
pub struct AppError(anyhow::Error);

impl AppError {
    pub fn msg(m: &'static str) -> Self {
        AppError(anyhow::anyhow!(m))
    }
}

impl<E: Into<anyhow::Error>> From<E> for AppError {
    fn from(e: E) -> Self {
        AppError(e.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        tracing::error!("{:#}", self.0);
        (StatusCode::INTERNAL_SERVER_ERROR, "Server Error").into_response()
    }
}

/// PHP `htmlspecialchars` (ENT_QUOTES): for HTML built outside askama templates.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#039;"),
            c => out.push(c),
        }
    }
    out
}

/// Laravel's `redirect()`: 302 Found with Symfony's small HTML body. The Location stays
/// as given (relative), so redirects work behind proxies that rewrite `Host`.
pub fn redirect(to: &str) -> Response {
    // `//host` and `/\\host` are other sites to a browser: Referer paths and the intended URL after
    // login come from the request, so they must not become an open redirect.
    let to = match to.as_bytes() {
        [b'/', b'/' | b'\\', ..] => "/",
        _ => to,
    };
    let u = esc(to);
    let body = format!(
        "<!DOCTYPE html>\n<html>\n    <head>\n        <meta charset=\"UTF-8\" />\n        \
         <meta http-equiv=\"refresh\" content=\"0;url='{u}'\" />\n\n        \
         <title>Redirecting to {u}</title>\n    </head>\n    <body>\n        \
         Redirecting to <a href=\"{u}\">{u}</a>.\n    </body>\n</html>"
    );
    (
        StatusCode::FOUND,
        [(axum::http::header::LOCATION, to)],
        Html(body),
    )
        .into_response()
}

pub fn render(t: &impl Template) -> Response {
    match t.render() {
        Ok(html) => Html(html).into_response(),
        Err(e) => AppError::from(e).into_response(),
    }
}

/// One entry of the sidenav pin list.
pub struct PinEntry {
    pub id: i64,
    pub title: String,
    pub active: bool,
}

/// Everything `layouts/app.blade.php` reads (the view composer in AppServiceProvider).
pub struct Page {
    pub lang: String,
    pub settings: Settings,
    pub current_user: User,
    pub csrf_token: String,
    pub flash: Flash,
    /// ` style="background-image: url(storage/...)"` or empty.
    pub alt_bg: String,
    pub trianglify: bool,
    pub trianglify_seed: String,
    /// Heimdall's `enable_auth_admin_controls`; always true without roles mode.
    pub admin_controls: bool,
    pub show_switchuser: bool,
    /// Route name of the page (`dash`, `tags.show`, `login`, ...).
    pub route: &'static str,
    pub open_to_visitor: bool,
    allow_custom_js: bool,
    /// Sidenav pin list (`$all_apps`); None leaves the list out.
    pub pinlist: Option<Vec<PinEntry>>,
    /// `data-tag` on pin list links.
    pub pin_tag: i64,
    pub vite_css: String,
    pub vite_js: String,
}

impl Page {
    pub async fn load(
        state: &AppState,
        session: &Session,
        user: &User,
        route: &'static str,
    ) -> anyhow::Result<Page> {
        let settings = settings::effective(&state.db, user.id).await?;
        let lang = lang_of(&settings);
        let (mut alt_bg, mut trianglify, mut seed) = (String::new(), false, String::new());
        if settings.is_true("trianglify") {
            trianglify = true;
            seed = settings.get("trianglify_seed").unwrap_or("").to_string();
        } else {
            alt_bg = background_style(settings.get("background_image"));
        }
        Ok(Page {
            lang,
            current_user: user.clone(),
            csrf_token: session.csrf_token(),
            flash: session.old_flash(),
            alt_bg,
            trianglify,
            trianglify_seed: seed,
            admin_controls: true,
            show_switchuser: users::count(&state.db).await? > 1,
            route,
            open_to_visitor: auth::is_open_to_visitor(user, session),
            allow_custom_js: state.config.allow_admin_js && auth::can_manage_shared(user, session),
            pinlist: None,
            pin_tag: 0,
            vite_css: crate::assets::vite("resources/assets/sass/app.scss"),
            vite_js: crate::assets::vite("resources/assets/js/index.js"),
            settings,
        })
    }

    pub fn t(&self, key: &str) -> String {
        crate::i18n::get().t(&self.lang, key)
    }

    /// Custom CSS/JS from the settings; never on the login page, where a password is typed.
    pub fn custom_css(&self) -> &str {
        match self.route {
            "login" => "",
            _ => self
                .settings
                .get("custom_css")
                .filter(|css| !css.to_ascii_lowercase().contains("</style"))
                .unwrap_or(""),
        }
    }

    pub fn custom_js(&self) -> &str {
        if self.route == "login" || !self.allow_custom_js {
            return "";
        }
        self.settings.get("custom_js").unwrap_or("")
    }

    /// The trianglify seed as a JavaScript string literal (`<` escaped, so it cannot end the script).
    pub fn trianglify_seed_js(&self) -> String {
        serde_json::to_string(&self.trianglify_seed)
            .unwrap_or_else(|_| "\"\"".into())
            .replace('<', "\\u003C")
    }

    /// The versioned URL of one of rdash's own embedded files.
    pub fn asset(&self, path: &str) -> String {
        crate::assets::versioned(path)
    }
    pub fn version(&self) -> &'static str {
        HEIMDALL_VERSION
    }

    pub fn with_pinlist(mut self, apps: &[Item]) -> Self {
        self.pinlist = Some(
            apps.iter()
                .filter(|a| a.title != "app.dashboard")
                .map(|a| PinEntry {
                    id: a.id,
                    title: a.display_title(&self.lang),
                    active: a.pinned,
                })
                .collect(),
        );
        self
    }
}

/// What `layouts/users.blade.php` reads.
pub struct UsersPage {
    pub lang: String,
    pub csrf_token: String,
    pub flash: Flash,
    pub alt_bg: String,
    pub vite_css: String,
    pub vite_js: String,
}

impl UsersPage {
    pub async fn load(state: &AppState, session: &Session) -> anyhow::Result<Self> {
        let user = match session.current_user_id() {
            Some(id) => users::find(&state.db, id).await?,
            None => None,
        };
        let user = match user {
            Some(u) => Some(u),
            None => users::default_user(&state.db).await?,
        };
        let settings = match &user {
            Some(u) => settings::effective(&state.db, u.id).await?,
            None => Settings::default(),
        };
        let lang = lang_of(&settings);
        let alt_bg = match settings.is_true("trianglify") {
            true => String::new(),
            false => background_style(settings.get("background_image")),
        };
        Ok(UsersPage {
            lang,
            csrf_token: session.csrf_token(),
            flash: session.old_flash(),
            alt_bg,
            vite_css: crate::assets::vite("resources/assets/sass/app.scss"),
            vite_js: crate::assets::vite("resources/assets/js/index.js"),
        })
    }

    pub fn t(&self, key: &str) -> String {
        crate::i18n::get().t(&self.lang, key)
    }
}

/// The empty-dashboard alert message with escaped "add" and "pin" links.
pub fn no_apps(state: &AppState, page: &Page) -> String {
    let link1 = format!(
        "<a href=\"/items/create\">{}</a>",
        esc(&page.t("app.dash.link1"))
    );
    let link2 = format!(
        "<a id=\"pin-item\" href=\"\">{}</a>",
        esc(&page.t("app.dash.link2"))
    );
    state.i18n.t_with(
        &page.lang,
        "app.dash.no_apps",
        &[("link1", &link1), ("link2", &link2)],
    )
}

/// The `style` attribute for an uploaded background, rendered raw. Only an upload path rdash itself
/// writes (`backgrounds/<name>`) is used, so a tampered or imported value cannot inject markup.
fn background_style(bg: Option<&str>) -> String {
    match bg.and_then(|b| b.strip_prefix("backgrounds/")) {
        Some(name)
            if !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) =>
        {
            format!(" style=\"background-image: url(storage/backgrounds/{name})\"")
        }
        _ => String::new(),
    }
}

fn lang_of(settings: &Settings) -> String {
    match settings.get("language") {
        Some(l) if crate::i18n::get().has(l) => l.to_string(),
        _ => "en".into(),
    }
}

/// The `language` setting of the session's current user.
pub async fn language(state: &AppState, session: &Session) -> anyhow::Result<String> {
    let user = match session.current_user_id() {
        Some(id) => users::find(&state.db, id).await?,
        None => None,
    };
    let user = match user {
        Some(u) => Some(u),
        None => users::default_user(&state.db).await?,
    };
    Ok(match user {
        Some(u) => lang_of(&settings::effective(&state.db, u.id).await?),
        None => "en".into(),
    })
}

/// helper.php `title_color()`: text class for a tile background.
pub fn title_color(hex: Option<&str>) -> &'static str {
    let hex: String = hex
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_hexdigit)
        .collect();
    let hex = if hex.len() == 3 {
        hex.chars().flat_map(|c| [c, c]).collect()
    } else {
        hex
    };
    // PHP hexdec(substr()) yields 0 for missing digits.
    let part = |i: usize| {
        hex.get(i..(i + 2).min(hex.len()))
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .unwrap_or(0) as f64
    };
    let brightness = (part(0) * 299.0 + part(2) * 587.0 + part(4) * 114.0) / 1000.0;
    if brightness > 130.0 {
        " black"
    } else {
        " white"
    }
}

/// PHP string conversion of a JSON value as Blade's `{{ }}` would print it.
pub fn php_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => String::new(),
        serde_json::Value::Bool(true) => "1".into(),
        serde_json::Value::Bool(false) => String::new(),
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// A dashboard tile (`item.blade.php`).
pub struct Tile {
    pub id: i64,
    pub title: String,
    pub colour: String,
    pub icon_url: String,
    /// Classes after `item-container`: `$app->droppable . ' ' . $app->getTagClass()`.
    pub classes: String,
    /// ` black` / ` white`
    pub text: &'static str,
    /// `data-dataonly` when the enhanced app is enabled (livestats container shown).
    pub livestats: Option<String>,
    pub link: String,
    pub target: Option<String>,
    pub link_icon: &'static str,
    pub edit_href: String,
    pub appdescription: String,
}

/// Builds tiles; `tags` comes from [`items::tags_by_item`].
pub struct TileBuilder<'a> {
    pub lang: &'a str,
    pub window_target: Option<String>,
    pub tags: std::collections::HashMap<i64, Vec<items::ItemTag>>,
}

impl<'a> TileBuilder<'a> {
    pub async fn load(state: &AppState, page: &'a Page) -> anyhow::Result<TileBuilder<'a>> {
        Ok(TileBuilder {
            lang: &page.lang,
            window_target: page.settings.get("window_target").map(str::to_string),
            tags: items::tags_by_item(&state.db, page.current_user.id).await?,
        })
    }

    pub fn tile(&self, app: &Item) -> Tile {
        let droppable = if app.is_tag() { " droppable" } else { "" };
        let tag_class = items::tag_class(self.tags.get(&app.id).map_or(&[][..], |t| t));
        let target = match self.window_target.as_deref() {
            _ if app.is_tag() => None,
            None | Some("") | Some("current") => None,
            Some(t) => Some(t.to_string()),
        };
        let livestats = app.enabled().then(|| {
            app.config()
                .and_then(|c| c.get("dataonly").map(php_string))
                .unwrap_or_else(|| "0".into())
        });
        Tile {
            id: app.id,
            title: app.display_title(self.lang),
            colour: app.colour.clone().unwrap_or_default(),
            icon_url: app.icon_url(),
            classes: format!("{droppable} {tag_class}"),
            text: title_color(app.colour.as_deref()),
            livestats,
            link: app.link(),
            target,
            link_icon: app.link_icon(),
            edit_href: format!("/{}/{}/edit", app.link_type(), app.id),
            appdescription: app.appdescription.clone().unwrap_or_default(),
        }
    }
}

pub struct Category {
    pub id: i64,
    pub title: String,
    pub link: String,
    pub style: String,
    pub apps: Vec<Tile>,
}

/// `add.blade.php`: the "pin item" tile.
pub struct AddItem {
    pub show: bool,
    pub active: bool,
    pub label: String,
}

/// `sortable.blade.php`; also the body of the pintoggle AJAX response.
#[derive(Template)]
#[template(path = "sortable.html")]
pub struct SortableTemplate {
    pub treat_tags_as: String,
    pub apps: Vec<Tile>,
    pub categories: Vec<Category>,
    pub add: AddItem,
}

pub struct TagEntry {
    pub title: String,
    pub text: &'static str,
    pub colour: String,
    pub tag_url: String,
}

/// `welcome.blade.php` (the dashboard, `ItemController::dash`).
#[derive(Template)]
#[template(path = "welcome.html")]
pub struct DashTemplate {
    pub page: Page,
    pub taglist: Vec<TagEntry>,
    pub default_tag: String,
    pub search_form: String,
    pub has_apps: bool,
    pub no_apps: String,
    pub sortable: SortableTemplate,
    /// ruptime is configured: tiles show availability from `/uptime.json`.
    pub uptime: bool,
    /// Launcher layout: the JSON island for `launcher.js` instead of the tiles.
    pub launcher: Option<String>,
    /// Launcher mode on an empty dashboard: pinning the first app reloads into the launcher
    /// instead of inserting classic tiles.
    pub reload_on_pin: bool,
}

#[derive(Template)]
#[template(path = "auth/login.html")]
pub struct LoginTemplate {
    pub page: Page,
    pub user: User,
}

#[derive(Template)]
#[template(path = "userselect.html")]
pub struct UserSelectTemplate {
    pub page: UsersPage,
    pub users: Vec<User>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_style_takes_only_upload_paths() {
        assert_eq!(
            background_style(Some("backgrounds/aB3_x-1.jpg")),
            " style=\"background-image: url(storage/backgrounds/aB3_x-1.jpg)\""
        );
        for bad in [
            "",
            "backgrounds/",
            "x.jpg",
            "backgrounds/a\"onload=\"alert(1)",
            "backgrounds/../rdash.key",
            "backgrounds/a b.jpg",
        ] {
            assert_eq!(background_style(Some(bad)), "", "{bad}");
        }
        assert_eq!(background_style(None), "");
    }

    #[test]
    fn redirects_to_other_hosts_go_home() {
        for to in ["//evil.example", "/\\evil.example"] {
            let res = redirect(to);
            assert_eq!(res.headers()[axum::http::header::LOCATION], "/", "{to}");
        }
        assert_eq!(
            redirect("/items?x=1").headers()[axum::http::header::LOCATION],
            "/items?x=1"
        );
    }

    #[test]
    fn title_colors() {
        assert_eq!(title_color(Some("#ffffff")), " black");
        assert_eq!(title_color(Some("#161b1f")), " white");
        assert_eq!(title_color(Some("#fff")), " black");
        assert_eq!(title_color(None), " white");
        assert_eq!(title_color(Some("#ffff")), " black");
    }
}
