//! `/` (ItemController::dash) and `/health` (HealthController).

use std::collections::HashMap;
use std::time::Duration;

use std::net::SocketAddr;

use axum::extract::{ConnectInfo, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde::Serialize;

use crate::auth::{AllowPublic, CurrentUser, Session};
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
    // The honeycomb draws its own apps and has no tag filter: only the pin list is shared.
    let hive_on = state.config.hive;
    let (mut apps, mut categories, mut taglist, mut pinlist) = (vec![], vec![], vec![], None);
    match treat_tags_as.as_str() {
        "categories" if !hive_on => categories = items::categories(db, user.id).await?,
        "categories" => {}
        "tags" => {
            if !hive_on {
                apps = items::apps(db, user.id, true).await?;
                taglist = items::taglist(db, user.id).await?;
            }
            pinlist = Some(items::apps(db, user.id, false).await?);
        }
        _ => {
            if !hive_on {
                apps = items::dashboard_folders(db, user.id).await?;
            }
            pinlist = Some(items::pinlist_folders(db, user.id).await?);
        }
    }
    // The honeycomb draws apps only: offer no folders to pin there.
    if hive_on && let Some(all) = &mut pinlist {
        all.retain(|i| i.item_type == 0);
    }
    // The pin list names unpinned apps too: only for visitors who may edit.
    if let Some(all) = &pinlist
        && page.open_to_visitor
    {
        page = page.with_pinlist(all);
    }

    let tiles = TileBuilder::load(&state, &page).await?;
    let pinned = match hive_on {
        true => items::apps(db, user.id, true).await?,
        false => vec![],
    };
    // No pinned apps: the usual empty page with its "add an item" links, not an empty honeycomb.
    let hive = if pinned.is_empty() {
        None
    } else {
        let tags = crate::hive::tags(db, user.id).await?;
        // `/get_stats` needs a login; visitors of a public dashboard would only poll for 401s.
        Some(crate::hive::json(
            &pinned,
            &tiles,
            &tags,
            page.open_to_visitor,
        ))
    };
    let sortable = SortableTemplate {
        apps: apps.iter().map(|a| tiles.tile(a)).collect(),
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
                apps: children.iter().map(|a| tiles.tile(a)).collect(),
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
    let link1 = format!("<a href=\"/items/create\">{}</a>", page.t("app.dash.link1"));
    let link2 = format!(
        "<a id=\"pin-item\" href=\"\">{}</a>",
        page.t("app.dash.link2")
    );
    let no_apps = state.i18n.t_with(
        &page.lang,
        "app.dash.no_apps",
        &[("link1", &link1), ("link2", &link2)],
    );
    let search_form = crate::search::form(
        &state,
        &page.settings,
        &page.lang,
        query.get("p").map(String::as_str),
        query.get("q").map(String::as_str),
    );
    let tpl = DashTemplate {
        default_tag: page.settings.get("default_tag").unwrap_or("").to_string(),
        has_apps: !sortable.apps.is_empty() || !sortable.categories.is_empty() || hive.is_some(),
        taglist,
        search_form,
        no_apps,
        sortable,
        uptime: crate::uptime::configured().is_some(),
        reload_on_pin: hive_on && hive.is_none(),
        hive,
        launcher: state.config.launcher,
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
    CurrentUser(user): CurrentUser,
    connect: Option<Extension<ConnectInfo<SocketAddr>>>,
) -> Result<Response, AppError> {
    // The container's own HEALTHCHECK comes from loopback; outsiders must not starve it.
    let local = connect.is_some_and(|c| c.0.0.ip().is_loopback());
    if !local && !state.limiter.hit("health", 30, Duration::from_secs(60)) {
        return Ok((StatusCode::TOO_MANY_REQUESTS, "Too many attempts.").into_response());
    }
    // Counts only for the container's own check: outsiders learn nothing about the instance.
    if !local {
        return Ok(Json(serde_json::json!({"status": "ok"})).into_response());
    }
    Ok(Json(Health {
        status: "ok",
        items: items::count_apps(&state.db, user.id).await?,
        users: users::count(&state.db).await?,
    })
    .into_response())
}
