//! End-to-end tests against a temp config dir with synthetic data only.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::SqlitePool;
use tempfile::TempDir;
use tower::ServiceExt;

/// A bcrypt hash of "correct horse" made by PHP's password_hash (Laravel format).
const PHP_HASH: &str = "$2y$12$IrSX/it.8daAe5381cjJg.cztTBs17oTR205fqcAFS7GgyKSRhBHO";

struct App {
    dir: TempDir,
    router: Router,
    cookie: Option<String>,
}

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: String,
}

impl Res {
    fn location(&self) -> &str {
        self.headers
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    }
}

impl App {
    async fn new() -> App {
        let dir = TempDir::new().unwrap();
        let router = rdash::build_app(dir.path()).await.unwrap();
        App {
            dir,
            router,
            cookie: None,
        }
    }

    /// Heimdall's tile layout (`RDASH_LAYOUT=tiles`) instead of the default launcher.
    async fn tiles() -> App {
        let dir = TempDir::new().unwrap();
        let mut config = rdash::config::Config::new(dir.path());
        config.launcher = false;
        let router = rdash::router(rdash::build_state_with(config).await.unwrap());
        App {
            dir,
            router,
            cookie: None,
        }
    }

    async fn db(&self) -> SqlitePool {
        SqlitePool::connect(&format!(
            "sqlite://{}",
            self.dir.path().join("www/app.sqlite").display()
        ))
        .await
        .unwrap()
    }

    async fn send(&mut self, req: Request<Body>) -> Res {
        let mut req = req;
        if let Some(c) = &self.cookie {
            req.headers_mut().insert(header::COOKIE, c.parse().unwrap());
        }
        let res = self.router.clone().oneshot(req).await.unwrap();
        if let Some(sc) = res.headers().get(header::SET_COOKIE) {
            let pair = sc.to_str().unwrap().split(';').next().unwrap().to_string();
            self.cookie = Some(pair);
        }
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        Res {
            status,
            headers,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    async fn get(&mut self, uri: &str) -> Res {
        self.send(Request::get(uri).body(Body::empty()).unwrap())
            .await
    }

    async fn post_form(&mut self, uri: &str, form: &str) -> Res {
        self.send(
            Request::post(uri)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(form.to_string()))
                .unwrap(),
        )
        .await
    }

    /// The CSRF token the login form carries.
    async fn csrf(&mut self) -> String {
        let body = self.get("/login").await.body;
        let start = body.find("name=\"_token\" value=\"").expect("token field") + 21;
        body[start..start + 40].to_string()
    }
}

async fn insert_item(db: &SqlitePool, id: i64, title: &str, colour: &str, extra: &str) {
    sqlx::query(
        "INSERT INTO items (id, title, colour, url, pinned, \"order\", type, user_id, description) \
         VALUES (?, ?, ?, 'https://example.test', 1, ?, 0, 1, ?)",
    )
    .bind(id)
    .bind(title)
    .bind(colour)
    .bind(id)
    .bind(if extra.is_empty() { None } else { Some(extra) })
    .execute(db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO item_tag (item_id, tag_id) VALUES (?, 0)")
        .bind(id)
        .execute(db)
        .await
        .unwrap();
}

#[tokio::test]
async fn fresh_db_is_seeded_like_heimdall() {
    let app = App::new().await;
    let db = app.db().await;
    let n = |sql: &'static str| {
        let db = db.clone();
        async move {
            sqlx::query_scalar::<_, i64>(sql)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    assert_eq!(
        n("SELECT COUNT(*) FROM migrations WHERE batch = 1").await,
        20
    );
    assert_eq!(n("SELECT COUNT(*) FROM setting_groups").await, 4);
    assert_eq!(n("SELECT COUNT(*) FROM settings").await, 15);
    assert_eq!(
        n("SELECT COUNT(*) FROM items WHERE id = 0 AND title = 'app.dashboard' AND type = 1 AND user_id = 0").await,
        1
    );
    assert_eq!(
        n("SELECT COUNT(*) FROM users WHERE id = 1 AND username = 'admin' AND password IS NULL")
            .await,
        1
    );
    let version: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'version'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(version, "2.8.5");
    let tags: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'treat_tags_as'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(tags, "folders");
    assert!(app.dir.path().join("rdash.key").is_file());

    // A second start must not touch the existing database.
    sqlx::query("UPDATE settings SET value = 'tags' WHERE key = 'treat_tags_as'")
        .execute(&db)
        .await
        .unwrap();
    let _ = rdash::build_app(app.dir.path()).await.unwrap();
    let tags: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'treat_tags_as'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(tags, "tags");
}

/// Same shape as `tests/fixtures/heimdall-schema.txt`, dumped from a fresh Heimdall 2.8.5.
async fn normalized_schema(db: &SqlitePool) -> String {
    let mut out = String::new();
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name <> 'sqlite_sequence' ORDER BY name",
    )
    .fetch_all(db)
    .await
    .unwrap();
    for t in tables {
        out += &format!("table {t}\n");
        let cols: Vec<(String, String, i64, Option<String>, i64)> = sqlx::query_as(
            "SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info(?) ORDER BY cid",
        )
        .bind(&t)
        .fetch_all(db)
        .await
        .unwrap();
        for (name, ty, notnull, dflt, pk) in cols {
            let nn = if notnull == 1 { "notnull" } else { "null" };
            let d = dflt.unwrap_or_else(|| "None".into());
            out += &format!("  col {name} {ty} {nn} default {d} pk {pk}\n");
        }
        let fks: Vec<(String, String, String, String)> = sqlx::query_as(
            "SELECT \"from\", \"table\", \"to\", on_delete FROM pragma_foreign_key_list(?) ORDER BY id, seq",
        )
        .bind(&t)
        .fetch_all(db)
        .await
        .unwrap();
        for (from, table, to, on_delete) in fks {
            out += &format!("  fk {from} -> {table} {to} {on_delete}\n");
        }
        let idx: Vec<(String, i64)> =
            sqlx::query_as("SELECT name, \"unique\" FROM pragma_index_list(?) ORDER BY name")
                .bind(&t)
                .fetch_all(db)
                .await
                .unwrap();
        for (name, unique) in idx {
            let cols: Vec<String> =
                sqlx::query_scalar("SELECT name FROM pragma_index_info(?) ORDER BY seqno")
                    .bind(&name)
                    .fetch_all(db)
                    .await
                    .unwrap();
            let u = if unique == 1 { "unique" } else { "" };
            out += &format!("  index {name} {u} {}\n", cols.join(","));
        }
    }
    out
}

#[tokio::test]
async fn schema_equals_heimdall() {
    let app = App::new().await;
    let expected = include_str!("fixtures/heimdall-schema.txt").replace("\r\n", "\n");
    assert_eq!(normalized_schema(&app.db().await).await, expected);
}

#[tokio::test]
async fn dashboard_renders_items_with_heimdall_dom() {
    let mut app = App::tiles().await;
    let db = app.db().await;
    insert_item(&db, 1, "Test App", "#161b1f", "").await;
    insert_item(
        &db,
        2,
        "Live",
        "#ffffff",
        r#"{"enabled":true,"dataonly":"1"}"#,
    )
    .await;
    sqlx::query("UPDATE items SET appdescription = 'hover text' WHERE id = 1")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE settings SET value = 'body{color:red}' WHERE key = 'custom_css'")
        .execute(&db)
        .await
        .unwrap();

    let res = app.get("/").await;
    assert_eq!(res.status, StatusCode::OK);
    let b = &res.body;
    for needle in [
        r#"<div id="sortable" class="folders">"#,
        r#"<section class="item-container tag-0-dash" data-name="Test App" data-id="1">"#,
        r#"<div class="item" style="background-color: #161b1f">"#,
        r#"<img class="app-icon" src="/img/heimdall-icon-small.png" />"#,
        r#"<div class="title white">Test App</div>"#,
        r#"class="link white" target="heimdall" href="https://example.test"><i class="fas fa-arrow-alt-to-right"></i></a>"#,
        r#"<a class="item-edit" href="/items/1/edit">"#,
        r#"<div class="tooltip">hover text</div>"#,
        r#"<div data-id="2" data-dataonly="1" class="livestats-container black"></div>"#,
        r#"<header class="appheader">"#,
        r#"<div class="details">"#,
        r#"<section class="add-item">"#,
        r#"<ul id="pinlist">"#,
        r#"<div id="config-buttons">"#,
        r#"<style id="custom_css">"#,
        "body{color:red}",
        r#"<script id="custom_js">"#,
        r#"<div id="quicklauncher" class="quicklauncher""#,
        "/build/assets/app-",
    ] {
        assert!(b.contains(needle), "missing {needle}");
    }
    assert!(b.find("data-id=\"1\"").unwrap() < b.find("data-id=\"2\"").unwrap());
}

#[tokio::test]
async fn empty_dashboard_offers_to_add_items() {
    let mut app = App::new().await;
    let res = app.get("/").await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.body.contains(r#"<div class="message-container2">"#));
    assert!(
        res.body
            .contains(r#"<a href="/items/create">Add an application here</a>"#)
    );
}

#[tokio::test]
async fn login_with_laravel_bcrypt_hash() {
    let mut app = App::new().await;
    let db = app.db().await;
    sqlx::query("UPDATE users SET password = ? WHERE id = 1")
        .bind(PHP_HASH)
        .execute(&db)
        .await
        .unwrap();

    let res = app.get("/").await;
    assert_eq!(res.status, StatusCode::FOUND);
    assert_eq!(res.location(), "/login");

    let token = app.csrf().await;
    let res = app
        .post_form("/login", &format!("_token={token}&password=wrong"))
        .await;
    assert_eq!(res.location(), "/login");
    assert!(
        app.get("/login")
            .await
            .body
            .contains("These credentials do not match our records.")
    );

    let res = app
        .post_form("/login", &format!("_token={token}&password=correct+horse"))
        .await;
    assert_eq!(res.location(), "/");
    assert_eq!(app.get("/").await.status, StatusCode::OK);
    // Logged in, the login page sends the visitor on.
    assert_eq!(app.get("/login").await.status, StatusCode::FOUND);

    // The login rotated the CSRF token: the pre-login one is dead.
    let res = app.post_form("/logout", &format!("_token={token}")).await;
    assert_eq!(res.status.as_u16(), 419);
    let body = app.get("/items/create").await.body;
    let start = body.find("name=\"_token\" value=\"").expect("token field") + 21;
    let fresh = body[start..start + 40].to_string();
    assert_ne!(fresh, token);

    // A password change ends the login; /login shows the form instead of looping.
    sqlx::query("UPDATE users SET password = '$2y$10$abcdefghijklmnopqrstuuchangedhashchangedhashchangedha' WHERE id = 1")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(app.get("/").await.location(), "/login");
    assert_eq!(app.get("/login").await.status, StatusCode::OK);
    sqlx::query("UPDATE users SET password = ? WHERE id = 1")
        .bind(PHP_HASH)
        .execute(&db)
        .await
        .unwrap();
    let res = app
        .post_form("/login", &format!("_token={fresh}&password=correct+horse"))
        .await;
    assert_eq!(res.location(), "/");
    let body = app.get("/items/create").await.body;
    let start = body.find("name=\"_token\" value=\"").expect("token field") + 21;
    let fresh = body[start..start + 40].to_string();

    // A copy of the logged-in cookie (another browser, a stolen cookie) dies with the logout.
    let copied = app.cookie.clone();
    let res = app.post_form("/logout", &format!("_token={fresh}")).await;
    assert_eq!(res.location(), "/");
    assert_eq!(app.get("/").await.location(), "/login");
    app.cookie = copied;
    assert_eq!(app.get("/").await.location(), "/login");
}

#[tokio::test]
async fn cross_site_get_mutations_are_refused() {
    let mut app = App::new().await;
    insert_item(&app.db().await, 1, "One", "#000", "").await;
    let get = |site: &str| {
        Request::get("/items/unpin/1")
            .header("sec-fetch-site", site)
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(
        app.send(get("cross-site")).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.send(get("same-site")).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(app.send(get("same-origin")).await.status, StatusCode::FOUND);
    // Pages that change nothing still open from links on other sites.
    let page = Request::get("/")
        .header("sec-fetch-site", "cross-site")
        .body(Body::empty())
        .unwrap();
    assert_eq!(app.send(page).await.status, StatusCode::OK);
}

#[tokio::test]
async fn untouched_admin_gets_a_password_in_a_private_file() {
    use rdash::AdminSetup;
    let dir = TempDir::new().unwrap();
    let state = rdash::build_state(dir.path()).await.unwrap();
    let AdminSetup::File(file) = rdash::secure_fresh_admin(&state, None).await.unwrap() else {
        panic!("expected a password file");
    };
    let pw = std::fs::read_to_string(&file).unwrap();
    let user = rdash::db::users::find(&state.db, 1).await.unwrap().unwrap();
    assert!(user.verify_password(pw.trim()));
    assert!(pw.trim().len() >= 20);
    // Once it has a password, later starts leave it alone.
    let again = rdash::secure_fresh_admin(&state, None).await.unwrap();
    assert_eq!(again, AdminSetup::InUse);

    // An explicit password (here: whatever the temp dir is called) is used as given, without a file.
    let dir = TempDir::new().unwrap();
    let chosen = dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let state = rdash::build_state(dir.path()).await.unwrap();
    let setup = rdash::secure_fresh_admin(&state, Some(chosen.clone()));
    assert_eq!(setup.await.unwrap(), AdminSetup::FromEnv);
    let user = rdash::db::users::find(&state.db, 1).await.unwrap().unwrap();
    assert!(user.verify_password(&chosen));

    // A database in use (a passwordless Heimdall with apps) is never changed.
    let dir = TempDir::new().unwrap();
    let state = rdash::build_state(dir.path()).await.unwrap();
    insert_item(&state.db, 1, "One", "#000", "").await;
    assert_eq!(
        rdash::secure_fresh_admin(&state, None).await.unwrap(),
        AdminSetup::InUse
    );
    let user = rdash::db::users::find(&state.db, 1).await.unwrap().unwrap();
    assert!(!user.has_password());
    sqlx::query("UPDATE users SET autologin = 'old-link' WHERE id = 1")
        .execute(&state.db)
        .await
        .unwrap();
    let recovery = format!("recovery-{:x}", rand::random::<u64>());
    assert_eq!(
        rdash::secure_fresh_admin(&state, Some(recovery.clone()))
            .await
            .unwrap(),
        AdminSetup::FromEnv
    );
    let user = rdash::db::users::find(&state.db, 1).await.unwrap().unwrap();
    assert!(user.verify_password(&recovery));
    assert!(user.autologin.is_none());
    assert_eq!(
        rdash::secure_fresh_admin(&state, Some("not-a-reset".into()))
            .await
            .unwrap(),
        AdminSetup::InUse
    );

    // When the file cannot be published (a directory in its place), the password is undone, so a
    // later start publishes one instead of leaving nobody able to log in.
    let dir = TempDir::new().unwrap();
    let state = rdash::build_state(dir.path()).await.unwrap();
    std::fs::create_dir(dir.path().join("initial-admin-password")).unwrap();
    assert!(rdash::secure_fresh_admin(&state, None).await.is_err());
    let user = rdash::db::users::find(&state.db, 1).await.unwrap().unwrap();
    assert!(!user.has_password());
    std::fs::remove_dir(dir.path().join("initial-admin-password")).unwrap();
    assert!(matches!(
        rdash::secure_fresh_admin(&state, None).await.unwrap(),
        AdminSetup::File(_)
    ));
    assert_eq!(
        std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|e| e
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("initial-admin-password."))
            .count(),
        0,
        "no temp file left"
    );

    // An empty database file (an interrupted restore) counts as new.
    let dir = TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join("www")).unwrap();
    std::fs::write(dir.path().join("www/app.sqlite"), b"").unwrap();
    let state = rdash::build_state(dir.path()).await.unwrap();
    assert!(matches!(
        rdash::secure_fresh_admin(&state, None).await.unwrap(),
        AdminSetup::File(_)
    ));
}

#[tokio::test]
async fn responses_carry_security_headers() {
    let mut app = App::new().await;
    let res = app.get("/").await;
    let h = |k: &str| {
        res.headers
            .get(k)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    };
    assert_eq!(h("x-frame-options"), "SAMEORIGIN");
    assert_eq!(h("content-security-policy"), "frame-ancestors 'self'");
    assert_eq!(h("x-content-type-options"), "nosniff");
}

#[tokio::test]
async fn login_attempts_are_limited_even_with_the_right_password() {
    let mut app = App::new().await;
    sqlx::query("UPDATE users SET password = ? WHERE id = 1")
        .bind(PHP_HASH)
        .execute(&app.db().await)
        .await
        .unwrap();
    let token = app.csrf().await;
    for _ in 0..5 {
        app.post_form("/login", &format!("_token={token}&password=wrong"))
            .await;
    }
    // The 6th attempt is refused before the password is checked.
    let res = app
        .post_form("/login", &format!("_token={token}&password=correct+horse"))
        .await;
    assert_eq!(res.location(), "/login");
    assert!(
        app.get("/login")
            .await
            .body
            .contains("Too many login attempts")
    );
    assert_eq!(app.get("/").await.location(), "/login");
}

#[tokio::test]
async fn session_cookie_is_secure_behind_https() {
    let mut app = App::new().await;
    let res = app.get("/").await;
    let plain = res.headers[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .to_string();
    assert!(!plain.contains("Secure"), "{plain}");
    let mut app = App::new().await;
    let res = app
        .send(
            Request::get("/")
                .header("x-forwarded-proto", "https")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    let secure = res.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(secure.contains("Secure"), "{secure}");
}

#[tokio::test]
async fn dynamic_responses_are_not_cached_and_redirects_have_laravels_body() {
    let mut app = App::new().await;
    let res = app.get("/").await;
    assert_eq!(res.headers[header::CACHE_CONTROL], "no-cache, private");
    let res = app.get("/search?provider=ddg").await;
    assert_eq!(res.location(), "https://duckduckgo.com/");
    assert_eq!(
        res.headers[header::CONTENT_TYPE],
        "text/html; charset=utf-8"
    );
    assert!(res.body.contains(
        "Redirecting to <a href=\"https://duckduckgo.com/\">https://duckduckgo.com/</a>."
    ));
}

#[tokio::test]
async fn rdash_hashes_verify_as_laravel_ones() {
    let h = rdash::db::users::hash_password("pw").unwrap();
    assert!(h.starts_with("$2y$10$"));
    assert!(bcrypt::verify("pw", &h).unwrap());
}

#[tokio::test]
async fn public_front_shows_dashboard_without_login() {
    let mut app = App::new().await;
    sqlx::query("UPDATE users SET password = ?, public_front = 1 WHERE id = 1")
        .bind(PHP_HASH)
        .execute(&app.db().await)
        .await
        .unwrap();
    assert_eq!(app.get("/").await.status, StatusCode::OK);
}

#[tokio::test]
async fn csrf_rejects_post_without_token() {
    let mut app = App::new().await;
    let token = app.csrf().await;
    assert_eq!(app.post_form("/logout", "").await.status.as_u16(), 419);
    assert_eq!(
        app.post_form("/logout", "_token=nope")
            .await
            .status
            .as_u16(),
        419
    );
    let res = app
        .send(
            Request::post("/logout")
                .header("x-csrf-token", &token)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(res.status, StatusCode::FOUND);
}

#[tokio::test]
async fn method_spoofing_changes_the_routed_method() {
    let mut app = App::new().await;
    let token = app.csrf().await;
    // POST /logout exists; spoofed as DELETE it no longer matches.
    let res = app
        .post_form("/logout", &format!("_token={token}&_method=DELETE"))
        .await;
    assert_eq!(res.status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn userselect_and_autologin() {
    let mut app = App::new().await;
    let db = app.db().await;
    sqlx::query(
        "INSERT INTO users (id, username, email, password, autologin) VALUES (2, 'bob', 'b@x.test', ?, 'uuid-1')",
    )
    .bind(PHP_HASH)
    .execute(&db)
    .await
    .unwrap();

    let res = app.get("/userselect").await;
    assert!(
        res.body
            .contains(r#"<form method="POST" action="/userselect/2""#)
    );
    // A plain link (GET) changes nothing; the switch is a POST with the CSRF token.
    assert_eq!(app.get("/userselect/2").await.location(), "/userselect");
    assert_eq!(
        app.post_form("/userselect/2", "").await.status.as_u16(),
        419
    );
    let token = app.csrf().await;
    let switch = |id: i64| format!("/userselect/{id}");
    assert_eq!(
        app.post_form(&switch(2), &format!("_token={token}"))
            .await
            .location(),
        "/"
    );
    assert_eq!(app.get("/").await.location(), "/login");
    // Switching users rotates the CSRF token; the previous token is dead.
    assert_eq!(
        app.post_form(&switch(9), &format!("_token={token}"))
            .await
            .status
            .as_u16(),
        419
    );
    let token = app.csrf().await;
    assert_eq!(
        app.post_form(&switch(9), &format!("_token={token}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    assert_eq!(app.get("/autologin/uuid-1").await.location(), "/");
    let res = app.get("/").await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.body.contains(r#"<div id="switchuser">"#));
}

#[tokio::test]
async fn storage_serves_uploads_sandboxed_and_blocks_traversal() {
    let mut app = App::new().await;
    let icons = app.dir.path().join("www/icons");
    std::fs::create_dir_all(&icons).unwrap();
    std::fs::write(icons.join("a.svg"), "<svg/>").unwrap();

    let res = app.get("/storage/icons/a.svg").await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.headers["content-security-policy"], "sandbox");
    assert_eq!(res.headers["x-content-type-options"], "nosniff");
    assert_eq!(res.headers["content-type"], "image/svg+xml");

    for bad in [
        "/storage/app.sqlite",
        "/storage/icons",
        "/storage/icons/",
        "/storage/icons/../app.sqlite",
        "/storage/icons/%2e%2e/app.sqlite",
        "/storage/icons/..%2fapp.sqlite",
        "/storage/icons/..%5capp.sqlite",
        "/storage/%2e%2e/rdash.key",
        "/storage/icons/missing.png",
    ] {
        let res = app.get(bad).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{bad}");
        assert!(!res.body.contains("SQLite"), "{bad}");
    }
}

#[tokio::test]
async fn embedded_assets_have_types_and_cache_headers() {
    let mut app = App::new().await;
    let page = app.get("/").await.body;
    let start = page.find("/build/assets/app-").unwrap();
    let css = &page[start..start + page[start..].find('"').unwrap()];
    let res = app.get(css).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.headers["content-type"], "text/css");
    assert!(
        res.headers["cache-control"]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    assert!(res.headers.get(header::SET_COOKIE).is_none());

    let res = app.get("/favicon.ico").await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(app.get("/js/jquery.min.js").await.status, StatusCode::OK);
    assert_eq!(app.get("/js/nope.js").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn health_matches_heimdall_and_is_rate_limited() {
    let mut app = App::new().await;
    insert_item(&app.db().await, 1, "One", "#000", "").await;
    let res = app.get("/health").await;
    assert_eq!(res.status, StatusCode::OK);
    // Outside the container (no loopback peer): no counts.
    assert_eq!(res.body, r#"{"status":"ok"}"#);
    for _ in 0..29 {
        assert_eq!(app.get("/health").await.status, StatusCode::OK);
    }
    let res = app.get("/health").await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(res.body, "Too many attempts.");
}

#[tokio::test]
async fn default_dashboard_is_the_launcher() {
    let mut app = App::new().await;
    insert_item(&app.db().await, 1, "Test App", "#161b1f", "").await;
    let b = app.get("/").await.body;
    assert!(b.contains(r#"<div id="rd-launcher" class="rd-launcher""#));
    // A content hash in the URL: a browser never runs a script cached before an upgrade.
    assert!(b.contains("/launcher/launcher.js?v=") && !b.contains("launcher.js?v=\""));
    assert!(b.contains(r#"<script type="application/json" id="rd-launcher-data">"#));
    // Its script changes together with the page: never served from an old cache.
    let res = app.get("/launcher/launcher.js").await;
    assert_eq!(res.headers["cache-control"], "no-cache");

    // The launcher shows every pinned app, so the pin list offers every app, also one without
    // the home tag.
    let db = app.db().await;
    insert_item(&db, 2, "Loose App", "#161b1f", "").await;
    sqlx::query("DELETE FROM item_tag WHERE item_id = 2")
        .execute(&db)
        .await
        .unwrap();
    let b = app.get("/").await.body;
    let list = &b[b.find(r#"<ul id="pinlist">"#).unwrap()..];
    assert!(list[..list.find("</ul>").unwrap()].contains("Loose App"));
}

/// `/uptime.json` for an anonymous visitor of a public dashboard: pinned apps only, and an app
/// that shares its host with another app never takes that app's monitor.
#[tokio::test]
async fn uptime_json_shows_pinned_apps_and_never_a_neighbours_monitor() {
    let ruptime = Router::new().route(
        "/api/uptime",
        axum::routing::get(|| async {
            axum::Json(serde_json::json!({"uptime": [
                {"name": "Alpha", "active": true, "host": "10.9.9.9", "status": 1, "uptime24h": 1.0, "ping": 5.0},
                {"name": "Beta", "active": true, "host": "10.9.9.9", "status": 0, "uptime24h": 0.5, "ping": null},
            ]}))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, ruptime).await.unwrap() });

    let dir = TempDir::new().unwrap();
    let mut config = rdash::config::Config::new(dir.path());
    config.ruptime = Some((format!("http://{addr}"), "synthetic-key".into()));
    let router = rdash::router(rdash::build_state_with(config).await.unwrap());
    let mut app = App {
        dir,
        router,
        cookie: None,
    };
    let db = app.db().await;
    for (id, title, port, pinned) in [
        (1, "Alpha", 1000, 1),
        (2, "Beta", 2000, 0),
        (3, "Gamma", 3000, 1),
    ] {
        insert_item(&db, id, title, "#000", "").await;
        sqlx::query("UPDATE items SET url = ?, pinned = ? WHERE id = ?")
            .bind(format!("http://10.9.9.9:{port}/"))
            .bind(pinned)
            .bind(id)
            .execute(&db)
            .await
            .unwrap();
    }
    sqlx::query("UPDATE users SET password = ?, public_front = 1 WHERE id = 1")
        .bind(PHP_HASH)
        .execute(&db)
        .await
        .unwrap();
    let res = app.get("/uptime.json").await;
    assert_eq!(res.status, StatusCode::OK);
    let map: serde_json::Value = serde_json::from_str(&res.body).unwrap();
    let ids: Vec<&String> = map.as_object().unwrap().keys().collect();
    // Beta is not pinned; Gamma shares the host and has no monitor of its own name.
    assert_eq!(ids, ["1"], "{}", res.body);
    assert_eq!(map["1"]["status"], "up");
}

#[tokio::test]
async fn fresh_visitor_can_switch_user_and_check_app_list_is_guarded() {
    let mut app = App::new().await;
    sqlx::query("INSERT INTO users (id, username, email) VALUES (2, 'bob', 'b@x.test')")
        .execute(&app.db().await)
        .await
        .unwrap();
    // First visit is /userselect (no prior cookie): cookie must be issued with the CSRF token.
    let res = app.get("/userselect").await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(app.cookie.is_some());
    let start = res.body.find("name=\"_token\" value=\"").expect("token") + 21;
    let token = res.body[start..start + 40].to_string();
    let res = app
        .post_form("/userselect/2", &format!("_token={token}"))
        .await;
    assert_eq!(res.status, StatusCode::FOUND);
    assert_eq!(res.location(), "/");

    // Cross-site GET to /check_app_list is refused.
    let req = Request::get("/check_app_list")
        .header("sec-fetch-site", "cross-site")
        .body(Body::empty())
        .unwrap();
    assert_eq!(app.send(req).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn same_ms_logout_and_relogin_keeps_new_session() {
    let mut app = App::new().await;
    sqlx::query("UPDATE users SET password = ? WHERE id = 1")
        .bind(PHP_HASH)
        .execute(&app.db().await)
        .await
        .unwrap();
    let token = app.csrf().await;
    let res = app
        .send(
            Request::post("/login")
                .header(
                    header::CONTENT_TYPE,
                    "APPLICATION/X-WWW-FORM-URLENCODED; charset=UTF-8",
                )
                .body(Body::from(format!("_token={token}&password=correct+horse")))
                .unwrap(),
        )
        .await;
    assert_eq!(res.location(), "/");
    let old_cookie = app.cookie.clone();
    let body = app.get("/items/create").await.body;
    let start = body.find("name=\"_token\" value=\"").expect("token field") + 21;
    let fresh = body[start..start + 40].to_string();
    // Logout and immediately log back in within the same turn.
    assert_eq!(
        app.post_form("/logout", &format!("_token={fresh}"))
            .await
            .location(),
        "/"
    );
    let post_logout = app.csrf().await;
    assert_eq!(
        app.post_form(
            "/login",
            &format!("_token={post_logout}&password=correct+horse")
        )
        .await
        .location(),
        "/"
    );
    assert_eq!(app.get("/").await.status, StatusCode::OK);
    let new_cookie = app.cookie.clone();
    // Old cookie remains revoked.
    app.cookie = old_cookie;
    assert_eq!(app.get("/").await.location(), "/login");
    app.cookie = new_cookie;
    assert_eq!(app.get("/").await.status, StatusCode::OK);
}

#[tokio::test]
async fn health_ipv4_mapped_loopback_and_no_cookie_on_limit() {
    use axum::extract::ConnectInfo;
    use std::net::SocketAddr;
    let mut app = App::new().await;
    let mut req = Request::get("/health").body(Body::empty()).unwrap();
    req.extensions_mut().insert(ConnectInfo(
        "[::ffff:127.0.0.1]:12345".parse::<SocketAddr>().unwrap(),
    ));
    let res = app.send(req).await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.body.contains("\"items\""), "{}", res.body);

    let mut ext = App::new().await;
    for _ in 0..30 {
        let res = ext.get("/health").await;
        assert_eq!(res.status, StatusCode::OK);
        assert!(res.headers.get(header::SET_COOKIE).is_none());
    }
    ext.cookie = None;
    let res = ext.get("/health").await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(res.headers.get(header::SET_COOKIE).is_none());
}

/// Signs in as the admin with [`PHP_HASH`]'s password and returns a fresh CSRF token.
async fn sign_in(app: &mut App) -> String {
    sqlx::query("UPDATE users SET password = ? WHERE id = 1")
        .bind(PHP_HASH)
        .execute(&app.db().await)
        .await
        .unwrap();
    let token = app.csrf().await;
    let res = app
        .post_form("/login", &format!("_token={token}&password=correct+horse"))
        .await;
    assert_eq!(res.location(), "/");
    let body = app.get("/items/create").await.body;
    let start = body.find("name=\"_token\" value=\"").expect("token field") + 21;
    body[start..start + 40].to_string()
}

#[tokio::test]
async fn autologin_link_logs_out_only_for_a_valid_token() {
    let mut app = App::new().await;
    sign_in(&mut app).await;
    sqlx::query(
        "INSERT INTO users (id, username, email, password, autologin) VALUES (2, 'bob', 'b@x.test', ?, 'uuid-1')",
    )
    .bind(PHP_HASH)
    .execute(&app.db().await)
    .await
    .unwrap();
    let link = |uuid: &str| {
        Request::get(format!("/autologin/{uuid}"))
            .header("sec-fetch-site", "cross-site")
            .body(Body::empty())
            .unwrap()
    };
    // Any site can open a made-up link: the admin stays signed in.
    assert_eq!(app.send(link("nope")).await.location(), "/");
    assert_eq!(app.get("/users").await.status, StatusCode::OK);
    // A real link opened from another site (a bookmark page, a chat) still switches the login.
    assert_eq!(app.send(link("uuid-1")).await.location(), "/");
    assert_eq!(app.get("/items").await.status, StatusCode::OK);
    assert_eq!(app.get("/users").await.location(), "/");
}

#[cfg(unix)]
#[tokio::test]
async fn new_database_is_private_and_an_existing_one_keeps_its_mode() {
    use std::os::unix::fs::PermissionsExt;
    let app = App::new().await;
    let db = app.dir.path().join("www/app.sqlite");
    let mode = || std::fs::metadata(&db).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(), 0o600);
    // Another tool may read a database that is already there: its owner chose the mode.
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o640)).unwrap();
    let _ = rdash::build_app(app.dir.path()).await.unwrap();
    assert_eq!(mode(), 0o640);
}

#[tokio::test]
async fn strangers_cannot_hold_the_upload_slots() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut app = App::new().await;
    let token = sign_in(&mut app).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let mut stalled = Vec::new();
    for _ in 0..4 {
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(
            b"POST /items HTTP/1.1\r\nHost: dash.test\r\nContent-Type: application/x-www-form-urlencoded\r\n\
              Content-Length: 5000000\r\n\r\na=",
        )
        .await
        .unwrap();
        stalled.push(s);
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let pad = "x".repeat(100_000);
    let form = format!("_token={token}&title=Up&url=https%3A%2F%2Fup.test&appdescription={pad}");
    let res = app.post_form("/items", &form).await;
    assert_eq!((res.status, res.location()), (StatusCode::FOUND, "/"));
    // Someone whose login ended while the form was open gets the login page, also when the browser
    // is still sending the upload.
    app.cookie = None;
    let res = app.post_form("/items", &form).await;
    assert_eq!((res.status, res.location()), (StatusCode::FOUND, "/login"));
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let head = "POST /items HTTP/1.1\r\nHost: dash.test\r\nConnection: close\r\n\
                Content-Type: multipart/form-data; boundary=b\r\nContent-Length: 8000000\r\n\r\n";
    s.write_all(head.as_bytes()).await.unwrap();
    s.write_all(&vec![b'x'; 8_000_000]).await.unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 302"));
    assert!(answer.contains("location: /login"));
    // Without a Content-Length only the first 64 KB are read.
    let chunked = Request::post("/items")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(form))
        .unwrap();
    let res = app.send(chunked).await;
    assert_eq!((res.status, res.location()), (StatusCode::FOUND, "/login"));
}

/// Browsers send no `Sec-Fetch-Site` to a plain-HTTP address (`http://nas.lan:8080`), and a link
/// with `rel=noreferrer` has no Referer either: only the SameSite=Strict cookie tells them apart.
#[tokio::test]
async fn cross_site_requests_are_refused_over_plain_http() {
    let mut app = App::new().await;
    insert_item(&app.db().await, 1, "One", "#000", "").await;
    let browser = |req: axum::http::request::Builder, cookie: &str| {
        let req = req.header(header::USER_AGENT, "Mozilla/5.0 (X11; Linux x86_64)");
        let req = match cookie {
            "" => req,
            c => req.header(header::COOKIE, c),
        };
        req.body(Body::from("order%5B%5D=1")).unwrap()
    };
    let page = app.send(browser(Request::get("/"), "")).await;
    assert_eq!(page.status, StatusCode::OK);
    let cookies: Vec<&str> = page
        .headers
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|c| c.to_str().unwrap())
        .collect();
    let strict = cookies.iter().find(|c| c.contains("SameSite=Strict"));
    let strict = strict.expect("a strict cookie").split(';').next().unwrap();
    let session = cookies.iter().find(|c| c.starts_with("rdash_session="));
    let session = session.unwrap().split(';').next().unwrap();
    app.cookie = None;
    for cookie in ["", session] {
        for req in [Request::get("/items/unpin/1"), Request::post("/order")] {
            let res = app.send(browser(req, cookie)).await;
            assert_eq!(res.status, StatusCode::FORBIDDEN, "{cookie}");
            // The refusal sets the cookie: a page open since before the update works on the next try.
            assert_eq!(app.cookie.take().as_deref(), Some(strict));
        }
    }
    let both = format!("{session}; {strict}");
    let res = app
        .send(browser(Request::get("/items/unpin/1"), &both))
        .await;
    assert_eq!(res.status, StatusCode::FOUND);
    // Set over HTTPS, the cookie still has to work at the same host's plain-HTTP port.
    let https = Request::get("/login").header("x-forwarded-proto", "https");
    let res = app.send(browser(https, session)).await;
    let mark = res.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(
        mark.starts_with(strict) && !mark.contains("Secure"),
        "{mark}"
    );
    // Scripts (curl, PowerShell) are not browsers another site can drive.
    app.cookie = None;
    assert_eq!(app.get("/items/unpin/1").await.status, StatusCode::FOUND);
    app.cookie = None;
    let powershell = Request::get("/items/unpin/1").header(
        header::USER_AGENT,
        "Mozilla/5.0 (Windows NT 10.0; Microsoft Windows 10.0.26200; en-US) PowerShell/7.6.11",
    );
    let res = app.send(powershell.body(Body::empty()).unwrap()).await;
    assert_eq!(res.status, StatusCode::FOUND);
}
