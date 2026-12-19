//! SettingsController: GET /settings, GET|PATCH /settings/edit/{id}, GET /settings/clear/{id}.
//! Values are per user (`setting_user`), rendered like Setting::list_value/edit_value.

use askama::Template;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::de::{Deserializer, MapAccess, Visitor};

use crate::auth::{RequireUser, Session};
use crate::db::settings::{self, Setting};
use crate::db::users::User;
use crate::db::{items, truthy};
use crate::state::AppState;
use crate::uploads::{self, Upload, read_input};
use crate::view::esc;
use crate::view::{self, AppError, Page};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings", get(index))
        .route("/settings/edit/{id}", get(edit).patch(update))
        .route("/settings/clear/{id}", get(clear))
        .layer(DefaultBodyLimit::max(uploads::MAX_BODY))
}

struct Row {
    id: i64,
    label: String,
    list_value: String,
    textarea: bool,
    system: bool,
}

struct Group {
    title: String,
    settings: Vec<Row>,
}

#[derive(Template)]
#[template(path = "settings/list.html")]
struct ListTemplate {
    page: Page,
    groups: Vec<Group>,
}

#[derive(Template)]
#[template(path = "settings/edit.html")]
struct EditTemplate {
    page: Page,
    id: i64,
    label: String,
    is_image: bool,
    max_upload: String,
    edit_value: String,
}

/// A JSON object's entries in document order (serde_json's map would sort them).
fn json_options(s: Option<&str>) -> Vec<(String, String)> {
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = Vec<(String, String)>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an object of strings")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Self::Value, A::Error> {
            let mut out = vec![];
            while let Some(e) = m.next_entry()? {
                out.push(e);
            }
            Ok(out)
        }
    }
    s.and_then(|s| {
        serde_json::Deserializer::from_str(s)
            .deserialize_map(V)
            .ok()
    })
    .unwrap_or_default()
}

/// The (value, label key) choices of a select setting.
async fn options(
    state: &AppState,
    s: &Setting,
    user: &User,
    lang: &str,
) -> anyhow::Result<Vec<(String, String)>> {
    Ok(match s.key.as_str() {
        "search_provider" => crate::search::providers(state)
            .iter()
            // The YAML key: what the search form's options and /search/items look up.
            .map(|(key, p)| (key.clone(), p.name.clone()))
            .collect(),
        "default_tag" => {
            // Setting::defaultTagOptions: the home dashboard first, then tags by title.
            let mut tags = items::taglist(&state.db, user.id).await?;
            tags.sort_by(|a, b| {
                let k = |t: &items::Item| (t.id != 0, t.title.clone());
                k(a).cmp(&k(b))
            });
            tags.iter()
                .map(|t| (t.tag_url(), t.display_title(lang)))
                .collect()
        }
        _ => json_options(s.options.as_deref()),
    })
}

/// Setting::list_value
async fn list_value(
    state: &AppState,
    page: &Page,
    s: &Setting,
    value: Option<&str>,
) -> anyhow::Result<String> {
    let t = |k: &str| page.t(k);
    Ok(match s.setting_type.as_str() {
        "image" => match value.filter(|v| !v.is_empty()) {
            Some(v) => {
                let view = t("app.settings.view");
                format!(
                    "<a href=\"/storage/{}\" title=\"{view}\" target=\"_blank\">{view}</a>",
                    esc(v)
                )
            }
            None => t("app.options.none"),
        },
        "boolean" if truthy(value) => t("app.options.yes"),
        "boolean" => t("app.options.no"),
        "select" => {
            let v = value.filter(|v| truthy(Some(v)) && *v != "none");
            let opts = match v {
                Some(_) => options(state, s, &page.current_user, &page.lang).await?,
                None => vec![],
            };
            match v.and_then(|v| opts.iter().find(|(k, _)| k == v)) {
                Some((_, label)) => t(label),
                None => t("app.options.none"),
            }
        }
        // System values (support/donate links) are rdash's own markup, and nobody can edit them;
        // textareas are escaped by the template. Other user text is shown as text, never markup.
        _ if s.system || s.setting_type == "textarea" => t(value.unwrap_or("")),
        _ => esc(&t(value.unwrap_or(""))),
    })
}

/// Setting::edit_value: the form control for the setting.
async fn edit_value(
    state: &AppState,
    page: &Page,
    s: &Setting,
    value: Option<&str>,
) -> anyhow::Result<String> {
    let value = value.unwrap_or("");
    Ok(match s.setting_type.as_str() {
        "image" => {
            let mut out = String::new();
            if !value.is_empty() {
                out += &format!(
                    "<a class=\"setting-view-image\" href=\"/storage/{v}\" title=\"{}\" target=\"_blank\"><img src=\"/storage/{v}\" /></a>",
                    page.t("app.settings.view"),
                    v = esc(value)
                );
            }
            out += "<input type=\"file\" name=\"value\" class=\"form-control\" />";
            if !value.is_empty() {
                out += &format!(
                    "<a class=\"settinglink\" href=\"/settings/clear/{}\" title=\"{}\">{}</a>",
                    s.id,
                    page.t("app.settings.remove"),
                    page.t("app.settings.reset")
                );
            }
            out
        }
        "boolean" => format!(
            "\n                <input type=\"hidden\" name=\"value\" value=\"0\" />\n                <label class=\"switch\">\n                    <input type=\"checkbox\" name=\"value\" value=\"1\"{} />\n                    <span class=\"slider round\"></span>\n                </label>",
            if truthy(Some(value)) {
                " checked=\"checked\""
            } else {
                ""
            }
        ),
        "select" => {
            let mut opts = options(state, s, &page.current_user, &page.lang).await?;
            if s.key == "default_tag" {
                opts.insert(0, (String::new(), "app.options.none".into()));
            }
            let mut out = String::from("<select name=\"value\" class=\"form-control\">");
            for (k, label) in opts {
                // PHP `==`: a NULL value matches the "" option.
                let sel = if k == value { "selected" } else { "" };
                out += &format!(
                    "<option value=\"{}\" {sel}>{}</option>",
                    esc(&k),
                    esc(&page.t(&label))
                );
            }
            out + "</select>"
        }
        "textarea" => format!(
            "<textarea name=\"value\" class=\"form-control\" cols=\"44\" rows=\"15\">{}</textarea>",
            esc(value)
        ),
        _ => format!(
            "<input type=\"text\" name=\"value\" class=\"form-control\" value=\"{}\" />",
            esc(value)
        ),
    })
}

/// helper.php `format_bytes($bytes, false)`.
fn format_bytes(bytes: usize) -> String {
    let labels = ["B", "KB", "MB", "GB"];
    let (mut b, mut x) = (bytes as f64, 0);
    while b >= 1024.0 && x < labels.len() - 1 {
        b /= 1024.0;
        x += 1;
    }
    let r = if x >= 2 {
        (b * 100.0).round() / 100.0
    } else {
        b.round()
    };
    format!("{r}{}", labels[x])
}

async fn index(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
) -> Result<Response, AppError> {
    let page = Page::load(&state, &session, &user, "settings.index").await?;
    let all = settings::all(&state.db).await?;
    let mut groups = vec![];
    for g in settings::groups(&state.db).await? {
        let mut rows = vec![];
        for s in all.iter().filter(|s| s.group_id == g.id) {
            rows.push(Row {
                id: s.id,
                label: s.label.clone(),
                list_value: list_value(&state, &page, s, page.settings.get(&s.key)).await?,
                textarea: s.setting_type == "textarea",
                system: s.system,
            });
        }
        groups.push(Group {
            title: g.title,
            settings: rows,
        });
    }
    Ok(view::render(&ListTemplate { page, groups }))
}

async fn edit(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let Some(s) = settings::find(&state.db, id).await? else {
        let lang = view::language(&state, &session).await?;
        session.flash_errors(vec![state.i18n.t(&lang, "app.alert.error.not_exist")]);
        return Ok(view::redirect("/settings"));
    };
    if s.system {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    let page = Page::load(&state, &session, &user, "settings.edit").await?;
    let edit_value = edit_value(&state, &page, &s, page.settings.get(&s.key)).await?;
    Ok(view::render(&EditTemplate {
        id: s.id,
        is_image: s.setting_type == "image",
        max_upload: format_bytes(uploads::MAX_IMAGE),
        label: s.label,
        edit_value,
        page,
    }))
}

/// The user's current upload of an image setting, to remove once a new value replaced it.
async fn old_image(state: &AppState, s: &Setting, user_id: i64) -> sqlx::Result<Option<String>> {
    if s.setting_type != "image" {
        return Ok(None);
    }
    let settings = settings::effective(&state.db, user_id).await?;
    Ok(settings.get(&s.key).map(str::to_string))
}

async fn update(
    State(state): State<AppState>,
    session: Session,
    headers: HeaderMap,
    RequireUser(user): RequireUser,
    Path(id): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let lang = view::language(&state, &session).await?;
    let fail = |msg: &str| {
        // Heimdall flashes `__('app.alert.error.' . $e->getMessage())`, which for
        // messages without a translation is the key itself.
        session.flash_errors(vec![state.i18n.t(&lang, &format!("app.alert.error.{msg}"))]);
        Ok(view::redirect("/settings"))
    };
    let Some(s) = settings::find(&state.db, id).await? else {
        // Heimdall throws `not_exists`, which has no translation; use the key that does.
        return fail("not_exist");
    };
    if s.system {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    if s.key == "custom_js" && !crate::auth::can_manage_shared(&user, &session) {
        return Ok(StatusCode::FORBIDDEN.into_response());
    }
    let form = read_input(&headers, &body).await;
    let value = if s.setting_type == "image" {
        let Some(Upload::Data(file)) = form.file("value") else {
            return fail("file_too_big");
        };
        let Some(ext) = uploads::sniff_image(file, true) else {
            return fail("The value field must be an image.");
        };
        match uploads::store_image(&state.config, "backgrounds", file, ext).await {
            Ok(path) => Some(path),
            Err(e) => {
                tracing::error!("storing background: {e}");
                return fail("file_not_stored");
            }
        }
    } else {
        form.s("value")
    };
    let old = old_image(&state, &s, user.id).await?;
    settings::set_user_value(&state.db, s.id, user.id, value.as_deref()).await?;
    uploads::remove_replaced(&state, old.as_deref(), value.as_deref()).await;
    session.flash_success(state.i18n.t(&lang, "app.alert.success.setting_updated"));
    Ok(view::redirect("/settings"))
}

async fn clear(
    State(state): State<AppState>,
    session: Session,
    RequireUser(user): RequireUser,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let Some(s) = settings::find(&state.db, id).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    if s.key == "custom_js" && !crate::auth::can_manage_shared(&user, &session) {
        return Ok(StatusCode::FORBIDDEN.into_response());
    }
    if !s.system {
        let old = old_image(&state, &s, user.id).await?;
        settings::set_user_value(&state.db, s.id, user.id, Some("")).await?;
        uploads::remove_replaced(&state, old.as_deref(), None).await;
    }
    let lang = view::language(&state, &session).await?;
    session.flash_success(state.i18n.t(&lang, "app.alert.success.setting_updated"));
    Ok(view::redirect("/settings"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_keep_order_and_bytes_format() {
        let o = json_options(Some(r#"{"current":"a","heimdall":"b","_blank":"c"}"#));
        let keys: Vec<_> = o.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["current", "heimdall", "_blank"]);
        assert!(json_options(None).is_empty());
        assert_eq!(format_bytes(10 * 1024 * 1024), "10MB");
        assert_eq!(format_bytes(2048), "2KB");
    }
}
