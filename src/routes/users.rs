//! `Route::resource('users')` (UserController): admin only via `auth::RequireAdmin`.

use askama::Template;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use super::items::validate_file;
use crate::auth::{RequireAdmin, Session};
use crate::db::truthy;
use crate::db::users::{self, User, UserInput};
use crate::state::AppState;
use crate::uploads::{self, Input, read_input};
use crate::view::{self, AppError, Page};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/users", get(index).post(store))
        .route("/users/create", get(create))
        .route(
            "/users/{id}",
            get(show).put(update).patch(update).delete(destroy),
        )
        .route("/users/{id}/edit", get(edit))
        .layer(DefaultBodyLimit::max(uploads::MAX_BODY))
}

#[derive(Template)]
#[template(path = "users/index.html")]
struct IndexTemplate {
    page: Page,
    users: Vec<User>,
    /// Scheme and host for the absolute autologin URLs Laravel's `route()` prints.
    base_url: String,
}

#[derive(Template)]
#[template(path = "users/form.html")]
struct FormTemplate {
    page: Page,
    user: Option<User>,
    avatar: Option<String>,
    public_front: bool,
    autologin: bool,
}

fn base_url(headers: &HeaderMap) -> String {
    let h = |k| headers.get(k).and_then(|v| v.to_str().ok());
    let proto = if h("x-forwarded-proto").is_some_and(|p| p.eq_ignore_ascii_case("https")) {
        "https"
    } else {
        "http"
    };
    let host = h(header::HOST.as_str())
        .filter(|v| {
            !v.is_empty()
                && v.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        })
        .unwrap_or("localhost");
    format!("{proto}://{host}")
}

async fn index(
    State(state): State<AppState>,
    session: Session,
    headers: HeaderMap,
    RequireAdmin(me): RequireAdmin,
) -> Result<Response, AppError> {
    Ok(view::render(&IndexTemplate {
        page: Page::load(&state, &session, &me, "users.index").await?,
        users: users::all(&state.db).await?,
        base_url: base_url(&headers),
    }))
}

async fn create(
    State(state): State<AppState>,
    session: Session,
    RequireAdmin(me): RequireAdmin,
) -> Result<Response, AppError> {
    Ok(view::render(&FormTemplate {
        page: Page::load(&state, &session, &me, "users.create").await?,
        user: None,
        avatar: None,
        // The form defaults public access to on for a new user.
        public_front: true,
        autologin: false,
    }))
}

async fn edit(
    State(state): State<AppState>,
    session: Session,
    RequireAdmin(me): RequireAdmin,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let Some(user) = users::find(&state.db, id).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    Ok(view::render(&FormTemplate {
        page: Page::load(&state, &session, &me, "users.edit").await?,
        avatar: user.avatar.clone().filter(|a| !a.is_empty()),
        public_front: user.public_front,
        autologin: user.autologin.as_deref().is_some_and(|a| !a.is_empty()),
        user: Some(user),
    }))
}

/// UserController::show does nothing.
async fn show(_: RequireAdmin) -> StatusCode {
    StatusCode::OK
}

/// Laravel's validation rules of store/update, with its default messages.
async fn validate(state: &AppState, form: &Input, id: Option<i64>) -> anyhow::Result<Vec<String>> {
    let mut errors = vec![];
    match form.get("username") {
        None => errors.push("The username field is required.".into()),
        Some(u) if u.chars().count() > 255 => {
            errors.push("The username field must not be greater than 255 characters.".into())
        }
        Some(u) => {
            if users::find_by_username(&state.db, u)
                .await?
                .is_some_and(|other| Some(other.id) != id)
            {
                errors.push("The username has already been taken.".into());
            }
        }
    }
    match form.get("email") {
        None => errors.push("The email field is required.".into()),
        Some(e) if !valid_email(e) => {
            errors.push("The email field must be a valid email address.".into())
        }
        _ => {}
    }
    if let Some(p) = form.get("password") {
        // Not in Heimdall: a new password needs 8 characters (Laravel's `min:8` message).
        if p.chars().count() < 8 {
            errors.push("The password field must be at least 8 characters.".into());
        }
        if form.get("password_confirmation") != Some(p) {
            errors.push("The password field confirmation does not match.".into());
        }
    }
    let mut file_errors = vec![];
    validate_file(form, true, &mut file_errors);
    errors.extend(file_errors.into_iter().map(|e| e.1));
    Ok(errors)
}

/// Roughly Laravel's lenient `email` rule: one `@` with text on both sides, no spaces.
fn valid_email(e: &str) -> bool {
    matches!(e.split_once('@'), Some((l, d)) if !l.is_empty() && !d.is_empty() && !d.contains('@'))
        && !e.contains(char::is_whitespace)
}

/// Laravel's `Str::uuid()` (version 4).
fn uuid_v4() -> String {
    let mut b: [u8; 16] = rand::random();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

/// Validates and turns the form into a [`UserInput`] (storing the avatar), or
/// flashes the errors and returns the redirect back to the form.
async fn input<'a>(
    state: &AppState,
    session: &Session,
    form: &'a Input,
    existing: Option<&User>,
    back: &str,
) -> Result<Result<UserInput<'a>, Response>, AppError> {
    let errors = validate(state, form, existing.map(|u| u.id)).await?;
    if !errors.is_empty() {
        session.flash_errors(errors);
        return Ok(Err(view::redirect(back)));
    }
    let avatar = match validate_file(form, true, &mut vec![]) {
        Some((data, ext)) => Some(uploads::store_image(&state.config, "avatars", data, ext).await?),
        None => None,
    };
    let autologin =
        if existing.is_none_or(|user| user.id != 1) && truthy(form.get("autologin_allow")) {
            // A new password also gets a new autologin link: the old link must not outlive it.
            Some(
                existing
                    .filter(|_| form.get("password").is_none())
                    .and_then(|u| u.autologin.clone())
                    .unwrap_or_else(uuid_v4),
            )
        } else {
            None
        };
    Ok(Ok(UserInput {
        username: form.get("username").unwrap_or_default(),
        email: form.get("email").unwrap_or_default(),
        password: match form.get("password") {
            Some(p) => {
                let p = p.to_string();
                Some(tokio::task::spawn_blocking(move || users::hash_password(&p)).await??)
            }
            None => None,
        },
        avatar,
        autologin,
        public_front: truthy(form.get("public_front")),
    }))
}

fn updated(state: &AppState, session: &Session, lang: &str) -> Response {
    session.flash_success(state.i18n.t(lang, "app.alert.success.user_updated"));
    view::redirect("/")
}

async fn store(
    State(state): State<AppState>,
    session: Session,
    headers: HeaderMap,
    RequireAdmin(_): RequireAdmin,
    body: Bytes,
) -> Result<Response, AppError> {
    let form = read_input(&headers, &body).await;
    let u = match input(&state, &session, &form, None, "/users/create").await? {
        Ok(u) => u,
        Err(back) => return Ok(back),
    };
    if let Err(e) = users::insert(&state.db, &u).await {
        if let Some(path) = u.avatar.as_deref() {
            uploads::remove_stored(&state.config, path).await;
        }
        return Err(e.into());
    }
    let lang = view::language(&state, &session).await?;
    // Heimdall flashes "user_updated" on create too.
    Ok(updated(&state, &session, &lang))
}

async fn update(
    State(state): State<AppState>,
    session: Session,
    headers: HeaderMap,
    RequireAdmin(_): RequireAdmin,
    Path(id): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let Some(user) = users::find(&state.db, id).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let form = read_input(&headers, &body).await;
    let back = format!("/users/{id}/edit");
    let u = match input(&state, &session, &form, Some(&user), &back).await? {
        Ok(u) => u,
        Err(back) => return Ok(back),
    };
    if let Err(e) = users::update(&state.db, id, &u).await {
        if let Some(path) = u.avatar.as_deref() {
            uploads::remove_stored(&state.config, path).await;
        }
        return Err(e.into());
    }
    // No new avatar keeps the stored one (COALESCE): only a replaced one is removed.
    if u.avatar.is_some() {
        uploads::remove_replaced(&state, user.avatar.as_deref(), u.avatar.as_deref()).await;
    }
    let lang = view::language(&state, &session).await?;
    Ok(updated(&state, &session, &lang))
}

async fn destroy(
    State(state): State<AppState>,
    session: Session,
    RequireAdmin(_): RequireAdmin,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    if users::find(&state.db, id).await?.is_none() {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    // Heimdall returns nothing (an empty 200) for user 1.
    if id == 1 {
        return Ok(StatusCode::OK.into_response());
    }
    for file in users::delete(&state.db, id).await? {
        uploads::remove_stored(&state.config, &file).await;
    }
    let lang = view::language(&state, &session).await?;
    session.flash_success(state.i18n.t(&lang, "app.alert.success.user_deleted"));
    Ok(view::redirect("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_and_email() {
        let u = uuid_v4();
        assert_eq!(u.len(), 36);
        assert_eq!(&u[14..15], "4");
        assert!(valid_email("a@b.test"));
        assert!(!valid_email("a@"));
        assert!(!valid_email("ab.test"));
        assert!(!valid_email("a b@c"));
    }

    #[test]
    fn base_url_sanitizes_headers() {
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-proto", "javascript".parse().unwrap());
        h.insert(header::HOST, "evil.test\" onclick=\"x".parse().unwrap());
        assert_eq!(base_url(&h), "http://localhost");
        h.insert("x-forwarded-proto", "HTTPS".parse().unwrap());
        h.insert(header::HOST, "dash.example.test:8443".parse().unwrap());
        assert_eq!(base_url(&h), "https://dash.example.test:8443");
    }
}
