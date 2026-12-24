//! ItemController (minus dash/appload/test_config/get_stats/check_app_list), SearchController,
//! ImportController and ItemRestController (`api/item`).
//!
//! `Route::resource('items')`, `/items/{pin,unpin,restore,pintoggle}/...`, `POST /order`,
//! `/items/websitelookup/{url}`, `/search`, `/search/items`, `/search/autocomplete`,
//! `Route::resource('api/item')`, `GET /import`.

use std::collections::HashMap;
use std::time::Duration;

use askama::Template;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::auth::{self, RequireUser, Session};
use crate::db::items::{self, Item, ItemInput, php_bool};
use crate::enhanced::applist::{self, ListApp};
use crate::state::AppState;
use crate::uploads::{self, Blocked, Input, Upload, read_input};
use crate::view::{self, AddItem, AppError, Page, SortableTemplate, TileBuilder, title_color};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/items", get(index).post(store))
        .route("/items/create", get(create))
        .route(
            "/items/{id}",
            get(show).put(update).patch(update).delete(destroy),
        )
        .route("/items/{id}/edit", get(edit))
        .route("/items/pin/{id}", get(pin))
        .route("/items/unpin/{id}", get(unpin))
        .route("/items/restore/{id}", get(restore))
        .route("/items/pintoggle/{id}", get(pintoggle))
        .route("/items/pintoggle/{id}/{ajax}", get(pintoggle))
        .route("/items/pintoggle/{id}/{ajax}/{tag}", get(pintoggle))
        .route("/items/websitelookup/{*url}", get(websitelookup))
        .route("/order", post(set_order))
        .route("/search", get(search))
        .route("/search/items", get(search_items))
        .route("/search/autocomplete", get(autocomplete))
        .route("/api/item", get(api_index).post(api_store))
        .route("/api/item/create", get(api_empty))
        .route(
            "/api/item/{id}",
            get(api_bound)
                .put(api_bound)
                .patch(api_bound)
                .delete(api_bound),
        )
        .route("/api/item/{id}/edit", get(api_bound))
        .route("/import", get(import))
        .layer(DefaultBodyLimit::max(uploads::MAX_BODY))
}

/// PHP `json_encode` with default flags: escaped slashes and `\uXXXX` for non-ASCII.
pub(crate) fn php_json(v: &impl Serialize) -> String {
    let s = serde_json::to_string(v).unwrap_or_else(|_| "null".into());
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '/' => out.push_str("\\/"),
            c if !c.is_ascii() => {
                for u in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// Validation errors as (field, message), in rule order.
pub(crate) type Errors = Vec<(&'static str, String)>;

/// Laravel's failed validation: 422 JSON for AJAX, else back with the errors flashed.
pub(crate) fn invalid(headers: &HeaderMap, session: &Session, errors: Errors) -> Response {
    if auth::expects_json(headers) {
        let mut by_field: Map<String, Value> = Map::new();
        for (f, m) in &errors {
            if let Value::Array(a) = by_field
                .entry(f.to_string())
                .or_insert(Value::Array(vec![]))
            {
                a.push(Value::String(m.clone()));
            }
        }
        let mut message = errors.first().map(|e| e.1.clone()).unwrap_or_default();
        if errors.len() > 1 {
            let n = errors.len() - 1;
            message += &format!(" (and {n} more error{})", if n > 1 { "s" } else { "" });
        }
        let body = serde_json::json!({"message": message, "errors": by_field});
        return (StatusCode::UNPROCESSABLE_ENTITY, axum::Json(body)).into_response();
    }
    session.flash_errors(errors.into_iter().map(|e| e.1).collect());
    back(headers)
}

/// `redirect()->back()`: the Referer's path, else `/`.
pub(crate) fn back(headers: &HeaderMap) -> Response {
    let to = headers
        .get(header::REFERER)
        .and_then(|v| v.to_str().ok())
        .and_then(|r| reqwest::Url::parse(r).ok())
        .map(|u| match u.query() {
            Some(q) => format!("{}?{q}", u.path()),
            None => u.path().to_string(),
        })
        .unwrap_or_else(|| "/".into());
    view::redirect(&to)
}

pub(crate) fn validate_title(input: &Input, errors: &mut Errors) {
    match input.s("title") {
        None => errors.push(("title", "The title field is required.".into())),
        Some(t) if t.chars().count() > 255 => errors.push((
            "title",
            "The title field must not be greater than 255 characters.".into(),
        )),
        _ => {}
    }
}

/// The `image` rule on `file`; returns the sniffed extension of a valid upload.
pub(crate) fn validate_file<'a>(
    input: &'a Input,
    allow_svg: bool,
    errors: &mut Errors,
) -> Option<(&'a [u8], &'static str)> {
    match input.file("file") {
        None => None,
        Some(Upload::TooBig) => {
            errors.push(("file", "The file failed to upload.".into()));
            None
        }
        Some(Upload::Data(d)) => match uploads::sniff_image(d, allow_svg) {
            Some(ext) => Some((d, ext)),
            None => {
                errors.push(("file", "The file field must be an image.".into()));
                None
            }
        },
    }
}

/// An existing item as form fields, the base an update starts from.
pub(crate) fn input_of(item: &Item) -> ItemInput {
    ItemInput {
        title: item.title.clone(),
        colour: item.colour.clone(),
        icon: item.icon.clone(),
        url: item.url.clone(),
        description: item.description.clone(),
        pinned: item.pinned,
        item_type: item.item_type,
        user_id: item.user_id,
        class: item.class.clone(),
        appid: item.appid.clone(),
        appdescription: item.appdescription.clone(),
        role: item.role.clone(),
    }
}

/// Eloquent mass assignment of the fillable columns present in the request.
pub(crate) fn fill(input: &Input, mut it: ItemInput) -> ItemInput {
    let set = |k: &str, old: &mut Option<String>| {
        if input.has(k) {
            *old = input.s(k);
        }
    };
    if input.has("title") {
        it.title = input.s("title").unwrap_or_default();
    }
    if input.has("url") {
        it.url = input.s("url").unwrap_or_default();
    }
    set("colour", &mut it.colour);
    set("icon", &mut it.icon);
    // A display URL (`/storage/icons/x.png`) sent back as the icon is stored as its key.
    if let Some(key) = it.icon.as_deref().and_then(|i| i.strip_prefix("/storage/")) {
        it.icon = Some(key.to_string());
    }
    set("description", &mut it.description);
    set("class", &mut it.class);
    set("appid", &mut it.appid);
    set("appdescription", &mut it.appdescription);
    set("role", &mut it.role);
    if let Some(p) = input.map.get("pinned") {
        it.pinned = php_bool(p);
    }
    it
}

/// Item::checkConfig: PHP `empty()` config is null.
fn check_config(v: Option<&Value>) -> Option<Value> {
    match v? {
        Value::Null | Value::Bool(false) => None,
        Value::String(s) if s.is_empty() || s == "0" => None,
        Value::Array(a) if a.is_empty() => None,
        Value::Object(o) if o.is_empty() => None,
        Value::Number(n) if n.as_f64() == Some(0.0) => None,
        other => Some(other.clone()),
    }
}

/// Downloads an icon URL (ItemController::storelogic). `Ok(Ok((path, created)))` reports whether
/// a new file was written (so a failed save can remove it). `Ok(Err(msg))` is the validation message.
async fn download_icon(
    state: &AppState,
    url: &str,
    app: Option<&ListApp>,
) -> anyhow::Result<Result<(String, bool), String>> {
    // The extension of the path, not of a query string (`icon.png?v=2`).
    let path = reqwest::Url::parse(url).map(|u| u.path().to_string());
    let base = path
        .as_deref()
        .unwrap_or(url)
        .rsplit('/')
        .next()
        .unwrap_or("");
    let Some((_, ext)) = base.rsplit_once('.') else {
        return Ok(Err("Icon URL must have a valid file extension.".into()));
    };
    let ext_lower = ext.to_ascii_lowercase();
    // Heimdall names an app's icon after the app list entry, so tiles share one file.
    let app_icon = app
        .filter(|_| url.starts_with(applist::APPSOURCE))
        .and_then(|a| a.icon.as_deref())
        .and_then(|i| i.rsplit('/').next())
        .filter(|n| {
            !n.is_empty()
                && !n.starts_with('.')
                && n.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        });
    // The app's catalog icon already on disk: no download (works offline).
    if let Some(name) = app_icon
        && base == name
        && tokio::fs::metadata(state.config.www_dir().join("icons").join(name))
            .await
            .is_ok_and(|m| m.is_file())
    {
        return Ok(Ok((format!("icons/{name}"), false)));
    }
    let fetched = match uploads::safe_fetch(url, uploads::MAX_IMAGE).await {
        Err(Blocked(m)) => return Ok(Err(format!("Icon URL is not allowed: {m}"))),
        Ok(f) => f,
    };
    let Some(f) = fetched.filter(|f| f.status == reqwest::StatusCode::OK) else {
        return Ok(Err(
            "Icon could not be downloaded from the given URL.".into()
        ));
    };
    let allowed =
        ["jpg", "jpeg", "png", "bmp", "gif", "svg", "webp", "ico"].contains(&ext_lower.as_str());
    let Some(sniffed) = uploads::sniff_image(&f.body, ext_lower == "svg").filter(|_| allowed)
    else {
        return Ok(Err("Icon must be an image.".into()));
    };
    if let Some(name) = app_icon {
        let dir = state.config.www_dir().join("icons");
        let path = dir.join(name);
        if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
            tokio::fs::create_dir_all(&dir).await?;
            let tmp = dir.join(format!(".{}.tmp", auth::random_token()));
            tokio::fs::write(&tmp, &f.body).await?;
            if let Err(e) = tokio::fs::rename(&tmp, &path).await {
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err(e.into());
            }
            return Ok(Ok((format!("icons/{name}"), true)));
        }
        return Ok(Ok((format!("icons/{name}"), false)));
    }
    Ok(Ok((
        uploads::store_image(&state.config, "icons", &f.body, sniffed).await?,
        true,
    )))
}

/// Tag ids from `tags[]` that are tags the user can see (sync() would fail on others).
async fn valid_tag_ids(
    state: &AppState,
    user_id: i64,
    tags: Option<&Value>,
) -> anyhow::Result<Vec<i64>> {
    let raw: Vec<Value> = match tags {
        Some(Value::Array(a)) => a.clone(),
        // `tags[0]=3&tags[1]=7`: a PHP indexed array.
        Some(Value::Object(o)) => o.values().cloned().collect(),
        Some(Value::Null) | None => vec![],
        Some(v) => vec![v.clone()],
    };
    let mut ids = Vec::new();
    for v in raw {
        let id = match &v {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.parse().ok(),
            _ => None,
        };
        if let Some(id) = id
            && !ids.contains(&id)
            && items::find(&state.db, user_id, id)
                .await?
                .is_some_and(|t| t.is_tag())
        {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// The `title` and `url` rules of storelogic. Unlike Heimdall, a URL that runs script
/// when followed (`javascript:`, ...) is refused: tiles are shared between users.
fn validate_item(input: &Input, errors: &mut Errors) {
    validate_title(input, errors);
    match input.s("url") {
        None => errors.push(("url", "The url field is required.".into())),
        Some(u) if items::is_active_url(&u) => {
            errors.push(("url", "The url field format is invalid.".into()))
        }
        _ => {}
    }
}

/// ItemController::storelogic: validates, handles the icon, stores the item and its tags.
async fn store_logic(
    state: &AppState,
    user_id: i64,
    input: &Input,
    existing: Option<&Item>,
    tag_names: Option<&Value>,
) -> anyhow::Result<Result<i64, Errors>> {
    let mut errors = Errors::new();
    validate_item(input, &mut errors);
    let upload = validate_file(input, true, &mut errors);
    if !errors.is_empty() {
        return Ok(Err(errors));
    }
    let appid = input.s("appid");
    let application = match appid.as_deref() {
        Some(a) if a != "null" => applist::single(state, a).await?,
        _ => None,
    };

    let mut it = fill(
        input,
        existing.map(input_of).unwrap_or_else(|| ItemInput {
            user_id,
            ..Default::default()
        }),
    );
    it.item_type = items::TYPE_ITEM;
    let mut new_icon_file = None;
    if let Some((data, ext)) = upload {
        let stored = uploads::store_image(&state.config, "icons", data, ext).await?;
        new_icon_file = Some(stored.clone());
        it.icon = Some(stored);
    } else if let Some(url) = input.s("icon").filter(|i| i.starts_with("http")) {
        match download_icon(state, &url, application.as_ref()).await? {
            Ok((path, created)) => {
                if created {
                    new_icon_file = Some(path.clone());
                }
                it.icon = Some(path);
            }
            Err(msg) => return Ok(Err(vec![("file", msg)])),
        }
    }

    if let Some(icon) = it.icon.as_deref() {
        applist::ensure_builtin_icon(&state.config.www_dir(), icon).await;
    }
    uploads::keep_icon_if_missing(&state.config, &mut it.icon, existing).await;
    let mut config = check_config(input.map.get("config"));
    // An edit form does not send stored secrets back: keep them. Heimdall's JS shows "*****" as a
    // password mask and clears it on submit; treat a mask that slipped through the same.
    // Only while the app URL stays the same: a moved item must not send them to the new host.
    if let (Some(item), Some(Value::Object(c))) = (existing, config.as_mut()) {
        let old = crate::enhanced::item_config(item);
        let same_host =
            old.get("url").map(view::php_string) == Some(crate::enhanced::destination(c, &it.url));
        for (k, v) in c.iter_mut() {
            let blank = v.is_null() || v.as_str() == Some("*****");
            if blank && crate::enhanced::is_secret(k) {
                *v = old
                    .get(k)
                    .filter(|_| same_host)
                    .cloned()
                    .unwrap_or(Value::Null);
            }
        }
    }
    it.class = match (appid.as_deref(), &application) {
        (Some(a), Some(app)) if a != "null" => app.class.clone(),
        _ => None,
    };
    it.description = match existing {
        // No config sent for the same app (a tile rdash has no config form for): keep the
        // stored one rather than wiping config Heimdall wrote.
        Some(item)
            if !input.has("config")
                && (item.appid == it.appid || (item.class.is_some() && item.class == it.class)) =>
        {
            // ...without its password once the item points somewhere else.
            match item.config() {
                Some(Value::Object(c))
                    if crate::enhanced::destination(&c, &it.url)
                        != crate::enhanced::destination(&c, &item.url) =>
                {
                    item.description
                        .as_deref()
                        .map(crate::enhanced::strip_password)
                }
                _ => item.description.clone(),
            }
        }
        _ => config.map(|c| php_json(&c)),
    };

    let preset_tags = match tag_names {
        None => valid_tag_ids(state, user_id, input.map.get("tags")).await?,
        Some(_) => Vec::new(),
    };
    // Item, order, new tags (for API imports) and pivots in one transaction: a failing write
    // leaves no half-saved item. None: the item stopped being editable meanwhile.
    let save = async {
        let mut tx = state.db.begin().await?;
        let tags = match tag_names {
            Some(raw) => resolve_tags_tx(&mut tx, user_id, raw).await?,
            None => preset_tags,
        };
        let id = match existing {
            Some(item) => {
                if !items::update(&mut *tx, item.id, &it).await? {
                    return Ok(None);
                }
                item.id
            }
            None => items::insert(&mut *tx, &it).await?,
        };
        if let Some(order) = input.s("order").and_then(|o| o.parse().ok()) {
            items::set_order(&mut *tx, id, it.user_id, order).await?;
        }
        items::set_tags(&mut tx, id, &tags).await?;
        tx.commit().await?;
        Ok::<Option<i64>, anyhow::Error>(Some(id))
    }
    .await;
    let id = match save {
        Ok(Some(id)) => id,
        Ok(None) => {
            if let Some(path) = new_icon_file.as_deref() {
                uploads::remove_replaced(state, Some(path), None).await;
            }
            return Ok(Err(vec![(
                "item",
                "The item is no longer editable.".into(),
            )]));
        }
        Err(e) => {
            if let Some(path) = new_icon_file.as_deref() {
                uploads::remove_replaced(state, Some(path), None).await;
            }
            return Err(e);
        }
    };
    let old_icon = existing.and_then(|i| i.icon.as_deref());
    uploads::remove_replaced(state, old_icon, it.icon.as_deref()).await;
    Ok(Ok(id))
}

// ---------------------------------------------------------------------------
// Pages
// ---------------------------------------------------------------------------

pub(crate) struct ListRow {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub link: String,
    pub tags: String,
}

#[derive(Template)]
#[template(path = "items/list.html")]
struct ListTemplate {
    page: Page,
    apps: Vec<ListRow>,
    trash_count: usize,
}

#[derive(Template)]
#[template(path = "items/trash.html")]
struct TrashTemplate {
    page: Page,
    trash: Vec<ListRow>,
}

async fn index(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Response, AppError> {
    let page = Page::load(&state, &session, &user, "items.index").await?;
    let trash = items::list_trashed(&state.db, user.id, items::TYPE_ITEM).await?;
    let trash: Vec<ListRow> = trash
        .iter()
        .map(|a| row(a, &page.lang, String::new()))
        .collect();
    if crate::db::truthy(q.get("trash").map(String::as_str)) {
        return Ok(view::render(&TrashTemplate { page, trash }));
    }
    let mut apps = Vec::new();
    let mut all_tags = items::tags_by_item(&state.db, user.id).await?;
    for a in items::list_by_type(&state.db, user.id, items::TYPE_ITEM).await? {
        let tags = all_tags
            .remove(&a.id)
            .unwrap_or_default()
            .into_iter()
            // The home tag's title is a translation key (Item::title accessor).
            .map(|t| match t.title.as_str() {
                "app.dashboard" => page.t("app.dashboard"),
                _ => t.title,
            })
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        apps.push(row(&a, &page.lang, tags));
    }
    Ok(view::render(&ListTemplate {
        trash_count: trash.len(),
        page,
        apps,
    }))
}

pub(crate) fn row(a: &Item, lang: &str, tags: String) -> ListRow {
    ListRow {
        id: a.id,
        title: a.display_title(lang),
        url: a.url.clone(),
        link: a.link(),
        tags,
    }
}

struct OptionRow {
    value: String,
    label: String,
    selected: bool,
}

struct Preview {
    colour: String,
    icon_url: String,
    title: String,
    text: &'static str,
    /// `data-dataonly` of the no-livestats container for an enhanced item.
    enhanced: Option<String>,
    target: Option<String>,
    link: String,
    link_icon: &'static str,
}

#[derive(Template)]
#[template(path = "items/form.html")]
struct FormTemplate {
    page: Page,
    item_id: Option<i64>,
    preview: Preview,
    applist: Vec<OptionRow>,
    tags: Vec<OptionRow>,
    title: String,
    colour: String,
    url: String,
    icon: String,
    icon_url: String,
    pinned: bool,
    appdescription: String,
    /// None: empty `#sapconfig`; Some: shown with this sub-form.
    sapconfig: Option<String>,
    autocomplete: String,
}

/// `@json()` inside a `<script>`: HTML-significant characters escaped like JSON_HEX_*.
pub(crate) fn script_json(v: &impl Serialize) -> String {
    php_json(v)
        .replace('<', "\\u003C")
        .replace('>', "\\u003E")
        .replace('&', "\\u0026")
        .replace('\'', "\\u0027")
}

async fn form_page(
    state: &AppState,
    session: &Session,
    user: &crate::db::users::User,
    item: Option<Item>,
) -> Result<Response, AppError> {
    let page = Page::load(
        state,
        session,
        user,
        if item.is_some() {
            "items.edit"
        } else {
            "items.create"
        },
    )
    .await?;
    let apps = applist::all(state).await?;
    let mut appid = item.as_ref().and_then(|i| i.appid.clone());
    if let Some(i) = item
        .as_ref()
        .filter(|i| i.appid.is_none() && i.class.is_some())
    {
        appid = apps
            .iter()
            .find(|a| a.class == i.class)
            .map(|a| a.appid.clone());
    }
    let mut applist = vec![OptionRow {
        value: "null".into(),
        label: "None".into(),
        selected: appid.as_deref() == Some("null"),
    }];
    applist.extend(apps.iter().map(|a| OptionRow {
        value: a.appid.clone(),
        label: a.name.clone(),
        selected: appid.as_deref() == Some(a.appid.as_str()),
    }));
    let autocomplete: Vec<Value> = apps
        .iter()
        .map(|a| serde_json::json!({"label": a.name, "value": a.appid}))
        .collect();

    let current: Vec<i64> = match &item {
        Some(i) => items::tag_ids(&state.db, i.id).await?,
        None => vec![items::DASHBOARD_TAG],
    };
    let mut tags = vec![OptionRow {
        value: "0".into(),
        label: page.t("app.dashboard"),
        selected: current.contains(&0),
    }];
    for t in items::list_by_type(&state.db, user.id, items::TYPE_TAG).await? {
        if t.id != items::DASHBOARD_TAG {
            tags.push(OptionRow {
                value: t.id.to_string(),
                label: t.display_title(&page.lang),
                selected: current.contains(&t.id),
            });
        }
    }

    let target = match page.settings.get("window_target") {
        Some("current") => None,
        t => Some(t.unwrap_or("").to_string()),
    };
    let preview = match &item {
        Some(i) => Preview {
            colour: i.colour.clone().unwrap_or_else(|| "#222".into()),
            icon_url: i.icon_url(),
            title: i.display_title(&page.lang),
            text: title_color(i.colour.as_deref()),
            enhanced: i.description.is_some().then(|| {
                i.config()
                    .and_then(|c| c.get("dataonly").map(view::php_string))
                    .unwrap_or_else(|| "0".into())
            }),
            target: if i.is_tag() { None } else { target },
            link: i.link(),
            link_icon: i.link_icon(),
        },
        None => Preview {
            colour: "#222".into(),
            icon_url: "/img/heimdall-icon-small.png".into(),
            title: String::new(),
            text: title_color(None),
            enhanced: None,
            target,
            link: String::new(),
            link_icon: "fa-arrow-alt-to-right",
        },
    };
    let sapconfig = item.as_ref().filter(|i| i.description.is_some()).map(|i| {
        i.class
            .as_ref()
            .and_then(|_| {
                crate::enhanced::config_form_lang(
                    appid.as_deref().unwrap_or(""),
                    Some(i),
                    &page.lang,
                )
            })
            .unwrap_or_default()
    });
    let tpl = FormTemplate {
        item_id: item.as_ref().map(|i| i.id),
        title: item
            .as_ref()
            .map(|i| i.display_title(&page.lang))
            .unwrap_or_default(),
        colour: item
            .as_ref()
            .map_or(Some("#161b1f".into()), |i| i.colour.clone())
            .unwrap_or_default(),
        url: item.as_ref().map(|i| i.url.clone()).unwrap_or_default(),
        icon: item
            .as_ref()
            .and_then(|i| i.icon.clone())
            .unwrap_or_default(),
        icon_url: preview.icon_url.clone(),
        pinned: item.as_ref().is_none_or(|i| i.pinned),
        appdescription: item
            .as_ref()
            .and_then(|i| i.appdescription.clone())
            .unwrap_or_default(),
        sapconfig,
        autocomplete: script_json(&autocomplete),
        preview,
        applist,
        tags,
        page,
    };
    Ok(view::render(&tpl))
}

async fn create(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
) -> Result<Response, AppError> {
    form_page(&state, &session, &user, None).await
}

async fn edit(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    match items::find(&state.db, user.id, id).await? {
        Some(item) if !item.is_tag() => form_page(&state, &session, &user, Some(item)).await,
        _ => Ok(StatusCode::NOT_FOUND.into_response()),
    }
}

async fn show(RequireUser(_): RequireUser) -> StatusCode {
    StatusCode::OK
}

async fn store(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let input = read_input(&headers, &body).await;
    match store_logic(&state, user.id, &input, None, None).await? {
        Err(errors) => Ok(invalid(&headers, &session, errors)),
        Ok(_) => {
            flash(&state, &session, "app.alert.success.item_created").await?;
            Ok(view::redirect("/"))
        }
    }
}

async fn update(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    Path(id): Path<i64>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let Some(item) = find_editable(&state, &user, &session, id, items::TYPE_ITEM).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let input = read_input(&headers, &body).await;
    match store_logic(&state, user.id, &input, Some(&item), None).await? {
        Err(errors) => Ok(invalid(&headers, &session, errors)),
        Ok(_) => {
            flash(&state, &session, "app.alert.success.item_updated").await?;
            Ok(view::redirect("/"))
        }
    }
}

pub(crate) async fn flash(state: &AppState, session: &Session, key: &str) -> anyhow::Result<()> {
    let lang = view::language(state, session).await?;
    session.flash_success(state.i18n.t(&lang, key));
    Ok(())
}

/// Shared items are visible to everyone but writable only by a signed-in admin.
pub(crate) fn may_write_item(
    item: &Item,
    user: &crate::db::users::User,
    session: &Session,
) -> bool {
    item.id != items::DASHBOARD_TAG
        && (item.user_id == user.id
            || (item.user_id == 0 && auth::can_manage_shared(user, session)))
}

pub(crate) async fn find_editable(
    state: &AppState,
    user: &crate::db::users::User,
    session: &Session,
    id: i64,
    item_type: i64,
) -> sqlx::Result<Option<Item>> {
    let found = items::find(&state.db, user.id, id).await?;
    Ok(found.filter(|i| i.item_type == item_type && may_write_item(i, user, session)))
}

/// `destroy`: soft delete, or permanent with a truthy `force` (trashed rows only).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn delete_item(
    state: &AppState,
    session: &Session,
    user: &crate::db::users::User,
    id: i64,
    item_type: i64,
    headers: &HeaderMap,
    body: &[u8],
    back_to: &str,
) -> Result<Response, AppError> {
    if id == items::DASHBOARD_TAG {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    let input = read_input(headers, body).await;
    if input.map.get("force").is_some_and(php_bool) {
        let trashed = items::find_with_trashed(&state.db, user.id, id)
            .await?
            .filter(|i| i.item_type == item_type && may_write_item(i, user, session));
        // A stale trash page must not delete a row restored meanwhile.
        let Some(trashed) = trashed else {
            return Ok(StatusCode::NOT_FOUND.into_response());
        };
        if !items::force_delete(&state.db, &trashed).await? {
            return Ok(StatusCode::NOT_FOUND.into_response());
        }
        uploads::remove_replaced(state, trashed.icon.as_deref(), None).await;
    } else {
        let Some(item) = find_editable(state, user, session, id, item_type).await? else {
            return Ok(StatusCode::NOT_FOUND.into_response());
        };
        if !items::soft_delete(&state.db, &item).await? {
            return Ok(StatusCode::NOT_FOUND.into_response());
        }
    }
    flash(state, session, "app.alert.success.item_deleted").await?;
    Ok(view::redirect(back_to))
}

async fn destroy(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    Path(id): Path<i64>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    delete_item(
        &state,
        &session,
        &user,
        id,
        items::TYPE_ITEM,
        &headers,
        &body,
        "/items",
    )
    .await
}

pub(crate) async fn restore_item(
    state: &AppState,
    session: &Session,
    user: &crate::db::users::User,
    id: i64,
    item_type: i64,
    back_to: &str,
) -> Result<Response, AppError> {
    let Some(item) = items::find_with_trashed(&state.db, user.id, id)
        .await?
        .filter(|i| {
            i.item_type == item_type && i.deleted_at.is_some() && may_write_item(i, user, session)
        })
    else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    if items::restore(&state.db, &item).await? {
        flash(state, session, "app.alert.success.item_restored").await?;
    }
    Ok(view::redirect(back_to))
}

async fn restore(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    restore_item(&state, &session, &user, id, items::TYPE_ITEM, "/items").await
}

async fn set_pin(
    state: &AppState,
    user: &crate::db::users::User,
    session: &Session,
    id: i64,
    pinned: bool,
) -> Result<Response, AppError> {
    let Some(item) = items::find(&state.db, user.id, id)
        .await?
        .filter(|i| may_write_item(i, user, session))
    else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    if !items::set_pinned(&state.db, &item, pinned).await? {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    Ok(view::redirect("/"))
}

async fn pin(
    State(state): State<AppState>,
    RequireUser(user): RequireUser,
    session: Session,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    set_pin(&state, &user, &session, id, true).await
}

async fn unpin(
    State(state): State<AppState>,
    RequireUser(user): RequireUser,
    session: Session,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    set_pin(&state, &user, &session, id, false).await
}

/// `/items/pintoggle/{id}/{ajax?}/{tag?}`: the AJAX form answers with the tag's sortable.
async fn pintoggle(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    Path(p): Path<HashMap<String, String>>,
) -> Result<Response, AppError> {
    let db = &state.db;
    let Some(item) = (match p.get("id").and_then(|i| i.parse().ok()) {
        Some(id) if id != items::DASHBOARD_TAG => items::find(db, user.id, id).await?,
        _ => None,
    })
    .filter(|i| may_write_item(i, &user, &session)) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    if !crate::db::truthy(p.get("ajax").map(String::as_str)) {
        if !items::toggle_pinned(db, &item).await? {
            return Ok(StatusCode::NOT_FOUND.into_response());
        }
        return Ok(view::redirect("/"));
    }
    // The AJAX answer is the tag's sortable: check the tag before changing anything.
    let tag_id: i64 = p.get("tag").and_then(|t| t.parse().ok()).unwrap_or(0);
    let Some(tag) = items::find(db, user.id, tag_id).await?.filter(Item::is_tag) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    if !items::toggle_pinned(db, &item).await? {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    let page = Page::load(&state, &session, &user, "items.pintoggle").await?;
    let tags_mode = page.settings.get("treat_tags_as") == Some("tags");
    let apps = if tag_id == 0 && tags_mode {
        // What the dashboard shows in Tags mode: every pinned app, whatever its tags.
        items::apps(db, user.id, true).await?
    } else if tag_id == 0 {
        items::dashboard_folders(db, user.id).await?
    } else {
        items::children(db, user.id, tag.id, true).await?
    };
    let tiles = TileBuilder::load(&state, &page).await?;
    Ok(view::render(&SortableTemplate {
        treat_tags_as: String::new(),
        apps: apps.iter().map(|a| tiles.tile(a)).collect(),
        categories: vec![],
        add: AddItem {
            show: page.admin_controls,
            active: true,
            label: page.t("app.dash.pin_item"),
        },
    }))
}

/// `POST /order`: `order[]` ids in their new order (CSRF exempt, as in Heimdall).
async fn set_order(
    State(state): State<AppState>,
    RequireUser(user): RequireUser,
    session: Session,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let input = read_input(&headers, &body).await;
    let ids: Vec<Value> = match input.map.get("order") {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::Object(o)) => o.values().cloned().collect(),
        Some(Value::Null) | None => vec![],
        Some(v) => vec![v.clone()],
    };
    let mut order = Vec::new();
    for (o, v) in ids.iter().filter(|v| !v.is_null()).enumerate() {
        let id = match v {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.parse().ok(),
            _ => None,
        };
        if let Some(id) = id
            && let Some(item) = items::find(&state.db, user.id, id).await?
            && may_write_item(&item, &user, &session)
        {
            order.push((id, item.user_id, o as i64));
        }
    }
    // One transaction: an interrupted or concurrent reorder never leaves a half-written order.
    let mut tx = state.db.begin().await?;
    for (id, owner, o) in order {
        items::set_order(&mut *tx, id, owner, o).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::OK.into_response())
}

/// `/items/websitelookup/{base64 url}` (10 per minute): the page body, for the add form's
/// title and icon discovery. Sent as text/plain and sandboxed, unlike Heimdall, so a
/// fetched page cannot run script in the dashboard's origin.
async fn websitelookup(
    State(state): State<AppState>,
    RequireUser(user): RequireUser,
    Path(url): Path<String>,
) -> Response {
    if !state
        .limiter
        .hit(&format!("lookup|{}", user.id), 10, Duration::from_secs(60))
    {
        return (StatusCode::TOO_MANY_REQUESTS, "Too Many Attempts.").into_response();
    }
    use base64::Engine;
    let cleaned: String = url
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "+/".contains(*c))
        .collect();
    let decoded = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(cleaned.as_bytes())
        .ok()
        .and_then(|b| String::from_utf8(b).ok());
    let Some(target) = decoded.filter(|u| {
        // FILTER_VALIDATE_URL: http(s) needs a host, other schemes only parse.
        reqwest::Url::parse(u).is_ok_and(|p| {
            !matches!(p.scheme(), "http" | "https") || p.host_str().is_some_and(|h| !h.is_empty())
        })
    }) else {
        return (StatusCode::BAD_REQUEST, "Invalid URL format provided.").into_response();
    };
    match uploads::safe_fetch(&target, 5 * 1024 * 1024).await {
        Ok(Some(f)) => (
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/plain; charset=UTF-8"),
                ),
                (
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                ),
                (
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static("sandbox"),
                ),
            ],
            f.body,
        )
            .into_response(),
        Ok(None) => (
            StatusCode::FORBIDDEN,
            "Access to the requested resource is not allowed or the resource is unavailable.",
        )
            .into_response(),
        Err(_) => (
            StatusCode::FORBIDDEN,
            "Access to private or reserved IPs is not allowed.",
        )
            .into_response(),
    }
}

// ---------------------------------------------------------------------------
// SearchController
// ---------------------------------------------------------------------------

/// PHP `urlencode`.
fn php_urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn provider(state: &AppState, key: Option<&str>) -> Option<crate::search::Provider> {
    let key = key?;
    crate::search::providers(state)
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, p)| p.clone())
}

async fn search(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(p) = provider(&state, q.get("provider").map(String::as_str)) else {
        return (StatusCode::NOT_FOUND, "Invalid provider").into_response();
    };
    // Heimdall HTML-escapes the query before URL-encoding it; kept for parity.
    let query = view::esc(q.get("q").map(String::as_str).unwrap_or(""));
    let Some(base) = p.url else {
        return view::redirect("/");
    };
    if query.trim().is_empty() {
        return view::redirect(&base);
    }
    let sep = if base.contains('?') { '&' } else { '?' };
    view::redirect(&format!(
        "{base}{sep}{}={}",
        p.query.as_deref().unwrap_or(""),
        php_urlencode(&query)
    ))
}

/// The titles of an item's tags without the home dashboard tag.
fn other_tags(tags: Option<Vec<items::ItemTag>>) -> Vec<String> {
    tags.unwrap_or_default()
        .into_iter()
        .filter(|t| t.id != items::DASHBOARD_TAG)
        .map(|t| t.title)
        .collect()
}

#[derive(Serialize)]
struct LauncherItem {
    id: i64,
    title: String,
    url: String,
    colour: Option<String>,
    icon: String,
    tags: Vec<String>,
}

async fn search_items(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
) -> Result<Response, AppError> {
    let settings = crate::db::settings::effective(&state.db, user.id).await?;
    let lang = view::language(&state, &session).await?;
    let mut out = Vec::new();
    let mut all_tags = items::tags_by_item(&state.db, user.id).await?;
    for a in items::apps(&state.db, user.id, false).await? {
        // A tag titled like the home tag's translation key prints translated (Item::title accessor).
        let tags = other_tags(all_tags.remove(&a.id))
            .into_iter()
            .map(|t| match t.as_str() {
                "app.dashboard" => state.i18n.t(&lang, "app.dashboard"),
                _ => t,
            })
            .collect();
        out.push(LauncherItem {
            id: a.id,
            title: a.display_title(&lang),
            url: a.link(),
            colour: a.colour.clone(),
            icon: a.icon_url(),
            tags,
        });
    }
    let mut fallback = Value::Null;
    if settings.is_true("homepage_search")
        && let Some(key) = settings.get("search_provider")
        && !matches!(key, "tiles" | "none")
        && let Some(p) = provider(&state, Some(key))
    {
        fallback = serde_json::json!({"provider": key, "name": p.name, "url": "/search"});
    }
    let target = match settings.get("window_target") {
        None | Some("") | Some("current") => "_self".to_string(),
        Some(t) => t.to_string(),
    };
    // Laravel's response()->json: PHP json_encode, escaped slashes and all.
    let body = serde_json::json!({"items": out, "fallback": fallback, "target": target});
    Ok(json_response(php_json(&body)))
}

async fn autocomplete(
    State(state): State<AppState>,
    connect: Option<axum::Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    // Public and each call reaches the search provider: 120 per minute per client.
    let ip = connect
        .map(|c| auth::client_ip(c.0.0.ip(), &headers).to_string())
        .unwrap_or_default();
    if !state
        .limiter
        .hit(&format!("autocomplete|{ip}"), 120, Duration::from_secs(60))
    {
        return (StatusCode::TOO_MANY_REQUESTS, "Too Many Attempts.").into_response();
    }
    let empty = || axum::Json(Value::Array(vec![])).into_response();
    let Some(query) = q.get("q").filter(|s| !s.trim().is_empty()) else {
        return empty();
    };
    let Some(p) = provider(&state, q.get("provider").map(String::as_str)) else {
        return empty();
    };
    let Some(tpl) = p.autocomplete.as_deref() else {
        return empty();
    };
    let url = tpl.replace("{query}", &php_urlencode(query));
    let res = state
        .http
        .get(&url)
        .timeout(Duration::from_secs(5))
        .send()
        .await;
    let Ok(res) = res.and_then(|r| r.error_for_status()) else {
        return empty();
    };
    let Some(body) = uploads::read_capped(res, 1024 * 1024).await else {
        return empty();
    };
    axum::Json(parse_suggestions(&String::from_utf8_lossy(&body), &p.id)).into_response()
}

/// SearchController::parseAutocompleteResponse
fn parse_suggestions(data: &str, provider_id: &str) -> Value {
    if provider_id == "google" {
        if !data.starts_with("<?xml") {
            return Value::Array(vec![]);
        }
        let mut out = Vec::new();
        let mut rest = data;
        while let Some(i) = rest.find("<suggestion data=\"") {
            rest = &rest[i + 18..];
            let Some(end) = rest.find('"') else { break };
            out.push(Value::String(xml_unescape(&rest[..end])));
            rest = &rest[end..];
        }
        return Value::Array(out);
    }
    let json: Value = serde_json::from_str(data).unwrap_or(Value::Null);
    let second = json.get(1).filter(|v| v.is_array()).cloned();
    match provider_id {
        "bing" | "ddg" => second.unwrap_or(Value::Array(vec![])),
        _ => match json {
            Value::Array(_) | Value::Object(_) => second.unwrap_or(json),
            _ => Value::Array(vec![]),
        },
    }
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

// ---------------------------------------------------------------------------
// ItemRestController (`api/item`) and the import page
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct ApiItem {
    title: String,
    colour: Option<String>,
    url: String,
    description: Option<String>,
    appid: Option<String>,
    appdescription: Option<String>,
    pinned: i64,
    pinned_order: i64,
    tags: Vec<String>,
}

fn json_response(body: String) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], body).into_response()
}

async fn api_index(
    State(state): State<AppState>,
    RequireUser(user): RequireUser,
) -> Result<Response, AppError> {
    let mut out = Vec::new();
    let mut all_tags = items::tags_by_item(&state.db, user.id).await?;
    for a in items::apps(&state.db, user.id, false).await? {
        let tags = other_tags(all_tags.remove(&a.id));
        out.push(ApiItem {
            title: a.title,
            colour: a.colour,
            url: a.url,
            description: a
                .description
                .as_deref()
                .map(crate::enhanced::strip_password),
            appid: a.appid,
            appdescription: a.appdescription,
            pinned: a.pinned as i64,
            pinned_order: a.order,
            tags,
        });
    }
    Ok(json_response(php_json(&out)))
}

/// ItemRestController::resolveTags: tag titles to ids, creating missing tags inside the caller's tx.
async fn resolve_tags_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    user_id: i64,
    tags: &Value,
) -> anyhow::Result<Vec<i64>> {
    let Value::Array(list) = tags else {
        return Ok(vec![0]);
    };
    let mut ids = Vec::new();
    for tag in list {
        let id = match tag {
            Value::Number(n) if n.as_f64() == Some(0.0) => 0,
            Value::String(s) if s == "0" => 0,
            Value::Null => continue,
            other => {
                let title = view::php_string(other);
                if title.is_empty() {
                    continue;
                }
                match items::find_tag_by_title(&mut **tx, user_id, &title).await? {
                    Some(t) => t.id,
                    None => {
                        items::insert(
                            &mut **tx,
                            &ItemInput {
                                url: str_slug(&title),
                                title,
                                item_type: items::TYPE_TAG,
                                user_id,
                                ..Default::default()
                            },
                        )
                        .await?
                    }
                }
            }
        };
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(if ids.is_empty() { vec![0] } else { ids })
}

async fn api_store(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let input = read_input(&headers, &body).await;
    let tag_names = input.map.get("tags");
    match store_logic(&state, user.id, &input, None, tag_names).await? {
        Err(errors) => Ok(invalid(&headers, &session, errors)),
        Ok(_) => Ok(json_response(r#"{"status":"OK"}"#.into())),
    }
}

async fn api_empty(RequireUser(_): RequireUser) -> StatusCode {
    StatusCode::OK
}

/// The resource's unimplemented methods: 404 when route-model binding finds no item.
async fn api_bound(
    State(state): State<AppState>,
    RequireUser(user): RequireUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    let found = match id.parse() {
        Ok(id) => items::find(&state.db, user.id, id).await?.is_some(),
        Err(_) => false,
    };
    Ok(if found {
        StatusCode::OK
    } else {
        StatusCode::NOT_FOUND
    })
}

#[derive(Template)]
#[template(path = "items/import.html")]
struct ImportTemplate {
    page: Page,
}

async fn import(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
) -> Result<Response, AppError> {
    let page = Page::load(&state, &session, &user, "items.import").await?;
    Ok(view::render(&ImportTemplate { page }))
}

/// Laravel `Str::slug($title, '-', 'en_US')`.
/// shortcut: transliterates Latin-1 letters only; other non-ASCII letters are dropped.
pub(crate) fn str_slug(title: &str) -> String {
    let mut ascii = String::new();
    for c in title.chars() {
        let mapped = match c {
            'À'..='Å' | 'à'..='å' => "a",
            'Æ' | 'æ' => "ae",
            'Ç' | 'ç' => "c",
            'È'..='Ë' | 'è'..='ë' => "e",
            'Ì'..='Ï' | 'ì'..='ï' => "i",
            'Ð' | 'ð' => "d",
            'Ñ' | 'ñ' => "n",
            'Ò'..='Ö' | 'Ø' | 'ò'..='ö' | 'ø' => "o",
            'Ù'..='Ü' | 'ù'..='ü' => "u",
            'Ý' | 'ý' | 'ÿ' => "y",
            'ß' => "ss",
            'Þ' | 'þ' => "th",
            '_' => "-",
            '@' => "-at-",
            c if c.is_ascii_alphanumeric() || c == '-' => {
                ascii.push(c.to_ascii_lowercase());
                continue;
            }
            c if c.is_whitespace() => " ",
            _ => "",
        };
        ascii.push_str(mapped);
    }
    ascii
        .split(|c: char| c == '-' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn php_json_escapes_like_php() {
        let v = serde_json::json!({"url": "https://a/b", "t": "é"});
        let bs = '\x5c';
        assert_eq!(
            php_json(&v),
            format!(r#"{{"url":"https:{bs}/{bs}/a{bs}/b","t":"{bs}u00e9"}}"#)
        );
    }

    #[test]
    fn slugs_like_laravel() {
        assert_eq!(str_slug("Media Box"), "media-box");
        assert_eq!(str_slug("  Héllo_World  & co "), "hello-world-co");
        assert_eq!(str_slug("a@b"), "a-at-b");
    }

    #[test]
    fn urlencode_like_php() {
        assert_eq!(php_urlencode("a b&c~"), "a+b%26c%7E");
    }

    #[test]
    fn suggestions() {
        assert_eq!(
            parse_suggestions(r#"["q",["a","b"]]"#, "ddg"),
            serde_json::json!(["a", "b"])
        );
        let xml = r#"<?xml version="1.0"?><toplevel><CompleteSuggestion><suggestion data="a &amp; b"/></CompleteSuggestion></toplevel>"#;
        assert_eq!(
            parse_suggestions(xml, "google"),
            serde_json::json!(["a & b"])
        );
        assert_eq!(parse_suggestions("nope", "bing"), serde_json::json!([]));
    }
}
