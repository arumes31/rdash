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
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::auth::{self, RequireUser, Session};
use crate::db::applications::{self, Application};
use crate::db::items::{self, Item, ItemInput, php_bool};
use crate::state::AppState;
use crate::uploads::{self, Blocked};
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
}

/// Hook for the per-app config sub-form shown in `#sapconfig` (Heimdall includes
/// `SupportedApps::<App>.config` there for an enhanced item).
// TODO(enhanced agent): return `crate::routes::enhanced::config_form(appid, item)` here.
fn enhanced_config_form(_appid: &str, _item: &Item) -> Option<String> {
    None
}

// ---------------------------------------------------------------------------
// Request input: Laravel's `$request->all()` for urlencoded, multipart and JSON
// bodies, after TrimStrings and ConvertEmptyStringsToNull.
// ---------------------------------------------------------------------------

pub(crate) enum Upload {
    Data(Vec<u8>),
    TooBig,
}

#[derive(Default)]
pub(crate) struct Input {
    pub map: Map<String, Value>,
    /// The `file` upload, when one was sent.
    pub file: Option<Upload>,
}

impl Input {
    /// `$request->input($key)` as a string (null, arrays and false give None).
    pub fn s(&self, key: &str) -> Option<String> {
        match self.map.get(key)? {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(true) => Some("1".into()),
            _ => None,
        }
    }

    pub fn has(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }
}

pub(crate) async fn read_input(headers: &HeaderMap, body: &[u8]) -> Input {
    let ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let mut input = Input::default();
    if ct.starts_with("application/json") {
        if let Ok(Value::Object(m)) = serde_json::from_slice(body) {
            input.map = m;
        }
    } else if let Ok(boundary) = multer::parse_boundary(ct) {
        let mut mp = multer::Multipart::with_reader(body, boundary);
        while let Ok(Some(field)) = mp.next_field().await {
            let name = field.name().unwrap_or("").to_string();
            if field.file_name().is_some() {
                let Ok(data) = field.bytes().await else {
                    continue;
                };
                // An empty file input is "no file" (hasFile() is false).
                if name == "file" && !data.is_empty() {
                    input.file = Some(if data.len() > uploads::MAX_IMAGE {
                        Upload::TooBig
                    } else {
                        Upload::Data(data.to_vec())
                    });
                }
            } else if let Ok(text) = field.text().await {
                insert_php(&mut input.map, &name, Value::String(text));
            }
        }
    } else {
        let pairs: Vec<(String, String)> = serde_urlencoded::from_bytes(body).unwrap_or_default();
        for (k, v) in pairs {
            insert_php(&mut input.map, &k, Value::String(v));
        }
    }
    for v in input.map.values_mut() {
        normalize(v);
    }
    input
}

/// PHP's `a[b][]=v` form key parsing into nested arrays/objects (last value wins).
fn insert_php(map: &mut Map<String, Value>, key: &str, val: Value) {
    let (base, mut rest) = match key.find('[') {
        Some(i) if i > 0 && key.ends_with(']') => (&key[..i], &key[i..]),
        _ => (key, ""),
    };
    let mut path = Vec::new();
    while let Some(s) = rest.strip_prefix('[') {
        let Some(end) = s.find(']') else { break };
        path.push(&s[..end]);
        rest = &s[end + 1..];
    }
    set_path(
        map.entry(base.to_string()).or_insert(Value::Null),
        &path,
        val,
    );
}

fn set_path(slot: &mut Value, path: &[&str], val: Value) {
    let Some((first, rest)) = path.split_first() else {
        *slot = val;
        return;
    };
    if first.is_empty() {
        if !slot.is_array() {
            *slot = Value::Array(Vec::new());
        }
        if let Value::Array(a) = slot {
            a.push(Value::Null);
            if let Some(last) = a.last_mut() {
                set_path(last, rest, val);
            }
        }
    } else {
        if !slot.is_object() {
            *slot = Value::Object(Map::new());
        }
        if let Value::Object(o) = slot {
            set_path(o.entry(first.to_string()).or_insert(Value::Null), rest, val);
        }
    }
}

/// TrimStrings + ConvertEmptyStringsToNull, recursively.
fn normalize(v: &mut Value) {
    match v {
        Value::String(s) => {
            let t = s.trim();
            *v = if t.is_empty() {
                Value::Null
            } else {
                Value::String(t.to_string())
            };
        }
        Value::Array(a) => a.iter_mut().for_each(normalize),
        Value::Object(o) => o.values_mut().for_each(normalize),
        _ => {}
    }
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
    match &input.file {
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
    set("description", &mut it.description);
    set("class", &mut it.class);
    set("appid", &mut it.appid);
    set("appdescription", &mut it.appdescription);
    set("role", &mut it.role);
    if let Some(p) = input.map.get("pinned") {
        it.pinned = php_bool(p);
    }
    if let Some(t) = input.s("type").and_then(|t| t.parse().ok()) {
        it.item_type = t;
    }
    it
}

/// `Application::classFromName`
fn class_from_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
    format!("App\\SupportedApps\\{n}\\{n}")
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

/// Downloads an icon URL (ItemController::storelogic). Err is the validation message.
async fn download_icon(
    state: &AppState,
    url: &str,
    app: Option<&Application>,
) -> anyhow::Result<Result<String, String>> {
    let base = url.rsplit('/').next().unwrap_or("");
    let Some((_, ext)) = base.rsplit_once('.') else {
        return Ok(Err("Icon URL must have a valid file extension.".into()));
    };
    let fetched = match uploads::safe_fetch(url, uploads::MAX_IMAGE).await {
        Err(Blocked(m)) => return Ok(Err(format!("Icon URL is not allowed: {m}"))),
        Ok(f) => f,
    };
    let Some(f) = fetched.filter(|f| f.status == reqwest::StatusCode::OK) else {
        return Ok(Err(
            "Icon could not be downloaded from the given URL.".into()
        ));
    };
    let allowed = ["jpg", "jpeg", "png", "bmp", "gif", "svg", "webp", "ico"].contains(&ext);
    let Some(sniffed) = uploads::sniff_image(&f.body, ext == "svg").filter(|_| allowed) else {
        return Ok(Err("Icon must be an image.".into()));
    };
    // Heimdall names an app's icon after the app list entry, so tiles share one file.
    let app_icon = app
        .and_then(|a| a.icon.as_deref())
        .and_then(|i| i.rsplit('/').next())
        .filter(|n| {
            !n.is_empty()
                && !n.starts_with('.')
                && n.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        });
    if let Some(name) = app_icon {
        let path = state.config.www_dir().join("icons").join(name);
        if !path.exists() {
            tokio::fs::create_dir_all(state.config.www_dir().join("icons")).await?;
            tokio::fs::write(&path, &f.body).await?;
        }
        return Ok(Ok(format!("icons/{name}")));
    }
    Ok(Ok(uploads::store_image(
        &state.config,
        "icons",
        &f.body,
        sniffed,
    )
    .await?))
}

/// Tag ids from `tags[]` that are tags the user can see (sync() would fail on others).
async fn valid_tag_ids(
    state: &AppState,
    user_id: i64,
    tags: Option<&Value>,
) -> anyhow::Result<Vec<i64>> {
    let raw: Vec<Value> = match tags {
        Some(Value::Array(a)) => a.clone(),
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

/// ItemController::storelogic: validates, handles the icon, stores the item and its tags.
async fn store_logic(
    state: &AppState,
    user_id: i64,
    input: &Input,
    existing: Option<&Item>,
) -> anyhow::Result<Result<i64, Errors>> {
    let mut errors = Errors::new();
    validate_title(input, &mut errors);
    if input.s("url").is_none() {
        errors.push(("url", "The url field is required.".into()));
    }
    let upload = validate_file(input, true, &mut errors);
    if !errors.is_empty() {
        return Ok(Err(errors));
    }
    let appid = input.s("appid");
    let application = match appid.as_deref() {
        Some(a) if a != "null" => applications::find_by_appid(&state.db, a).await?,
        _ => None,
    };

    let mut it = fill(
        input,
        existing.map(input_of).unwrap_or_else(|| ItemInput {
            user_id,
            ..Default::default()
        }),
    );
    if let Some((data, ext)) = upload {
        it.icon = Some(uploads::store_image(&state.config, "icons", data, ext).await?);
    } else if let Some(url) = input.s("icon").filter(|i| i.starts_with("http")) {
        match download_icon(state, &url, application.as_ref()).await? {
            Ok(path) => it.icon = Some(path),
            Err(msg) => return Ok(Err(vec![("file", msg)])),
        }
    }

    let mut config = check_config(input.map.get("config"));
    // An edit form does not send the stored password back: keep it.
    if let (Some(item), Some(Value::Object(c))) = (existing, config.as_mut())
        && c.get("password") == Some(&Value::Null)
    {
        let stored = item
            .config()
            .and_then(|s| s.get("password").cloned())
            .unwrap_or(Value::Null);
        c.insert("password".into(), stored);
    }
    it.description = config.map(|c| php_json(&c));
    it.class = match (appid.as_deref(), &application) {
        (Some(a), Some(app)) if a != "null" => Some(class_from_name(&app.name)),
        _ => None,
    };

    let id = match existing {
        Some(item) => {
            items::update(&state.db, item.id, &it).await?;
            item.id
        }
        None => items::insert(&state.db, &it).await?,
    };
    if let Some(order) = input.s("order").and_then(|o| o.parse().ok()) {
        items::set_order(&state.db, id, order).await?;
    }
    let tags = valid_tag_ids(state, user_id, input.map.get("tags")).await?;
    items::set_tags(&state.db, id, &tags).await?;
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
    for a in items::list_by_type(&state.db, user.id, items::TYPE_ITEM).await? {
        let tags = items::parents(&state.db, user.id, a.id).await?;
        let tags = tags
            .iter()
            .map(|t| t.display_title(&page.lang))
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
    pinned: bool,
    appdescription: String,
    /// None: empty `#sapconfig`; Some: shown with this sub-form.
    sapconfig: Option<String>,
    autocomplete: String,
}

/// `@json()` inside a `<script>`: HTML-significant characters escaped like JSON_HEX_*.
fn script_json(v: &impl Serialize) -> String {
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
    let mut apps = applications::all(&state.db).await?;
    apps.sort_by_key(|a| a.name.to_lowercase());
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
            icon_url: match i.icon.as_deref() {
                Some(icon) if !icon.is_empty() => format!("/storage/{icon}"),
                _ => "/img/heimdall-icon-small.png".into(),
            },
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
            .and_then(|_| enhanced_config_form(appid.as_deref().unwrap_or(""), i))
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
        Some(item) => form_page(&state, &session, &user, Some(item)).await,
        None => Ok(StatusCode::NOT_FOUND.into_response()),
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
    match store_logic(&state, user.id, &input, None).await? {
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
    let Some(item) = items::find(&state.db, user.id, id).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let input = read_input(&headers, &body).await;
    match store_logic(&state, user.id, &input, Some(&item)).await? {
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

/// `destroy`: soft delete, or permanent with a truthy `force`.
pub(crate) async fn delete_item(
    state: &AppState,
    session: &Session,
    user_id: i64,
    id: i64,
    headers: &HeaderMap,
    body: &[u8],
    back_to: &str,
) -> Result<Response, AppError> {
    let input = read_input(headers, body).await;
    if input.map.get("force").is_some_and(php_bool) {
        if items::find_with_trashed(&state.db, user_id, id)
            .await?
            .is_some()
        {
            items::force_delete(&state.db, id).await?;
        }
    } else {
        if items::find(&state.db, user_id, id).await?.is_none() {
            return Ok(StatusCode::NOT_FOUND.into_response());
        }
        items::soft_delete(&state.db, id).await?;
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
    delete_item(&state, &session, user.id, id, &headers, &body, "/items").await
}

pub(crate) async fn restore_item(
    state: &AppState,
    session: &Session,
    user_id: i64,
    id: i64,
    back_to: &str,
) -> Result<Response, AppError> {
    if items::find_with_trashed(&state.db, user_id, id)
        .await?
        .is_some()
    {
        items::restore(&state.db, id).await?;
    }
    flash(state, session, "app.alert.success.item_restored").await?;
    Ok(view::redirect(back_to))
}

async fn restore(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    restore_item(&state, &session, user.id, id, "/items").await
}

async fn set_pin(
    state: &AppState,
    user_id: i64,
    id: i64,
    pinned: bool,
) -> Result<Response, AppError> {
    if items::find(&state.db, user_id, id).await?.is_none() {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    items::set_pinned(&state.db, id, pinned).await?;
    Ok(view::redirect("/"))
}

async fn pin(
    State(state): State<AppState>,
    RequireUser(user): RequireUser,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    set_pin(&state, user.id, id, true).await
}

async fn unpin(
    State(state): State<AppState>,
    RequireUser(user): RequireUser,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    set_pin(&state, user.id, id, false).await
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
        Some(id) => items::find(db, user.id, id).await?,
        None => None,
    }) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    items::set_pinned(db, item.id, !item.pinned).await?;
    if !crate::db::truthy(p.get("ajax").map(String::as_str)) {
        return Ok(view::redirect("/"));
    }
    let tag_id: i64 = p.get("tag").and_then(|t| t.parse().ok()).unwrap_or(0);
    let Some(tag) = items::find(db, user.id, tag_id).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let mut apps = if tag_id == 0 {
        items::pinned_tags(db, user.id).await?
    } else {
        vec![]
    };
    for a in items::children(db, user.id, tag.id, true).await? {
        if !apps.iter().any(|x| x.id == a.id) {
            apps.push(a);
        }
    }
    let page = Page::load(&state, &session, &user, "items.pintoggle").await?;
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
    let ids = ids.iter().filter(|v| !v.is_null());
    for (o, v) in ids.enumerate() {
        let id = match v {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.parse().ok(),
            _ => None,
        };
        if let Some(id) = id
            && items::find(&state.db, user.id, id).await?.is_some()
        {
            items::set_order(&state.db, id, o as i64).await?;
        }
    }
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

fn htmlspecialchars(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('\'', "&#039;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn provider(state: &AppState, key: Option<&str>) -> Option<crate::search::Provider> {
    let key = key?;
    crate::search::providers(state)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, p)| p)
}

async fn search(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(p) = provider(&state, q.get("provider").map(String::as_str)) else {
        return (StatusCode::NOT_FOUND, "Invalid provider").into_response();
    };
    // Heimdall HTML-escapes the query before URL-encoding it; kept for parity.
    let query = htmlspecialchars(q.get("q").map(String::as_str).unwrap_or(""));
    let base = p.url.clone().unwrap_or_else(|| "/".into());
    if query.trim().is_empty() {
        return view::redirect(&base);
    }
    view::redirect(&format!(
        "{base}?{}={}",
        p.query.as_deref().unwrap_or(""),
        php_urlencode(&query)
    ))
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
    for a in items::apps(&state.db, user.id, false).await? {
        let tags = items::parents(&state.db, user.id, a.id)
            .await?
            .iter()
            .filter(|t| t.id != items::DASHBOARD_TAG)
            .map(|t| t.display_title(&lang))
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
    Ok(
        axum::Json(serde_json::json!({"items": out, "fallback": fallback, "target": target}))
            .into_response(),
    )
}

async fn autocomplete(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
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
    let Ok(body) = res.text().await else {
        return empty();
    };
    axum::Json(parse_suggestions(&body, &p.id)).into_response()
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
    for a in items::apps(&state.db, user.id, false).await? {
        let tags = items::parents(&state.db, user.id, a.id)
            .await?
            .into_iter()
            .filter(|t| t.id != items::DASHBOARD_TAG)
            .map(|t| t.title)
            .collect();
        out.push(ApiItem {
            title: a.title,
            colour: a.colour,
            url: a.url,
            description: a.description,
            appid: a.appid,
            appdescription: a.appdescription,
            pinned: a.pinned as i64,
            pinned_order: a.order,
            tags,
        });
    }
    Ok(json_response(php_json(&out)))
}

/// ItemRestController::resolveTags: tag titles to ids, creating missing tags.
async fn resolve_tags(state: &AppState, user_id: i64, tags: &Value) -> anyhow::Result<Vec<i64>> {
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
                match items::find_tag_by_title(&state.db, user_id, &title).await? {
                    Some(t) => t.id,
                    None => {
                        items::insert(
                            &state.db,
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
    let mut input = read_input(&headers, &body).await;
    if let Some(tags) = input.map.get("tags").cloned() {
        let ids = resolve_tags(&state, user.id, &tags).await?;
        input.map.insert("tags".into(), ids.into());
    }
    match store_logic(&state, user.id, &input, None).await? {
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
    fn php_form_keys() {
        let mut m = Map::new();
        insert_php(&mut m, "config[enabled]", "0".into());
        insert_php(&mut m, "config[apikey]", "k".into());
        insert_php(&mut m, "config[enabled]", "1".into());
        insert_php(&mut m, "tags[]", "0".into());
        insert_php(&mut m, "tags[]", "3".into());
        insert_php(&mut m, "title", "x".into());
        assert_eq!(
            Value::Object(m).to_string(),
            r#"{"config":{"enabled":"1","apikey":"k"},"tags":["0","3"],"title":"x"}"#
        );
    }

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
