//! TagController: `Route::resource('tags')`, `/tag/{slug}`, `/tag/add/{tag}/{item}`,
//! `/tag/restore/{id}`.

use std::collections::HashMap;

use askama::Template;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use super::items::{
    ListRow, delete_item, fill, find_editable, flash, input_of, invalid, may_write_item,
    restore_item, row, str_slug, validate_file, validate_title,
};
use crate::auth::{AllowPublic, RequireUser, Session};
use crate::db::items::{self, Item, ItemInput};
use crate::state::AppState;
use crate::uploads::{self, read_input};
use crate::view::{
    self, AddItem, AppError, DashTemplate, Page, SortableTemplate, TagEntry, TileBuilder,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/tags", get(index).post(store))
        .route("/tags/create", get(create))
        .route(
            "/tags/{id}",
            get(show).put(update).patch(update).delete(destroy),
        )
        .route("/tags/{id}/edit", get(edit))
        .route("/tag/{slug}", get(show))
        .route("/tag/add/{tag}/{item}", get(add))
        .route("/tag/restore/{id}", get(restore))
        .layer(DefaultBodyLimit::max(uploads::MAX_BODY))
}

#[derive(Template)]
#[template(path = "tags/list.html")]
struct ListTemplate {
    page: Page,
    apps: Vec<ListRow>,
    trash_count: usize,
}

#[derive(Template)]
#[template(path = "tags/trash.html")]
struct TrashTemplate {
    page: Page,
    trash: Vec<ListRow>,
}

#[derive(Template)]
#[template(path = "tags/form.html")]
struct FormTemplate {
    page: Page,
    item_id: Option<i64>,
    title: String,
    colour: String,
    icon: String,
    icon_url: String,
    pinned: bool,
}

async fn index(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Response, AppError> {
    let page = Page::load(&state, &session, &user, "tags.index").await?;
    let trash: Vec<ListRow> = items::list_trashed(&state.db, user.id, items::TYPE_TAG)
        .await?
        .iter()
        .filter(|t| t.id > 0)
        .map(|t| row(t, &page.lang, String::new()))
        .collect();
    if crate::db::truthy(q.get("trash").map(String::as_str)) {
        return Ok(view::render(&TrashTemplate { page, trash }));
    }
    let apps = items::list_by_type(&state.db, user.id, items::TYPE_TAG)
        .await?
        .iter()
        .filter(|t| t.id > 0)
        .map(|t| row(t, &page.lang, String::new()))
        .collect();
    Ok(view::render(&ListTemplate {
        trash_count: trash.len(),
        page,
        apps,
    }))
}

async fn create(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
) -> Result<Response, AppError> {
    let page = Page::load(&state, &session, &user, "tags.create").await?;
    Ok(view::render(&FormTemplate {
        page,
        item_id: None,
        title: String::new(),
        colour: String::new(),
        icon: String::new(),
        icon_url: String::new(),
        pinned: true,
    }))
}

async fn edit(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let Some(tag) = find_editable(&state, &user, &session, id, items::TYPE_TAG).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let page = Page::load(&state, &session, &user, "tags.edit").await?;
    Ok(view::render(&FormTemplate {
        item_id: Some(tag.id),
        title: tag.display_title(&page.lang),
        colour: tag.colour.clone().unwrap_or_default(),
        icon_url: tag.icon_url(),
        icon: tag.icon.unwrap_or_default(),
        pinned: tag.pinned,
        page,
    }))
}

/// Shared by store and update: validation, upload, then `(row, newly_written_icon)`.
async fn tag_input(
    state: &AppState,
    headers: &HeaderMap,
    body: &[u8],
    base: ItemInput,
    existing: Option<&Item>,
) -> anyhow::Result<Result<(ItemInput, Option<String>), super::items::Errors>> {
    let input = read_input(headers, body).await;
    let mut errors = Vec::new();
    validate_title(&input, &mut errors);
    let upload = validate_file(&input, false, &mut errors);
    if !errors.is_empty() {
        return Ok(Err(errors));
    }
    let mut it = fill(&input, base);
    let mut new_icon = None;
    if let Some((data, ext)) = upload {
        let stored = uploads::store_image(&state.config, "icons", data, ext).await?;
        new_icon = Some(stored.clone());
        it.icon = Some(stored);
    }
    uploads::keep_icon_if_missing(&state.config, &mut it.icon, existing).await;
    it.url = str_slug(&it.title);
    Ok(Ok((it, new_icon)))
}

async fn store(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let base = ItemInput {
        user_id: user.id,
        ..Default::default()
    };
    match tag_input(&state, &headers, &body, base, None).await? {
        Err(errors) => Ok(invalid(&headers, &session, errors)),
        Ok((mut it, new_icon)) => {
            it.item_type = items::TYPE_TAG;
            it.user_id = user.id;
            if let Err(e) = items::insert(&state.db, &it).await {
                if let Some(path) = new_icon.as_deref() {
                    uploads::remove_stored(&state.config, path).await;
                }
                return Err(e.into());
            }
            flash(&state, &session, "app.alert.success.tag_created").await?;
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
    let Some(tag) = find_editable(&state, &user, &session, id, items::TYPE_TAG).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    match tag_input(&state, &headers, &body, input_of(&tag), Some(&tag)).await? {
        Err(errors) => Ok(invalid(&headers, &session, errors)),
        Ok((mut it, new_icon)) => {
            // A posted `type` must not turn the tag into an app (its pivots point at it).
            it.item_type = items::TYPE_TAG;
            let updated = items::update(&state.db, tag.id, &it).await;
            if !matches!(updated, Ok(true)) {
                if let Some(path) = new_icon.as_deref() {
                    uploads::remove_stored(&state.config, path).await;
                }
                return match updated {
                    Err(e) => Err(e.into()),
                    _ => Ok(StatusCode::NOT_FOUND.into_response()),
                };
            }
            uploads::remove_replaced(&state, tag.icon.as_deref(), it.icon.as_deref()).await;
            flash(&state, &session, "app.alert.success.tag_updated").await?;
            Ok(view::redirect("/"))
        }
    }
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
        items::TYPE_TAG,
        &headers,
        &body,
        "/tags",
    )
    .await
}

async fn restore(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    restore_item(&state, &session, &user, id, items::TYPE_TAG, "/tags").await
}

/// `/tag/add/{tag}/{item}`: tags an app (not a tag); answers 1 or 0.
async fn add(
    State(state): State<AppState>,
    RequireUser(user): RequireUser,
    session: Session,
    Path((tag, item)): Path<(i64, i64)>,
) -> Result<&'static str, AppError> {
    let tag = items::find(&state.db, user.id, tag).await?;
    let item = items::find(&state.db, user.id, item).await?;
    if let (Some(tag), Some(item)) = (tag, item)
        && tag.is_tag()
        && item.item_type == items::TYPE_ITEM
        && may_write_item(&item, &user, &session)
        && items::attach(&state.db, tag.id, &item).await?
    {
        return Ok("1");
    }
    Ok("0")
}

/// TagController::show (`/tag/{slug}` and `/tags/{slug}`): the tag's pinned apps.
async fn show(
    State(state): State<AppState>,
    session: Session,
    AllowPublic(user): AllowPublic,
    Path(slug): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Response, AppError> {
    let db = &state.db;
    let Some(tag) = items::find_tag_by_slug(db, user.id, &slug).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let apps = items::children(db, user.id, tag.id, true).await?;
    let mut page = Page::load(&state, &session, &user, "tags.show").await?;
    // The pin list names unpinned apps too: only for visitors who may edit.
    if page.open_to_visitor {
        let all = items::children(db, user.id, tag.id, false).await?;
        page = page.with_pinlist(&all);
    }
    page.pin_tag = tag.id;
    let taglist = items::list_by_type(db, user.id, items::TYPE_TAG)
        .await?
        .iter()
        .filter(|t| t.id > 0)
        .map(|t| TagEntry {
            title: t.display_title(&page.lang),
            text: view::title_color(t.colour.as_deref()),
            colour: t.colour.clone().unwrap_or_default(),
            tag_url: t.tag_url(),
        })
        .collect();
    let tiles = TileBuilder::load(&state, &page).await?;
    let sortable = SortableTemplate {
        treat_tags_as: String::new(),
        apps: apps.iter().map(|a| tiles.tile(a)).collect(),
        categories: vec![],
        add: AddItem {
            show: page.admin_controls,
            active: false,
            label: page.t("app.dash.pin_item"),
        },
    };
    let no_apps = view::no_apps(&state, &page);
    let search_form = crate::search::form(
        &state,
        &page.settings,
        &page.lang,
        query.get("p").map(String::as_str),
        query.get("q").map(String::as_str),
    );
    Ok(view::render(&DashTemplate {
        default_tag: page.settings.get("default_tag").unwrap_or("").to_string(),
        has_apps: !sortable.apps.is_empty(),
        taglist,
        search_form,
        no_apps,
        sortable,
        uptime: state.config.ruptime.is_some(),
        launcher: None,
        reload_on_pin: false,
        page,
    }))
}
