//! Cookie session, CSRF, Laravel method spoofing, current-user extractors and the
//! login/logout/userselect/autologin routes (Heimdall's LoginController and
//! UserController::selectUser, CheckAllowed middleware).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, FromRequestParts, Path, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header, request::Parts};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum_extra::extract::PrivateCookieJar;
use axum_extra::extract::cookie::{Cookie, SameSite};
use serde::{Deserialize, Serialize};

use crate::db::users::{self, User};
use crate::state::AppState;
use crate::view::{self, AppError, Page};

const COOKIE: &str = "rdash_session";
/// POST routes Heimdall excludes from CSRF checks (bootstrap/app.php).
const CSRF_EXEMPT: &[&str] = &["/order", "/appload", "/test_config"];
/// Upper bound for buffering form bodies to read `_method`/`_token`.
const FORM_LIMIT: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Flash {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SessionData {
    /// Heimdall's `session('current_user')`: whose dashboard is shown.
    #[serde(default)]
    current_user: Option<i64>,
    /// Laravel `Auth::user()`: who is logged in with a password.
    #[serde(default)]
    auth_user: Option<i64>,
    /// Tail of the user's password hash at login: a password change ends every session.
    #[serde(default)]
    auth_tag: String,
    #[serde(default)]
    csrf: String,
    #[serde(default)]
    intended: Option<String>,
    /// Flash set during this request, shown on the next one.
    #[serde(default)]
    flash: Flash,
    /// Flash from the previous request, readable now; not stored again.
    #[serde(skip)]
    old_flash: Flash,
}

/// Per-request handle to the session; changes are written back to the cookie.
#[derive(Clone)]
pub struct Session(Arc<Mutex<SessionData>>);

impl Session {
    fn with<R>(&self, f: impl FnOnce(&mut SessionData) -> R) -> R {
        f(&mut self.0.lock().unwrap())
    }
    pub fn csrf_token(&self) -> String {
        self.with(|s| s.csrf.clone())
    }
    pub fn current_user_id(&self) -> Option<i64> {
        self.with(|s| s.current_user)
    }
    pub fn set_current_user(&self, id: Option<i64>) {
        self.with(|s| s.current_user = id)
    }
    pub fn auth_user_id(&self) -> Option<i64> {
        self.with(|s| s.auth_user)
    }
    pub fn login(&self, user: &User) {
        let tag = password_tag(user);
        self.with(|s| {
            s.auth_user = Some(user.id);
            s.auth_tag = tag;
        })
    }
    fn auth_tag(&self) -> String {
        self.with(|s| s.auth_tag.clone())
    }
    /// `Auth::logout()`: keeps the selected user.
    pub fn logout(&self) {
        self.with(|s| s.auth_user = None)
    }
    /// `session()->invalidate()` + `regenerateToken()`.
    pub fn invalidate(&self) {
        self.with(|s| {
            *s = SessionData {
                csrf: random_token(),
                ..Default::default()
            }
        })
    }
    pub fn flash_success(&self, msg: impl Into<String>) {
        self.with(|s| s.flash.success = Some(msg.into()))
    }
    pub fn flash_errors(&self, errors: Vec<String>) {
        self.with(|s| s.flash.errors = errors)
    }
    /// Messages flashed by the previous request.
    pub fn old_flash(&self) -> Flash {
        self.with(|s| s.old_flash.clone())
    }
    pub fn set_intended(&self, url: String) {
        self.with(|s| s.intended = Some(url))
    }
    /// `redirect()->intended('/')` target.
    pub fn take_intended(&self) -> String {
        self.with(|s| s.intended.take())
            .unwrap_or_else(|| "/".into())
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Session {
    type Rejection = StatusCode;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Session>()
            .cloned()
            .ok_or(StatusCode::INTERNAL_SERVER_ERROR)
    }
}

fn random_token() -> String {
    (0..40)
        .map(|_| {
            let c = rand::random_range(0..62u8);
            (match c {
                0..=9 => b'0' + c,
                10..=35 => b'a' + c - 10,
                _ => b'A' + c - 36,
            }) as char
        })
        .collect()
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Laravel's `expectsJson()`, roughly: AJAX or an Accept header asking for JSON.
pub fn expects_json(headers: &HeaderMap) -> bool {
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("");
    h("x-requested-with").eq_ignore_ascii_case("XMLHttpRequest")
        || h("accept").contains("/json")
        || h("accept").contains("+json")
}

/// Reads `_method` and `_token` from a urlencoded or multipart body.
async fn form_fields(headers: &HeaderMap, body: &[u8]) -> (Option<String>, Option<String>) {
    let ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let (mut method, mut token) = (None, None);
    if ct.starts_with("application/x-www-form-urlencoded") {
        for (k, v) in form_urlencoded_pairs(body) {
            match k.as_str() {
                "_method" => method = Some(v),
                "_token" => token = Some(v),
                _ => {}
            }
        }
    } else if let Ok(boundary) = multer::parse_boundary(ct) {
        let mut mp = multer::Multipart::with_reader(body, boundary);
        while let Ok(Some(field)) = mp.next_field().await {
            let name = field.name().unwrap_or("").to_string();
            if name == "_method" || name == "_token" {
                let v = field.text().await.ok();
                if name == "_method" {
                    method = v;
                } else {
                    token = v;
                }
            }
        }
    }
    (method, token)
}

fn form_urlencoded_pairs(body: &[u8]) -> Vec<(String, String)> {
    serde_urlencoded::from_bytes::<Vec<(String, String)>>(body).unwrap_or_default()
}

fn is_form(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| {
            ct.starts_with("application/x-www-form-urlencoded")
                || ct.starts_with("multipart/form-data")
        })
}

/// Loads the session cookie, applies `_method` spoofing, checks the CSRF token on
/// unsafe methods and writes the session back. Runs before routing.
pub async fn session_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let jar = PrivateCookieJar::from_headers(req.headers(), state.cookie_key.clone());
    let mut data: SessionData = jar
        .get(COOKIE)
        .and_then(|c| serde_json::from_str(c.value()).ok())
        .unwrap_or_default();
    if data.csrf.is_empty() {
        data.csrf = random_token();
    }
    let stored = serde_json::to_string(&data).unwrap_or_default();
    data.old_flash = std::mem::take(&mut data.flash);

    let (mut parts, body) = req.into_parts();
    let mut form_token = None;
    let body = if parts.method == Method::POST && is_form(&parts.headers) {
        let bytes = match axum::body::to_bytes(body, FORM_LIMIT).await {
            Ok(b) => b,
            Err(_) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
        };
        let (method, token) = form_fields(&parts.headers, &bytes).await;
        if let Some(m) = method.map(|m| m.to_ascii_uppercase()) {
            match m.as_str() {
                "PUT" => parts.method = Method::PUT,
                "PATCH" => parts.method = Method::PATCH,
                "DELETE" => parts.method = Method::DELETE,
                _ => {}
            }
        }
        form_token = token;
        Body::from(bytes)
    } else {
        body
    };

    let unsafe_method = !matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS);
    if unsafe_method && !CSRF_EXEMPT.contains(&parts.uri.path()) {
        let token = form_token.or_else(|| {
            parts
                .headers
                .get("x-csrf-token")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        });
        if !token.is_some_and(|t| ct_eq(t.as_bytes(), data.csrf.as_bytes())) {
            return if expects_json(&parts.headers) {
                (
                    StatusCode::from_u16(419).unwrap(),
                    axum::Json(serde_json::json!({"message": "CSRF token mismatch."})),
                )
                    .into_response()
            } else {
                (StatusCode::from_u16(419).unwrap(), "Page Expired").into_response()
            };
        }
    }

    let session = Session(Arc::new(Mutex::new(data)));
    let mut req = Request::from_parts(parts, body);
    req.extensions_mut().insert(session.clone());
    let res = next.run(req).await;

    let now = session.with(|s| serde_json::to_string(s).unwrap_or_default());
    if now == stored {
        return res;
    }
    let cookie = Cookie::build((COOKIE, now))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax)
        // Laravel's remember-me lifetime; the session is the login.
        .max_age(time::Duration::days(5 * 365))
        .build();
    (jar.add(cookie), res).into_response()
}

/// Heimdall's `User::currentUser()`: the selected user, else the first public user,
/// else the first user (and remembers that choice in the session).
pub struct CurrentUser(pub User);

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let session = Session::from_request_parts(parts, state)
            .await
            .map_err(|_| AppError::msg("no session"))?;
        if let Some(id) = session.current_user_id()
            && let Some(u) = users::find(&state.db, id).await?
        {
            return Ok(CurrentUser(u));
        }
        let u = users::default_user(&state.db)
            .await?
            .ok_or_else(|| AppError::msg("no users in database"))?;
        session.set_current_user(Some(u.id));
        Ok(CurrentUser(u))
    }
}

/// Last 16 chars of the bcrypt hash (digest part), empty without a password.
fn password_tag(user: &User) -> String {
    let h = user.password.as_deref().unwrap_or("");
    h[h.len().saturating_sub(16)..].to_string()
}

/// `User::isOpenToVisitor()`: no password, or the visitor is logged in as this user.
pub fn is_open_to_visitor(user: &User, session: &Session) -> bool {
    !user.has_password()
        || (session.auth_user_id() == Some(user.id)
            && ct_eq(session.auth_tag().as_bytes(), password_tag(user).as_bytes()))
}

/// Laravel's unauthenticated response: 401 JSON for AJAX, else redirect to the
/// login page, remembering a GET URL as the intended one.
fn unauthenticated(parts: &Parts, session: &Session) -> Response {
    if expects_json(&parts.headers) {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(serde_json::json!({"message": "Unauthenticated."})),
        )
            .into_response();
    }
    if parts.method == Method::GET {
        session.set_intended(
            parts
                .uri
                .path_and_query()
                .map(|p| p.as_str().to_string())
                .unwrap_or_else(|| "/".into()),
        );
    }
    view::redirect("/login")
}

/// The `allowed` middleware (CheckAllowed) for every route but the dashboard.
pub struct RequireUser(pub User);

impl FromRequestParts<AppState> for RequireUser {
    type Rejection = Response;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let CurrentUser(user) = CurrentUser::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        let session = Session::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        if is_open_to_visitor(&user, &session) {
            Ok(RequireUser(user))
        } else {
            Err(unauthenticated(parts, &session))
        }
    }
}

/// CheckAllowed for `dash` and `tags.show`: a user with `public_front` is visible to anyone.
pub struct AllowPublic(pub User);

impl FromRequestParts<AppState> for AllowPublic {
    type Rejection = Response;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let CurrentUser(user) = CurrentUser::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        if user.public_front {
            return Ok(AllowPublic(user));
        }
        let RequireUser(user) = RequireUser::from_request_parts(parts, state).await?;
        Ok(AllowPublic(user))
    }
}

/// CheckAllowed for `users*` routes: only user 1, others are sent to the dashboard.
pub struct RequireAdmin(pub User);

impl FromRequestParts<AppState> for RequireAdmin {
    type Rejection = Response;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let CurrentUser(user) = CurrentUser::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        if user.id != 1 {
            return Err(view::redirect("/"));
        }
        let RequireUser(user) = RequireUser::from_request_parts(parts, state).await?;
        Ok(RequireAdmin(user))
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/login", get(login_form).post(login))
        .route("/logout", post(logout))
        .route("/userselect", get(select_user))
        .route("/userselect/{user}", get(set_user))
        .route("/autologin/{uuid}", get(autologin))
        .route("/home", get(home))
}

/// The `guest` middleware: a logged-in visitor goes to the intended URL.
fn guest(session: &Session) -> Option<Response> {
    let logged_in = session.auth_user_id().is_some();
    logged_in.then(|| view::redirect(&session.take_intended()).into_response())
}

async fn login_form(
    State(state): State<AppState>,
    session: Session,
    CurrentUser(user): CurrentUser,
) -> Result<Response, AppError> {
    if let Some(r) = guest(&session) {
        return Ok(r);
    }
    let page = Page::load(&state, &session, &user, "login").await?;
    Ok(view::render(&view::LoginTemplate { page, user }))
}

#[derive(Deserialize)]
struct LoginForm {
    password: Option<String>,
}

const MAX_ATTEMPTS: u32 = 5;
const DECAY: Duration = Duration::from_secs(60);

async fn login(
    State(state): State<AppState>,
    session: Session,
    CurrentUser(user): CurrentUser,
    connect: Option<axum::Extension<ConnectInfo<std::net::SocketAddr>>>,
    axum::Form(form): axum::Form<LoginForm>,
) -> Result<Response, AppError> {
    if let Some(r) = guest(&session) {
        return Ok(r);
    }
    let back = view::redirect("/login");
    let password = form.password.unwrap_or_default();
    if password.is_empty() {
        session.flash_errors(vec!["The password field is required.".into()]);
        return Ok(back);
    }
    // shortcut: keyed on the peer address; behind a proxy every visitor shares it.
    let ip = connect.map(|c| c.0.0.ip().to_string()).unwrap_or_default();
    let key = format!("{}|{ip}", user.username.to_lowercase());
    if state.limiter.too_many(&key, MAX_ATTEMPTS, DECAY) {
        session.flash_errors(vec![format!(
            "Too many login attempts. Please try again in {} seconds.",
            DECAY.as_secs()
        )]);
        return Ok(back);
    }
    // Auth::attempt looks the user up by username (the selected user's).
    let found = users::find_by_username(&state.db, &user.username).await?;
    // bcrypt (cost 10-12) takes 50-250 ms: keep it off the async workers.
    let found = match found {
        Some(u) => {
            tokio::task::spawn_blocking(move || u.verify_password(&password).then_some(u)).await?
        }
        None => None,
    };
    match found {
        Some(u) => {
            state.limiter.clear(&key);
            session.login(&u);
            Ok(view::redirect(&session.take_intended()).into_response())
        }
        None => {
            state.limiter.hit(&key, MAX_ATTEMPTS, DECAY);
            session.flash_errors(vec!["These credentials do not match our records.".into()]);
            Ok(back)
        }
    }
}

async fn logout(session: Session) -> Response {
    session.invalidate();
    view::redirect("/")
}

async fn select_user(
    State(state): State<AppState>,
    session: Session,
) -> Result<Response, AppError> {
    session.logout();
    let users = users::all(&state.db).await?;
    let lang = view::language(&state, &session).await?;
    Ok(view::render(&view::UserSelectTemplate {
        page: view::UsersPage::load(&state, &session, lang).await?,
        users,
    }))
}

async fn set_user(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let Some(user) = users::find(&state.db, id).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    session.logout();
    session.set_current_user(Some(user.id));
    Ok(view::redirect("/"))
}

async fn autologin(
    State(state): State<AppState>,
    session: Session,
    Path(uuid): Path<String>,
) -> Result<Response, AppError> {
    session.logout();
    if let Some(user) = users::find_by_autologin(&state.db, &uuid).await? {
        session.login(&user);
        session.set_current_user(Some(user.id));
    }
    Ok(view::redirect("/"))
}

/// HomeController: behind the `auth` middleware, then back to the dashboard.
async fn home(session: Session, req: Request) -> Response {
    let (parts, _) = req.into_parts();
    if session.auth_user_id().is_none() {
        return unauthenticated(&parts, &session);
    }
    view::redirect("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_shape() {
        let t = random_token();
        assert_eq!(t.len(), 40);
        assert!(t.chars().all(|c| c.is_ascii_alphanumeric()));
        assert!(ct_eq(t.as_bytes(), t.as_bytes()));
        assert!(!ct_eq(b"a", b"b"));
    }
}
