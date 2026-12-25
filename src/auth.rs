//! Cookie session, CSRF, Laravel method spoofing, current-user extractors and the
//! login/logout/userselect/autologin routes (Heimdall's LoginController and
//! UserController::selectUser, CheckAllowed middleware).

use anyhow::Context;
use std::collections::HashMap;
use std::future::poll_fn;
use std::net::IpAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::body::{Body, HttpBody};
use axum::extract::{ConnectInfo, DefaultBodyLimit, FromRequestParts, Path, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header, request::Parts};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{RequestExt, Router};
use axum_extra::extract::cookie::{Cookie, SameSite};
use axum_extra::extract::{CookieJar, PrivateCookieJar};
use serde::{Deserialize, Serialize};

use crate::db::users::{self, User};
use crate::state::AppState;
use crate::view::{self, AppError, Page};

const COOKIE: &str = "rdash_session";
/// A cookie with SameSite=Strict: browsers leave it out of every request another site started.
const SAME_SITE_COOKIE: &str = "rdash_same_site";
/// POST routes Heimdall excludes from CSRF checks (bootstrap/app.php). Kept: Heimdall's
/// bundled JS posts to them without a token (no ajaxSetup header); the session cookie is
/// SameSite=Lax, so a cross-site POST arrives without a session anyway.
const CSRF_EXEMPT: &[&str] = &["/order", "/appload", "/test_config"];
/// GET routes that change data (Heimdall's links and its bundled JS use GET for them). The CSRF token
/// cannot guard a GET, so a request another site started is refused ([`cross_site_mutation`]);
/// SameSite=Lax would still send the session on a cross-site link.
const MUTATING_GET: &[&str] = &[
    "/settings/clear/",
    "/items/pin/",
    "/items/unpin/",
    "/items/restore/",
    "/items/pintoggle/",
    "/tag/add/",
    "/tag/restore/",
    "/check_app_list",
];

/// A browser that did not send [`SAME_SITE_COOKIE`]: its first visit, or another site's request.
/// Scripts are not meant, no site can make them send a request: curl, and PowerShell, whose name
/// follows a browser's `Mozilla/5.0`.
fn unmarked_browser(headers: &HeaderMap) -> bool {
    headers.get(header::USER_AGENT).is_some_and(|ua| {
        let ua = String::from_utf8_lossy(ua.as_bytes());
        ua.starts_with("Mozilla/") && !ua.contains("PowerShell/")
    }) && CookieJar::from_headers(headers)
        .get(SAME_SITE_COOKIE)
        .is_none()
}

/// Sets [`SAME_SITE_COOKIE`]. It is no secret and not `Secure`: `https://nas.lan` and
/// `http://nas.lan:8080` share their cookies, and HTTP could neither send nor replace a secure one.
fn mark_browser(res: Response) -> Response {
    let mark = Cookie::build((SAME_SITE_COOKIE, "1"))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Strict)
        .max_age(time::Duration::days(400))
        .build();
    (CookieJar::new().add(mark), res).into_response()
}

/// A request another site started to a route the CSRF token does not guard: a [`MUTATING_GET`]
/// route, or a [`CSRF_EXEMPT`] POST (reachable cross-site for a passwordless, cookie-less user).
fn cross_site_mutation(parts: &Parts) -> bool {
    let path = parts.uri.path();
    (MUTATING_GET.iter().any(|p| path.starts_with(p)) || CSRF_EXEMPT.contains(&path))
        && match parts.headers.get("sec-fetch-site") {
            Some(site) => !matches!(site.as_bytes(), b"same-origin" | b"none"),
            // Browsers do not send it to a plain-HTTP address. Referer is no substitute: a link
            // with `rel=noreferrer` has none.
            None => unmarked_browser(&parts.headers),
        }
}

/// Large form bodies buffered at the same time (up to ~11 MB each); others wait for a slot. Only
/// visitors who may use the dashboard get one, or stalled strangers would block every upload.
static FORM_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
/// Bodies declared up to this size (login, settings, ...) skip the slots, so stalled
/// uploads cannot hold up a login.
const SMALL_FORM: u64 = 64 * 1024;
/// Reads a refused upload to its end without keeping it: a browser shows the answer only after it
/// sent everything, and reports a connection closed before that as a network error.
async fn discard(mut body: Body) {
    let mut left = crate::uploads::MAX_BODY;
    let read = async {
        while let Some(Ok(frame)) = poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
            match left.checked_sub(frame.data_ref().map_or(0, |d| d.len())) {
                Some(n) => left = n,
                None => break,
            }
        }
    };
    let _ = tokio::time::timeout(FORM_TIMEOUT, read).await;
}

/// How long a large body waits for a slot before the server answers 503.
const SLOT_WAIT: Duration = Duration::from_secs(10);
/// Time allowed to send a form body.
const FORM_TIMEOUT: Duration = Duration::from_secs(120);

/// A login ends this long after it was made, checked on the server (not only by the cookie's Max-Age).
const SESSION_MAX_AGE_MS: i64 = 30 * 24 * 3600 * 1000;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Logout revocations in `<config>/revoked-sessions.json` (the Heimdall database stays untouched):
/// per user, logins made before this time (unix ms) are void, so a copied cookie dies at logout.
#[derive(Default)]
pub struct Revoked {
    path: Option<PathBuf>,
    before: Mutex<HashMap<i64, i64>>,
}

impl Revoked {
    pub fn load(path: PathBuf) -> Self {
        let before = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
                tracing::warn!(
                    "parsing {}: {e}; starting with empty revocations",
                    path.display()
                );
                HashMap::new()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Err(e) => {
                tracing::warn!(
                    "reading {}: {e}; starting with empty revocations",
                    path.display()
                );
                HashMap::new()
            }
        };
        Revoked {
            path: Some(path),
            before: Mutex::new(before),
        }
    }

    /// The login of `user` made at `issued` is neither expired nor revoked.
    fn valid(&self, user: i64, issued: i64) -> bool {
        let before = self.before.lock().unwrap().get(&user).copied().unwrap_or(0);
        issued > before && now_ms() - issued < SESSION_MAX_AGE_MS
    }

    /// Timestamp for a new login of `user`, strictly after any revocation cutoff even within
    /// the same millisecond or under slight clock skew.
    fn issue(&self, user: i64) -> i64 {
        let before = self.before.lock().unwrap().get(&user).copied().unwrap_or(0);
        now_ms().max(before.saturating_add(1))
    }

    /// Ends every login of `user` made until now (including any issued ahead of wall time by
    /// `issue()` during clock skew). The file is written under the lock, so a stale snapshot never
    /// replaces a newer one. On error the revocation still holds in memory and is saved next time.
    fn revoke(&self, user: i64) -> std::io::Result<()> {
        let mut b = self.before.lock().unwrap();
        let prev = b.get(&user).copied().unwrap_or(0);
        let cut = now_ms().max(prev.saturating_add(1));
        b.insert(user, cut);
        let Some(path) = &self.path else {
            return Ok(());
        };
        let tmp = path.with_extension(format!("json.{}.tmp", random_token()));
        let data = serde_json::to_vec(&*b)?;
        crate::write_private(&tmp, &data)
            .and_then(|()| std::fs::rename(&tmp, path))
            .inspect_err(|_| {
                let _ = std::fs::remove_file(&tmp);
            })
    }
}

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
    /// Password proof for sensitive capabilities. Old sessions and autologin URLs do not have it.
    #[serde(default)]
    password_verified: bool,
    /// Tail of the user's password hash at login: a password change ends every session.
    #[serde(default)]
    auth_tag: String,
    /// When the login was made (unix ms): logins expire and logout revokes them on the server.
    #[serde(default)]
    issued: i64,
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
    pub fn login(&self, user: &User, password_verified: bool, issued: i64) {
        let tag = password_tag(user);
        self.with(|s| {
            s.auth_user = Some(user.id);
            s.password_verified = password_verified;
            s.auth_tag = tag;
            s.issued = issued;
        })
    }
    /// `session()->regenerateToken()`.
    fn regenerate_token(&self) {
        self.with(|s| s.csrf = random_token())
    }
    fn auth_tag(&self) -> String {
        self.with(|s| s.auth_tag.clone())
    }
    /// `Auth::logout()`: keeps the selected user.
    pub fn logout(&self) {
        self.with(|s| {
            s.auth_user = None;
            s.password_verified = false;
            s.auth_tag.clear();
            s.issued = 0;
        })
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

/// 40 random alphanumeric characters (Laravel's `Str::random(40)`: tokens, file names).
pub(crate) fn random_token() -> String {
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

/// A body Laravel reads `_token`/`_method` from: forms and JSON.
fn is_form(headers: &HeaderMap) -> bool {
    matches!(
        crate::uploads::media_type(headers).as_str(),
        "application/x-www-form-urlencoded" | "multipart/form-data" | "application/json"
    )
}

/// Loads the session cookie, applies `_method` spoofing, checks the CSRF token on
/// unsafe methods and writes the session back. Runs before routing.
pub async fn session_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let jar = PrivateCookieJar::from_headers(req.headers(), state.cookie_key.clone());
    let cookie_raw = jar.get(COOKIE).map(|c| c.value().to_string());
    let mut data: SessionData = cookie_raw
        .as_deref()
        .and_then(|v| serde_json::from_str(v).ok())
        .unwrap_or_default();
    if data.csrf.is_empty() {
        data.csrf = random_token();
    }
    data.old_flash = std::mem::take(&mut data.flash);
    // An expired or revoked login is dropped (and the cookie rewritten without it).
    if let Some(user) = data.auth_user
        && !state.revoked.valid(user, data.issued)
    {
        data.auth_user = None;
        data.auth_tag.clear();
        data.issued = 0;
    }

    let (mut parts, body) = req.into_parts();
    let unmarked = unmarked_browser(&parts.headers);
    if cross_site_mutation(&parts) {
        let res = (StatusCode::FORBIDDEN, "Cross-site request refused").into_response();
        // Marked here too, or a page that was open before the cookie existed stays refused.
        return if unmarked { mark_browser(res) } else { res };
    }
    let secure = parts.uri.scheme_str() == Some("https")
        || parts
            .headers
            .get("x-forwarded-proto")
            .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"https"));
    let session = Session(Arc::new(Mutex::new(data)));
    parts.extensions.insert(session.clone());
    let mut form_token = None;
    // Held until the response: caps the memory buffered form bodies can pin at once.
    let mut _slot = None;
    let body = if parts.method == Method::POST && is_form(&parts.headers) {
        let declared = parts
            .headers
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
        let small = declared.is_some_and(|n| n <= SMALL_FORM);
        // For a stranger's large body: the login page, as when a login ended while a form was open.
        let mut stranger = None;
        if !small {
            stranger = RequireUser::from_request_parts(&mut parts, &state)
                .await
                .err();
        }
        if let Some(login) = stranger.take_if(|_| declared.is_some()) {
            discard(body).await;
            return login;
        }
        let small = small || stranger.is_some();
        if !small {
            match tokio::time::timeout(SLOT_WAIT, FORM_SLOTS.acquire()).await {
                Ok(permit) => _slot = Some(permit.expect("semaphore is never closed")),
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
        }
        let limit = if small {
            SMALL_FORM as usize
        } else {
            crate::uploads::body_limit(&parts.headers)
        };
        // A client trickling its body must not hold a slot for ever.
        let read = tokio::time::timeout(FORM_TIMEOUT, axum::body::to_bytes(body, limit));
        let bytes = match read.await {
            Ok(Ok(b)) => b,
            Ok(Err(_)) => {
                return stranger.unwrap_or_else(|| StatusCode::PAYLOAD_TOO_LARGE.into_response());
            }
            Err(_) => return StatusCode::REQUEST_TIMEOUT.into_response(),
        };
        let (method, token) = crate::uploads::read_form_controls(&parts.headers, &bytes).await;
        match method.map(|m| m.to_ascii_uppercase()).as_deref() {
            Some("PUT") => parts.method = Method::PUT,
            Some("PATCH") => parts.method = Method::PATCH,
            Some("DELETE") => parts.method = Method::DELETE,
            _ => {}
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
        if !token.is_some_and(|t| ct_eq(t.as_bytes(), session.csrf_token().as_bytes())) {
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

    let is_health = parts.uri.path() == "/health";
    // The handler reads PUT, PATCH and other content types itself. Refused here, a large body cannot
    // look like a form with empty fields. Routes may lower the limit.
    let limit = DefaultBodyLimit::max(crate::uploads::body_limit(&parts.headers));
    let mut req = Request::from_parts(parts, body);
    limit.apply(&mut req);
    let mut res = next.run(req.with_limited_body()).await;

    let now = session.with(|s| serde_json::to_string(s).unwrap_or_default());
    if is_health {
        return res;
    }
    if cookie_raw.as_deref() != Some(now.as_str()) {
        let cookie = Cookie::build((COOKIE, now))
            .path("/")
            .http_only(true)
            .same_site(SameSite::Lax)
            .secure(secure)
            .max_age(time::Duration::milliseconds(SESSION_MAX_AGE_MS))
            .build();
        res = (jar.add(cookie), res).into_response();
    }
    if unmarked { mark_browser(res) } else { res }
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
    !user.has_password() || owns_session(user, session)
}

/// Read-only passwordless compatibility is not proof of an authenticated identity.
pub(crate) fn is_signed_in_as(user: &User, session: &Session) -> bool {
    user.has_password() && session.with(|s| s.password_verified) && owns_session(user, session)
}

fn owns_session(user: &User, session: &Session) -> bool {
    session.auth_user_id() == Some(user.id)
        && ct_eq(session.auth_tag().as_bytes(), password_tag(user).as_bytes())
}

pub(crate) fn can_manage_shared(user: &User, session: &Session) -> bool {
    user.id == 1 && is_signed_in_as(user, session)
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

/// An authenticated, non-passwordless session is required for server-side requests.
pub struct RequireSignedIn(pub User);

impl FromRequestParts<AppState> for RequireSignedIn {
    type Rejection = Response;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let CurrentUser(user) = CurrentUser::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        let session = Session::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        if is_signed_in_as(&user, &session) {
            Ok(RequireSignedIn(user))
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
        let RequireSignedIn(user) = RequireSignedIn::from_request_parts(parts, state).await?;
        Ok(RequireAdmin(user))
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/login", get(login_form).post(login))
        .route("/logout", post(logout))
        .route("/userselect", get(select_user))
        // Switching logs out, so it is a POST with the CSRF token: a link on another site cannot do it.
        .route(
            "/userselect/{user}",
            get(|| async { view::redirect("/userselect") }).post(set_user),
        )
        .route("/autologin/{uuid}", get(autologin))
        .route("/home", get(home))
}

/// The `guest` middleware: a logged-in visitor goes to the intended URL. A login that a
/// password change ended is dropped here, so the form shows instead of a redirect loop.
async fn guest(state: &AppState, session: &Session) -> anyhow::Result<Option<Response>> {
    let Some(id) = session.auth_user_id() else {
        return Ok(None);
    };
    // A legacy or autologin session may open the form to supply password proof.
    if !session.with(|s| s.password_verified) {
        return Ok(None);
    }
    match users::find(&state.db, id).await? {
        Some(u) if ct_eq(session.auth_tag().as_bytes(), password_tag(&u).as_bytes()) => {
            Ok(Some(view::redirect(&session.take_intended())))
        }
        _ => {
            session.logout();
            Ok(None)
        }
    }
}

async fn login_form(
    State(state): State<AppState>,
    session: Session,
    CurrentUser(user): CurrentUser,
) -> Result<Response, AppError> {
    if let Some(r) = guest(&state, &session).await? {
        return Ok(r);
    }
    let page = Page::load(&state, &session, &user, "login").await?;
    Ok(view::render(&view::LoginTemplate { page, user }))
}

#[derive(Default, Deserialize)]
struct LoginForm {
    password: Option<String>,
}

/// `RDASH_TRUSTED_PROXIES`: comma-separated IPs/CIDRs (or `*`, any direct peer) whose
/// `X-Forwarded-For` is believed. Unset: the peer address is the client (no header is trusted).
static TRUSTED_PROXIES: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
    std::env::var("RDASH_TRUSTED_PROXIES")
        .unwrap_or_default()
        .split(',')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
});

/// `ip` is inside `net` (`*`, an address, or `addr/prefix`).
fn in_net(ip: IpAddr, net: &str) -> bool {
    if net == "*" {
        return true;
    }
    let (addr, bits) = net.split_once('/').unwrap_or((net, ""));
    let Ok(addr) = addr.parse::<IpAddr>() else {
        return false;
    };
    let unmap = |ip: IpAddr| match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    };
    let ip = unmap(ip);
    // A configured `::ffff:a.b.c.d/n` is the IPv4 network `a.b.c.d/(n-96)`.
    let (addr, bits) = match (addr, unmap(addr), bits.parse::<u32>()) {
        (IpAddr::V6(_), v4 @ IpAddr::V4(_), Ok(n)) if n >= 96 => (v4, (n - 96).to_string()),
        (IpAddr::V6(_), v4 @ IpAddr::V4(_), _) => (v4, bits.to_string()),
        (a, _, _) => (a, bits.to_string()),
    };
    let bits = bits.as_str();
    let (a, b, width) = match (ip, addr) {
        (IpAddr::V4(a), IpAddr::V4(b)) => (a.to_bits() as u128, b.to_bits() as u128, 32),
        (IpAddr::V6(a), IpAddr::V6(b)) => (a.to_bits(), b.to_bits(), 128),
        _ => return false,
    };
    let bits: u32 = match bits {
        "" => width,
        b => match b.parse() {
            Ok(n) if n <= width => n,
            _ => return false,
        },
    };
    // Compare the top `bits` bits of the `width`-bit addresses.
    let shift = width - bits;
    bits == 0 || (a >> shift) == (b >> shift)
}

/// The client address for the login throttle: the peer, or, when the peer is a trusted
/// proxy, the right-most `X-Forwarded-For` entry that is not itself a trusted proxy.
pub(crate) fn client_ip(peer: IpAddr, headers: &HeaderMap) -> IpAddr {
    client_ip_with(peer, headers, &TRUSTED_PROXIES)
}

fn client_ip_with(peer: IpAddr, headers: &HeaderMap, trusted: &[String]) -> IpAddr {
    if !trusted.iter().any(|n| in_net(peer, n)) {
        return peer;
    }
    // As in Laravel, `*` (or `/0`) trusts whoever connects, not the header's entries: with every
    // entry trusted the walk would end at the left-most one, which the client writes itself.
    let is_trusted = |ip: IpAddr| {
        trusted
            .iter()
            .any(|n| n != "*" && !n.ends_with("/0") && in_net(ip, n))
    };
    let hops: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .collect();
    let mut client = peer;
    for hop in hops.into_iter().rev() {
        // An unreadable hop ends the walk: never skip past it to an earlier, client-set entry.
        let Some(ip) = parse_hop(hop) else { break };
        client = ip;
        if !is_trusted(ip) {
            break;
        }
    }
    client
}

/// One `X-Forwarded-For` entry: `1.2.3.4`, `1.2.3.4:5678`, `::1` or `[::1]:80`.
fn parse_hop(hop: &str) -> Option<IpAddr> {
    let hop = hop.trim();
    hop.parse()
        .ok()
        .or_else(|| hop.parse::<std::net::SocketAddr>().ok().map(|s| s.ip()))
}

const MAX_ATTEMPTS: u32 = 5;
const DECAY: Duration = Duration::from_secs(60);

async fn login(
    State(state): State<AppState>,
    session: Session,
    CurrentUser(user): CurrentUser,
    connect: Option<axum::Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Response, AppError> {
    if let Some(r) = guest(&state, &session).await? {
        return Ok(r);
    }
    let form: LoginForm = serde_urlencoded::from_bytes(&body).unwrap_or_default();
    let back = view::redirect("/login");
    let password = form.password.unwrap_or_default();
    if password.is_empty() {
        session.flash_errors(vec!["The password field is required.".into()]);
        return Ok(back);
    }
    let ip = connect
        .map(|c| client_ip(c.0.0.ip(), &headers).to_string())
        .unwrap_or_default();
    let key = format!("{}|{ip}", user.username.to_lowercase());
    // Counted before verifying, so parallel guesses cannot all pass the check.
    if !state.limiter.hit(&key, MAX_ATTEMPTS, DECAY) {
        session.flash_errors(vec![format!(
            "Too many login attempts. Please try again in {} seconds.",
            DECAY.as_secs()
        )]);
        return Ok(back);
    }
    // bcrypt (cost 10-12) takes 50-250 ms: keep it off the async workers.
    let found =
        tokio::task::spawn_blocking(move || user.verify_password(&password).then_some(user))
            .await?;
    match found {
        Some(u) => {
            state.limiter.clear(&key);
            session.login(&u, true, state.revoked.issue(u.id));
            session.regenerate_token();
            Ok(view::redirect(&session.take_intended()).into_response())
        }
        None => {
            session.flash_errors(vec!["These credentials do not match our records.".into()]);
            Ok(back)
        }
    }
}

/// Also ends the user's other logins (other browsers, copied cookies).
async fn logout(State(state): State<AppState>, session: Session) -> Result<Response, AppError> {
    // Only a revocation on disk survives a restart: until it is saved, the logout has failed.
    if let Some(user) = session.auth_user_id() {
        state
            .revoked
            .revoke(user)
            .context("saving revoked-sessions.json")?;
    }
    session.invalidate();
    Ok(view::redirect("/"))
}

async fn select_user(
    State(state): State<AppState>,
    session: Session,
) -> Result<Response, AppError> {
    let users = users::all(&state.db).await?;
    Ok(view::render(&view::UserSelectTemplate {
        page: view::UsersPage::load(&state, &session).await?,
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
    session.regenerate_token();
    let _ = session.take_intended();
    Ok(view::redirect("/"))
}

async fn autologin(
    State(state): State<AppState>,
    session: Session,
    Path(uuid): Path<String>,
) -> Result<Response, AppError> {
    // A long-lived URL must not be sufficient for the administrator role. Without a valid token the
    // login stays: any site can link here.
    if let Some(user) = users::find_by_autologin(&state.db, &uuid).await?
        && user.id != 1
    {
        session.login(&user, false, state.revoked.issue(user.id));
        session.set_current_user(Some(user.id));
        session.regenerate_token();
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
    fn revoke_covers_sessions_issued_during_clock_skew() {
        let r = Revoked::default();
        let future = now_ms() + 60_000;
        r.before.lock().unwrap().insert(1, future);
        let issued = r.issue(1);
        assert!(issued > future);
        assert!(r.valid(1, issued));
        r.revoke(1).unwrap();
        assert!(!r.valid(1, issued));
    }

    #[test]
    fn token_shape() {
        let t = random_token();
        assert_eq!(t.len(), 40);
        assert!(t.chars().all(|c| c.is_ascii_alphanumeric()));
        assert!(ct_eq(t.as_bytes(), t.as_bytes()));
        assert!(!ct_eq(b"a", b"b"));
    }

    #[test]
    fn trusted_proxy_client_ip() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let mut h = HeaderMap::new();
        h.insert(
            "x-forwarded-for",
            "6.6.6.6, 1.2.3.4, 10.0.0.2".parse().unwrap(),
        );
        let trusted = vec!["10.0.0.0/8".to_string(), "::1".to_string()];
        // Untrusted peer: the header is ignored.
        assert_eq!(client_ip_with(ip("8.8.8.8"), &h, &trusted), ip("8.8.8.8"));
        // Trusted peer: the right-most untrusted hop, not the spoofable left-most one.
        assert_eq!(client_ip_with(ip("10.1.2.3"), &h, &trusted), ip("1.2.3.4"));
        // Nothing trusted (the default): always the peer.
        assert_eq!(client_ip_with(ip("10.1.2.3"), &h, &[]), ip("10.1.2.3"));
        // `*` (or `/0`) trusts whoever connects, never the entries a client can put in the header.
        for any in ["*", "0.0.0.0/0"] {
            let any = [any.to_string()];
            assert_eq!(client_ip_with(ip("10.1.2.3"), &h, &any), ip("10.0.0.2"));
        }
        assert!(in_net(ip("::ffff:10.9.9.9"), "10.0.0.0/8"));
        assert!(in_net(ip("::1"), "::1"));
        assert!(!in_net(ip("11.0.0.1"), "10.0.0.0/8"));
        assert!(in_net(ip("11.0.0.1"), "*"));
        assert!(in_net(ip("11.0.0.1"), "0.0.0.0/0"));
        // A mapped address matches its own configured mapped entry.
        assert!(in_net(ip("::ffff:10.9.9.9"), "::ffff:10.0.0.0/104"));
        assert!(in_net(ip("10.9.9.9"), "::ffff:10.9.9.9"));
        // Ports are stripped; an unreadable hop stops the walk at the proxy.
        h.insert(
            "x-forwarded-for",
            "6.6.6.6, 1.2.3.4:5555, 10.0.0.2".parse().unwrap(),
        );
        assert_eq!(client_ip_with(ip("10.1.2.3"), &h, &trusted), ip("1.2.3.4"));
        h.insert(
            "x-forwarded-for",
            "6.6.6.6, garbage, 10.0.0.2".parse().unwrap(),
        );
        assert_eq!(client_ip_with(ip("10.1.2.3"), &h, &trusted), ip("10.0.0.2"));
    }
}
