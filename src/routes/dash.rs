//! `/` (ItemController::dash) and `/health` (HealthController).

use std::collections::HashMap;
use std::time::Duration;

use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde::Serialize;

use crate::auth::{AllowPublic, Session};
use crate::db::{items, users};
use crate::state::AppState;
use crate::view::{
    self, AddItem, AppError, Category, DashTemplate, Page, SortableTemplate, TagEntry, TileBuilder,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(dash))
        .route("/health", get(health))
        .route("/uptime.json", get(crate::uptime::uptime_json))
}

async fn dash(
    State(state): State<AppState>,
    session: Session,
    AllowPublic(user): AllowPublic,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Response, AppError> {
    let mut page = Page::load(&state, &session, &user, "dash").await?;
    let db = &state.db;
    let treat_tags_as = page.settings.get("treat_tags_as").unwrap_or("").to_string();
    // The launcher draws its own apps and has no tag filter: only the pin list is shared.
    let launcher_on = state.config.launcher;
    let mut apps = vec![];
    let mut categories = vec![];
    let mut taglist = vec![];
    let mut pinned = vec![];
    if launcher_on {
        // The launcher shows every pinned app, whatever its tags: the pin list offers every app.
        if page.open_to_visitor {
            let all = items::apps(db, user.id, false).await?;
            pinned = all.iter().filter(|a| a.pinned).cloned().collect();
            page = page.with_pinlist(&all);
        } else {
            pinned = items::apps(db, user.id, true).await?;
        }
    } else {
        let mut pinlist = None;
        match treat_tags_as.as_str() {
            "categories" => categories = items::categories(db, user.id).await?,
            "tags" => {
                apps = items::apps(db, user.id, true).await?;
                taglist = items::taglist(db, user.id).await?;
                pinlist = Some(items::apps(db, user.id, false).await?);
            }
            _ => {
                apps = items::dashboard_folders(db, user.id).await?;
                pinlist = Some(items::pinlist_folders(db, user.id).await?);
            }
        }
        // The pin list names unpinned apps too: only for visitors who may edit.
        if let Some(all) = &pinlist
            && page.open_to_visitor
        {
            page = page.with_pinlist(all);
        }
    }

    let tiles = if !apps.is_empty() || !categories.is_empty() || !pinned.is_empty() {
        Some(TileBuilder::load(&state, &page).await?)
    } else {
        None
    };
    // No pinned apps: the usual empty page with its "add an item" links, not an empty launcher.
    let island = if pinned.is_empty() {
        None
    } else {
        let tags = crate::launcher::tags(db, user.id).await?;
        // `/get_stats` needs a login; visitors of a public dashboard would only poll for 401s.
        Some(crate::launcher::json(
            &pinned,
            tiles.as_ref().expect("tiles loaded for pinned apps"),
            &tags,
            crate::auth::is_signed_in_as(&user, &session),
        ))
    };
    let sortable = SortableTemplate {
        apps: tiles
            .as_ref()
            .map(|t| apps.iter().map(|a| t.tile(a)).collect())
            .unwrap_or_default(),
        categories: categories
            .iter()
            .map(|(cat, children)| Category {
                id: cat.id,
                title: cat.display_title(&page.lang),
                link: cat.link(),
                style: match cat.colour.as_deref() {
                    c if crate::db::truthy(c) => format!("color: {};", c.unwrap_or("")),
                    _ => String::new(),
                },
                apps: tiles
                    .as_ref()
                    .map(|t| children.iter().map(|a| t.tile(a)).collect())
                    .unwrap_or_default(),
            })
            .collect(),
        add: AddItem {
            show: page.admin_controls,
            active: false,
            label: page.t("app.dash.pin_item"),
        },
        treat_tags_as,
    };
    let taglist = taglist
        .iter()
        .map(|t| TagEntry {
            title: t.display_title(&page.lang),
            text: view::title_color(t.colour.as_deref()),
            colour: t.colour.clone().unwrap_or_default(),
            tag_url: t.tag_url(),
        })
        .collect();
    let no_apps = view::no_apps(&state, &page);
    let search_form = crate::search::form(
        &state,
        &page.settings,
        &page.lang,
        query.get("p").map(String::as_str),
        query.get("q").map(String::as_str),
    );
    let tpl = DashTemplate {
        default_tag: page.settings.get("default_tag").unwrap_or("").to_string(),
        has_apps: !sortable.apps.is_empty() || !sortable.categories.is_empty() || island.is_some(),
        taglist,
        search_form,
        no_apps,
        sortable,
        uptime: state.config.ruptime.is_some(),
        reload_on_pin: launcher_on && island.is_none(),
        launcher: island,
        page,
    };
    Ok(view::render(&tpl))
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
    items: i64,
    users: i64,
}

async fn health(
    State(state): State<AppState>,
    connect: Option<Extension<ConnectInfo<SocketAddr>>>,
) -> Result<Response, AppError> {
    // The container's own HEALTHCHECK comes from loopback; outsiders must not starve it.
    let local = connect.is_some_and(|c| {
        let ip = c.0.0.ip();
        let ip = match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
            v4 => v4,
        };
        ip.is_loopback()
    });
    if !local && !state.limiter.hit("health", 30, Duration::from_secs(60)) {
        return Ok((StatusCode::TOO_MANY_REQUESTS, "Too many attempts.").into_response());
    }
    // Counts only for the container's own check: outsiders learn nothing about the instance.
    if !local {
        sqlx::query_scalar::<_, i64>("SELECT 1")
            .fetch_one(&state.db)
            .await?;
        return Ok(Json(serde_json::json!({"status": "ok"})).into_response());
    }
    let user_id = users::default_user(&state.db).await?.map_or(1, |u| u.id);
    Ok(Json(Health {
        status: "ok",
        items: items::count_apps(&state.db, user_id).await?,
        users: users::count(&state.db).await?,
    })
    .into_response())
}
