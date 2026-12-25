//! Enhanced apps and the app list (ADR-006/007): POST /appload, POST /test_config,
//! GET /get_stats/{id}, GET /check_app_list, GET /single/{appid}, GET /view/{name_view}.

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::auth::{RequireSignedIn, RequireUser, Session};
use crate::db::items::Item;
use crate::db::{items, settings};
use crate::enhanced::{self, Upstream, applist};
use crate::state::AppState;
use crate::view::{self, AppError, php_string};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/appload", post(appload))
        .route("/test_config", post(test_config))
        .route("/get_stats/{id}", get(get_stats))
        .route("/check_app_list", get(check_app_list))
        .route("/single/{appid}", get(single))
        .route("/view/{name_view}", get(view_form))
        // Only small forms and JSON objects come here; parsed, a body takes 40 times its size.
        .layer(DefaultBodyLimit::max(64 * 1024))
}

#[derive(Serialize)]
struct LiveStats {
    status: &'static str,
    html: String,
}

/// Each of these makes rdash call an upstream app: capped per dashboard user and minute, so a
/// visitor of a public (passwordless) dashboard cannot turn rdash into a request amplifier.
fn limited(state: &AppState, route: &str, user: i64, max: u32) -> bool {
    !state.limiter.hit(
        &format!("{route}|{user}"),
        max,
        std::time::Duration::from_secs(60),
    )
}

fn too_many() -> Response {
    (StatusCode::TOO_MANY_REQUESTS, "Too Many Attempts.").into_response()
}

fn inactive() -> Response {
    Json(LiveStats {
        status: "inactive",
        html: String::new(),
    })
    .into_response()
}

/// `getStats`: always 200 JSON; unknown, disabled or failing apps give the empty tile.
async fn get_stats(
    State(state): State<AppState>,
    RequireSignedIn(user): RequireSignedIn,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    // A dashboard polls each live app every 30 s, in every open tab.
    if limited(&state, "stats", user.id, 600) {
        return Ok(too_many());
    }
    let Ok(id) = id.parse::<i64>() else {
        return Ok(inactive());
    };
    let Some(item) = items::find(&state.db, user.id, id).await? else {
        return Ok(inactive());
    };
    let Some(app) = item.appid.as_deref().and_then(enhanced::find) else {
        return Ok(inactive());
    };
    if !item.enabled() {
        return Ok(inactive());
    }
    let skip_tls = settings::effective(&state.db, item.user_id)
        .await?
        .is_true("skip_tls_verification");
    let up = Upstream::new(
        enhanced::item_config(&item),
        &state.config.integration_origins,
        skip_tls,
    );
    Ok(match app.livestats(&up).await {
        Ok(stats) => Json(LiveStats {
            status: stats.status,
            html: enhanced::render_stats(&stats),
        })
        .into_response(),
        Err(e) => {
            // Messages are built by the app modules and never contain config values.
            tracing::warn!("getStats failed for item {id} ({}): {e:#}", app.name());
            inactive()
        }
    })
}

/// Matches an item to an enhanced app by `appid`, falling back to `class` when `appid` is null
/// (as Heimdall rows created before `appid` was added do, matching `items::form_page`).
fn item_matches_app(item: &Item, app: &dyn enhanced::EnhancedApp) -> bool {
    match item.appid.as_deref() {
        Some(id) => id == app.appid(),
        None => item.class.as_deref() == Some(applist::class_of(app.name()).as_str()),
    }
}

/// `testConfig`: posts `data[...]` (config items, `url`, `type` = appid, `id`); answers
/// with the app's test message as text.
async fn test_config(
    State(state): State<AppState>,
    RequireSignedIn(user): RequireSignedIn,
    session: Session,
    body: Bytes,
) -> Result<Response, AppError> {
    if limited(&state, "test", user.id, 30) {
        return Ok(too_many());
    }
    let mut data = Map::new();
    for (k, v) in serde_urlencoded::from_bytes::<Vec<(String, String)>>(&body).unwrap_or_default() {
        if let Some(key) = k.strip_prefix("data[").and_then(|k| k.strip_suffix(']')) {
            data.insert(key.to_string(), Value::String(v));
        }
    }
    let get = |k: &str| data.get(k).map(php_string).unwrap_or_default();
    let Some(app) = enhanced::find(&get("type")) else {
        return Ok((StatusCode::NOT_FOUND, "Application not found.").into_response());
    };
    // Laravel turns "" into null; a missing secret is filled from the stored item, but only for the
    // URL it was stored for, so it can never be sent to another host.
    let missing: Vec<String> = data
        .keys()
        .filter(|k| enhanced::is_secret(k) && matches!(get(k).as_str(), "" | "*****"))
        .cloned()
        .collect();
    if !missing.is_empty()
        && let Ok(id) = get("id").parse::<i64>()
        && let Some(item) = items::find(&state.db, user.id, id).await?
        && item_matches_app(&item, app)
        && (item.user_id == user.id || crate::auth::can_manage_shared(&user, &session))
    {
        let stored = enhanced::item_config(&item);
        if stored.get("url").map(php_string) == Some(get("url")) {
            for k in missing {
                if let Some(v) = stored.get(&k).cloned() {
                    data.insert(k, v);
                }
            }
        }
    }
    let skip_tls = settings::effective(&state.db, user.id)
        .await?
        .is_true("skip_tls_verification");
    let up = Upstream::new(data, &state.config.integration_origins, skip_tls);
    // The message can quote the upstream: plain text, never HTML in the dashboard's origin.
    Ok((
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        app.test(&up).await,
    )
        .into_response())
}

/// `{app, item_id}` from a urlencoded (item form) or JSON (import) body.
fn appload_input(headers: &HeaderMap, body: &[u8]) -> (Option<String>, Option<String>) {
    let mt = crate::uploads::media_type(headers);
    let json_body = mt == "application/json" || mt.ends_with("+json");
    let map: Map<String, Value> = if json_body {
        serde_json::from_slice(body).unwrap_or_default()
    } else {
        serde_urlencoded::from_bytes::<Vec<(String, String)>>(body)
            .unwrap_or_default()
            .into_iter()
            .map(|(k, v)| (k, Value::String(v)))
            .collect()
    };
    let field = |k: &str| {
        map.get(k)
            .filter(|v| !v.is_null())
            .map(php_string)
            .filter(|s| !s.is_empty())
    };
    (field("app"), field("item_id"))
}

/// The first item of the user with this appid (`Item::where('appid', ...)->first()`).
async fn first_item_with_appid(
    state: &AppState,
    user_id: i64,
    appid: &str,
) -> sqlx::Result<Option<Item>> {
    sqlx::query_as(
        "SELECT * FROM items WHERE appid = ?2 AND deleted_at IS NULL \
         AND (user_id = ?1 OR user_id = 0) ORDER BY id LIMIT 1",
    )
    .bind(user_id)
    .bind(appid)
    .fetch_optional(&state.db)
    .await
}

/// `appload`: what the item form's `appload()` and itemImport.js read for a chosen app.
async fn appload(
    State(state): State<AppState>,
    RequireUser(user): RequireUser,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    if limited(&state, "appload", user.id, 120) {
        return Ok(too_many());
    }
    let (appid, item_id) = appload_input(&headers, &body);
    let Some(appid) = appid.filter(|a| a != "null") else {
        return Ok(Html("").into_response());
    };
    let Some(app) = applist::single(&state, &appid).await? else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({"error": "Application not found."})),
        )
            .into_response());
    };
    // Application::getApp: make sure the icon is in place locally (list apps or built-ins).
    if let Some(icon) = &app.icon {
        let www = state.config.www_dir();
        if app.sha.is_some() && !icon.contains("://") {
            applist::download_icon(&state.http, &www, applist::APPSOURCE, icon).await;
        } else if app.sha.is_none() {
            applist::ensure_builtin_icon(&www, icon).await;
        }
    }

    let mut out = match serde_json::to_value(&app)? {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    if let Some(native) = enhanced::find(&app.appid) {
        let item = match item_id.and_then(|i| i.parse::<i64>().ok()) {
            Some(id) => items::find(&state.db, user.id, id)
                .await?
                .filter(|i| item_matches_app(i, native)),
            None => first_item_with_appid(&state, user.id, &app.appid).await?,
        };
        out.insert("custom".into(), json!(format!("{}.config", native.name())));
        let appvalue = item.and_then(|i| i.description.as_deref().map(enhanced::strip_password));
        out.insert("appvalue".into(), json!(appvalue));
    }
    let colour = if app.tile_background == "light" {
        "#fafbfc"
    } else {
        "#161b1f"
    };
    out.insert("colour".into(), json!(colour));
    let icon = app.icon.clone().unwrap_or_default();
    let iconview = if icon.contains("://") {
        icon
    } else if let Some(file) = icon.strip_prefix("icons/") {
        out.insert("icon".into(), json!(file));
        format!("/storage/{icon}")
    } else {
        format!("{}icons/{icon}", applist::APPSOURCE)
    };
    out.insert("iconview".into(), json!(iconview));
    Ok(Json(out).into_response())
}

/// `checkAppList`: refresh the list in the background, back to the item list.
async fn check_app_list(
    State(state): State<AppState>,
    session: Session,
    RequireUser(_): RequireUser,
) -> Result<Response, AppError> {
    let lang = view::language(&state, &session).await?;
    tokio::spawn(async move { applist::refresh(&state).await });
    session.flash_success(crate::i18n::get().t(&lang, "app.alert.success.updating"));
    Ok(view::redirect("/items"))
}

/// `single/{appid}`: the list entry with its class, or `null` (no login, like Heimdall,
/// which returns the object from a route closure: PHP JSON sent as text/html). The list comes from
/// another site, so `<`, `>` and `&` are escaped: the JSON is the same, but it is never markup.
async fn single(
    State(state): State<AppState>,
    Path(appid): Path<String>,
) -> Result<Response, AppError> {
    let app = applist::single(&state, &appid).await?;
    Ok(Html(crate::routes::items::script_json(&app)).into_response())
}

/// `view/{name_view}`: only `<App>.config`, the empty config form app.js loads.
async fn view_form(
    State(state): State<AppState>,
    session: Session,
    Path(name_view): Path<String>,
) -> Result<Response, AppError> {
    let form = name_view
        .strip_suffix(".config")
        .and_then(enhanced::find_by_name)
        .map(|app| app.appid());
    let Some(appid) = form else {
        return Ok((StatusCode::NOT_FOUND, "Not Found").into_response());
    };
    let lang = view::language(&state, &session).await?;
    Ok(match enhanced::config_form_lang(appid, None, &lang) {
        Some(html) => Html(html).into_response(),
        None => (StatusCode::NOT_FOUND, "Not Found").into_response(),
    })
}
