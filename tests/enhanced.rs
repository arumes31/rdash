//! Enhanced apps, app list and helper routes against mocked upstream APIs (synthetic data).

use axum::Router;
use axum::body::Body;
use axum::extract::Query;
use axum::http::{HeaderMap, Request, StatusCode, header};
use axum::routing::{get, post};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use std::collections::HashMap;
use tempfile::TempDir;
use tower::ServiceExt;

const TAUTULLI: &str = "93ce76191583a25ac33c1918c5ad0b8a5f260451";
const SPEEDTEST: &str = "c106a4464d1b08d0e35edb92ddfabae6f9dc765f";
const NPM: &str = "cbfad988a16a9fbcc1812bc206afcc1f73dd36de";
const PORTAINER: &str = "07b796b3a10eaa8b6f485ed2379187a39400b459";
const RDOCKR: &str = "c7dd72a3ec37da753afb67bff74d8f0cb3243f80";

struct App {
    dir: TempDir,
    router: Router,
    db: SqlitePool,
    state: rdash::state::AppState,
    cookie: Option<String>,
}

impl App {
    async fn new() -> App {
        Self::with_origins(&[]).await
    }

    async fn with_origins(origins: &[&str]) -> App {
        let dir = TempDir::new().unwrap();
        let mut config = rdash::config::Config::new(dir.path());
        config.integration_origins = origins.iter().map(|u| u.parse().unwrap()).collect();
        let state = rdash::build_state_with(config).await.unwrap();
        let router = rdash::router(state.clone());
        let db = SqlitePool::connect(&format!(
            "sqlite://{}",
            dir.path().join("www/app.sqlite").display()
        ))
        .await
        .unwrap();
        App {
            dir,
            router,
            db,
            state,
            cookie: None,
        }
    }

    async fn sign_in(&mut self) {
        let password = format!("integration-{:x}", rand::random::<u64>());
        sqlx::query("UPDATE users SET password = ? WHERE id = 1")
            .bind(rdash::db::users::hash_password(&password).unwrap())
            .execute(&self.db)
            .await
            .unwrap();
        let login = self
            .router
            .clone()
            .oneshot(Request::get("/login").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let cookie = login.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        let bytes = login.into_body().collect().await.unwrap().to_bytes();
        let body = std::str::from_utf8(&bytes).unwrap();
        let start = body.find("name=\"_token\" value=\"").unwrap() + 21;
        let csrf = &body[start..start + 40];
        let login = self
            .router
            .clone()
            .oneshot(
                Request::post("/login")
                    .header(header::COOKIE, cookie)
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from(format!("_token={csrf}&password={password}")))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login.headers()[header::LOCATION], "/");
        self.cookie = Some(
            login.headers()[header::SET_COOKIE]
                .to_str()
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .to_string(),
        );
    }

    async fn send(&self, mut req: Request<Body>) -> (StatusCode, String) {
        if let Some(cookie) = &self.cookie {
            req.headers_mut()
                .insert(header::COOKIE, cookie.parse().unwrap());
        }
        let res = self.router.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn get(&self, uri: &str) -> (StatusCode, String) {
        self.send(Request::get(uri).body(Body::empty()).unwrap())
            .await
    }

    async fn post_form(&self, uri: &str, form: &str) -> (StatusCode, String) {
        self.send(
            Request::post(uri)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(form.to_string()))
                .unwrap(),
        )
        .await
    }

    async fn stats(&self, id: i64) -> Value {
        let (status, body) = self.get(&format!("/get_stats/{id}")).await;
        assert_eq!(status, StatusCode::OK);
        serde_json::from_str(&body).unwrap()
    }

    async fn item(&self, id: i64, appid: &str, url: &str, config: Value) {
        sqlx::query(
            "INSERT INTO items (id, title, url, pinned, \"order\", type, user_id, appid, class, description) \
             VALUES (?, 'App', ?, 1, 0, 0, 1, ?, 'App\\SupportedApps\\X\\X', ?)",
        )
        .bind(id)
        .bind(url)
        .bind(appid)
        .bind(config.to_string())
        .execute(&self.db)
        .await
        .unwrap();
    }
}

fn enc(s: &str) -> String {
    serde_urlencoded::to_string([("v", s)]).unwrap()[2..].to_string()
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";

/// A fake Tautulli / NPM / Portainer / Speedtest Tracker / app list on 127.0.0.1.
async fn mock() -> String {
    let bearer = |h: &HeaderMap, want: &str| {
        h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) == Some(want)
    };
    let router = Router::new()
        .route(
            "/api/v2",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                if !matches!(
                    q.get("apikey").map(String::as_str),
                    Some("synthetic-key" | "a&b+c#d")
                ) {
                    return axum::Json(json!({"error": "Invalid apikey"}));
                }
                match q.get("cmd").map(String::as_str) {
                    Some("get_activity") => {
                        axum::Json(json!({"response": {"data": {"stream_count": 3}}}))
                    }
                    _ => axum::Json(json!({"response": {"result": "success"}})),
                }
            }),
        )
        .route(
            "/api/tokens",
            post(|axum::Json(b): axum::Json<Value>| async move {
                if b == json!({"identity": "a@example.test", "secret": "pw"}) {
                    (StatusCode::OK, axum::Json(json!({"token": "npm-token"})))
                } else {
                    (StatusCode::UNAUTHORIZED, axum::Json(json!({"error": "no"})))
                }
            }),
        )
        .route(
            "/api/reports/hosts",
            get(move |h: HeaderMap| async move {
                if bearer(&h, "Bearer npm-token") {
                    (
                        StatusCode::OK,
                        axum::Json(json!({"proxy": 5, "redirection": 2, "stream": 0, "dead": 1})),
                    )
                } else {
                    (StatusCode::UNAUTHORIZED, axum::Json(json!({})))
                }
            }),
        )
        .route(
            "/api/auth",
            post(|axum::Json(b): axum::Json<Value>| async move {
                if b == json!({"username": "admin", "password": "pw"}) {
                    axum::Json(json!({"jwt": "jwt-token"}))
                } else {
                    axum::Json(json!({"message": "Invalid credentials"}))
                }
            }),
        )
        .route(
            "/api/endpoints",
            get(move |h: HeaderMap| async move {
                if !bearer(&h, "Bearer jwt-token") {
                    return axum::Json(json!([]));
                }
                axum::Json(json!([
                    {"Snapshots": [{"RunningContainerCount": 4, "StoppedContainerCount": 1}]},
                    {"Snapshots": [{"RunningContainerCount": 2, "StoppedContainerCount": 0}]}
                ]))
            }),
        )
        .route(
            "/api/speedtest/latest/",
            get(|| async {
                axum::Json(json!({"data": {
                    "ping": 12.4, "download": 1512.66, "upload": 40.5,
                    "created_at": "2024-05-01T08:15:00.000000Z"
                }}))
            }),
        )
        .route(
            "/list/list.json",
            get(|| async { include_str!("fixtures/applist-sample.json") }),
        )
        .route("/list/icons/tautulli.png", get(|| async { PNG }))
        .route(
            "/list/icons/bad.png",
            get(|| async { b"<html>not an image</html>".as_slice() }),
        )
        .route(
            "/big/list.json",
            get(|| async { vec![b' '; 11 * 1024 * 1024] }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{addr}")
}

/// A URL nothing listens on.
async fn dead_url() -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    format!("http://{addr}")
}

#[tokio::test]
async fn server_requests_require_sign_in_and_an_approved_origin() {
    let up = mock().await;
    let form = format!(
        "data[url]={}&data[apikey]=synthetic-key&data[type]={TAUTULLI}",
        enc(&up)
    );
    let mut app = App::with_origins(&[]).await;
    assert_eq!(
        app.post_form("/test_config", &form).await.0,
        StatusCode::FOUND
    );
    app.item(
        1,
        TAUTULLI,
        &up,
        json!({"enabled": "1", "apikey": "synthetic-key"}),
    )
    .await;
    assert_eq!(app.get("/get_stats/1").await.0, StatusCode::FOUND);
    app.sign_in().await;
    assert_eq!(
        app.post_form("/test_config", &form).await.1,
        "General error connecting with API"
    );
    assert_eq!(app.stats(1).await["html"], "");
}

#[tokio::test]
async fn get_stats_renders_each_app() {
    let up = mock().await;
    let mut app = App::with_origins(&[&up]).await;
    app.sign_in().await;
    app.item(
        1,
        TAUTULLI,
        &up,
        json!({"enabled": "1", "apikey": "synthetic-key"}),
    )
    .await;
    // override_url wins over the item URL.
    app.item(
        2,
        NPM,
        "http://wrong.invalid",
        json!({"enabled": "1", "override_url": up, "email": "a@example.test", "password": "pw"}),
    )
    .await;
    app.item(
        3,
        PORTAINER,
        &up,
        json!({"enabled": "1", "dataonly": "1", "username": "admin", "password": "pw", "ignore_tls": "0"}),
    )
    .await;
    app.item(
        4,
        SPEEDTEST,
        &format!("{up}/"),
        json!({"enabled": "1", "availablestats": ["ping", "download", "created_at", "bogus"]}),
    )
    .await;

    let s = app.stats(1).await;
    assert_eq!(s["status"], "inactive");
    let html = s["html"].as_str().unwrap();
    assert!(html.starts_with("<ul class=\"livestats\">"), "{html}");
    assert!(html.contains("<span class=\"title\">Stream Count</span>"));
    assert!(html.contains("<strong>3</strong>"));

    let html = app.stats(2).await["html"].as_str().unwrap().to_string();
    assert!(html.contains("<span class=\"title\">Proxy Hosts</span>"));
    assert!(html.contains("<strong>5</strong>"));
    assert!(html.contains("<span class=\"title\">Redirection Hosts</span>"));
    assert!(html.contains("<strong>2</strong>"));

    let s = app.stats(3).await;
    assert_eq!(s["status"], "active");
    let html = s["html"].as_str().unwrap();
    assert!(html.contains("<span class=\"title\">Running</span>"));
    assert!(html.contains("<strong>6</strong>"));
    assert!(html.contains("<strong>1</strong>"));

    let html = app.stats(4).await["html"].as_str().unwrap().to_string();
    let titles: Vec<&str> = html.matches("<span class=\"title\">").collect();
    assert_eq!(titles.len(), 3, "{html}");
    assert!(html.contains("<strong>12<span>ms</span></strong>"));
    assert!(html.contains("<strong>1,513<span>Mbit/s</span></strong>"));
    assert!(html.contains("<span class=\"title\">Time</span>"));
    assert!(html.contains("<strong>08:15</strong>"));
}

#[tokio::test]
async fn get_stats_is_inactive_for_unknown_disabled_and_failing() {
    let up = mock().await;
    let dead = dead_url().await;
    let mut app = App::with_origins(&[&up, &dead]).await;
    app.sign_in().await;
    app.item(
        1,
        TAUTULLI,
        &up,
        json!({"enabled": "0", "apikey": "synthetic-key"}),
    )
    .await;
    app.item(2, TAUTULLI, &dead, json!({"enabled": "1", "apikey": "k"}))
        .await;
    app.item(3, "not-an-enhanced-app", &up, json!({"enabled": "1"}))
        .await;
    app.item(
        4,
        NPM,
        &up,
        json!({"enabled": "1", "email": "a@example.test", "password": "wrong"}),
    )
    .await;
    app.item(5, PORTAINER, "ftp://example.test", json!({"enabled": "1"}))
        .await;
    // An error reply (bad API key) is not "0 streams".
    app.item(6, TAUTULLI, &up, json!({"enabled": "1", "apikey": "wrong"}))
        .await;
    let graceful = json!({"status": "inactive", "html": ""});
    for id in ["1", "2", "3", "4", "5", "6", "999", "abc"] {
        let (status, body) = app.get(&format!("/get_stats/{id}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, r#"{"status":"inactive","html":""}"#, "id {id}");
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), graceful);
    }
}

#[tokio::test]
async fn test_config_messages() {
    let up = mock().await;
    let dead = dead_url().await;
    let mut app = App::with_origins(&[&up, &dead]).await;
    app.sign_in().await;
    let post = |form: String| {
        let app = &app;
        async move { app.post_form("/test_config", &form).await }
    };

    let ok = format!(
        "data[url]={}&data[apikey]=synthetic-key&data[type]={TAUTULLI}",
        enc(&up)
    );
    assert_eq!(
        post(ok).await,
        (
            StatusCode::OK,
            "Successfully communicated with the API".into()
        )
    );
    let bad = format!(
        "data[url]={}&data[apikey]=nope&data[type]={TAUTULLI}",
        enc(&up)
    );
    assert_eq!(post(bad).await.1, "Failed: Invalid apikey");
    let down = format!(
        "data[url]={}&data[apikey]=k&data[type]={TAUTULLI}",
        enc(&dead)
    );
    assert_eq!(post(down).await.1, "General error connecting with API");
    let none = format!("data[url]=&data[type]={TAUTULLI}");
    assert_eq!(post(none).await.1, "No URL has been specified");

    // NPM's test hits {url}/api, which the mock does not serve.
    let npm = format!("data[url]={}&data[type]={NPM}", enc(&up));
    assert_eq!(
        post(npm).await.1,
        "Failed: Please make sure your URL is correct and that there is a trailing slash"
    );
    let speed = format!("data[url]={}&data[type]={SPEEDTEST}", enc(&up));
    assert_eq!(
        post(speed).await.1,
        "Successfully communicated with the API"
    );

    let wrong = format!(
        "data[url]={}&data[username]=admin&data[password]=x&data[type]={PORTAINER}",
        enc(&up)
    );
    assert_eq!(post(wrong).await.1, "Invalid credentials");
    let down = format!("data[url]={}&data[type]={PORTAINER}", enc(&dead));
    assert_eq!(post(down).await.1, "Could not connect to Portainer");

    // An empty password in edit mode is taken from the stored item.
    app.item(
        7,
        PORTAINER,
        &up,
        json!({"enabled": "1", "username": "admin", "password": "pw"}),
    )
    .await;
    let stored = format!(
        "data[url]={}&data[username]=admin&data[password]=&data[id]=7&data[type]={PORTAINER}",
        enc(&up)
    );
    assert_eq!(
        post(stored).await.1,
        "Successfully communicated with the API"
    );
    // The stored password is only used for the URL it was stored for (the same mock, written differently).
    let moved = format!(
        "data[url]={}&data[username]=admin&data[password]=&data[id]=7&data[type]={PORTAINER}",
        enc(&format!("{up}/"))
    );
    assert_eq!(post(moved).await.1, "Invalid credentials");

    let unknown = post("data[type]=nope".into()).await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn titlecolour_matches_heimdall_helper() {
    let app = App::new().await;
    // Expected values computed with Heimdall's get_brightness()/title_color() in PHP.
    for (color, want) in [
        ("%23ffffff", " black"),
        ("%23161b1f", " white"),
        ("%23fafbfc", " black"),
        ("%23fff", " black"),
        ("%23000", " white"),
        ("%23ff0000", " white"),
        ("%2300ff00", " black"),
        ("%23838383", " black"),
        ("%23828282", " white"),
        ("%23818181", " white"),
        ("red", " white"),
        ("%23ffff", " black"),
        ("", ""),
        ("0", ""),
    ] {
        let (status, body) = app.get(&format!("/titlecolour?color={color}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, want, "color {color}");
    }
    assert_eq!(app.get("/titlecolour").await.1, "");
}

async fn insert_app(db: &SqlitePool, appid: &str, name: &str, sha: Option<&str>, icon: &str) {
    sqlx::query(
        "INSERT INTO applications (appid, name, sha, icon, website, license, description, enhanced, tile_background) \
         VALUES (?, ?, ?, ?, 'https://example.test', 'MIT', 'An app', 0, 'light')",
    )
    .bind(appid)
    .bind(name)
    .bind(sha)
    .bind(icon)
    .execute(db)
    .await
    .unwrap();
}

#[tokio::test]
async fn appload_returns_what_the_item_form_reads() {
    // Tautulli comes from the bundled list (applications stays empty for it), offline.
    let app = App::new().await;
    insert_app(&app.db, "private1", "My App", None, "icons/mine.png").await;
    // Keep the test offline: the icon is already in place.
    std::fs::create_dir_all(app.dir.path().join("www/icons")).unwrap();
    std::fs::write(app.dir.path().join("www/icons/tautulli.png"), "x").unwrap();
    std::fs::write(app.dir.path().join("www/icons/mine.png"), "x").unwrap();
    app.item(
        5,
        TAUTULLI,
        "http://t.test",
        json!({"enabled": "1", "apikey": "k", "password": "secret"}),
    )
    .await;

    let (status, body) = app
        .post_form("/appload", &format!("app={TAUTULLI}&item_id=5"))
        .await;
    assert_eq!(status, StatusCode::OK);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["appid"], TAUTULLI);
    assert_eq!(v["name"], "Tautulli");
    assert!(v["description"].as_str().unwrap().contains("Plex"));
    assert_eq!(v["enhanced"], true);
    assert_eq!(v["class"], "App\\SupportedApps\\Tautulli\\Tautulli");
    assert_eq!(v["custom"], "Tautulli.config");
    assert_eq!(v["colour"], "#fafbfc");
    assert_eq!(v["icon"], "tautulli.png");
    assert_eq!(
        v["iconview"],
        "https://appslist.heimdall.site/icons/tautulli.png"
    );
    let appvalue: Value = serde_json::from_str(v["appvalue"].as_str().unwrap()).unwrap();
    assert!(appvalue.get("apikey").is_none(), "api key leaked");
    assert!(appvalue.get("password").is_none(), "password leaked");
    assert!(!body.contains("secret"));

    // JSON body (itemImport.js), no item: appvalue null.
    let (status, body) = app
        .send(
            Request::post("/appload")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"app": "private1"}).to_string()))
                .unwrap(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["enhanced"], false);
    assert!(v.get("custom").is_none());
    assert_eq!(v["icon"], "mine.png");
    assert_eq!(v["iconview"], "/storage/icons/mine.png");

    assert_eq!(
        app.post_form("/appload", "app=null").await,
        (StatusCode::OK, String::new())
    );
    let (status, body) = app.post_form("/appload", "app=missing").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, r#"{"error":"Application not found."}"#);

    let (status, body) = app.get(&format!("/single/{TAUTULLI}")).await;
    assert_eq!(status, StatusCode::OK);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["icon"], "tautulli.png");
    assert_eq!(v["sha"], "1df5677d3552ef97eaa6e48e77ba039c2bc90434");
    // PHP's json_encode, as Heimdall's route closure prints it.
    assert!(body.contains(r#""website":"https:\/\/tautulli.com""#));
    assert_eq!(app.get("/single/missing").await.1, "null");
    assert_eq!(app.get("/single/private1").await.0, StatusCode::OK);
    assert!(app.get("/single/private1").await.1.contains("My App"));
    // Sent as text/html: a list entry must not be able to carry markup.
    insert_app(
        &app.db,
        "evil",
        "<img src=x onerror=alert(1)>",
        None,
        "icons/mine.png",
    )
    .await;
    let body = app.get("/single/evil").await.1;
    assert!(!body.contains('<'), "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["name"], "<img src=x onerror=alert(1)>");
}

#[tokio::test]
async fn api_item_export_hides_passwords() {
    let app = App::new().await;
    app.item(
        7,
        PORTAINER,
        "http://p.test",
        json!({"enabled": "1", "username": "admin", "password": "hunter2"}),
    )
    .await;
    let (status, body) = app.get("/api/item").await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.contains("hunter2"), "password exported");
    let v: Value = serde_json::from_str(&body).unwrap();
    let desc: Value = serde_json::from_str(v[0]["description"].as_str().unwrap()).unwrap();
    assert_eq!(desc["username"], "admin");
    assert!(desc.get("password").is_none());
}

#[tokio::test]
async fn item_form_lists_bundled_and_private_apps() {
    let app = App::new().await;
    insert_app(&app.db, "private1", "Zz Private", None, "icons/mine.png").await;
    let (status, html) = app.get("/items/create").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains(&format!("<option value=\"{TAUTULLI}\"")));
    assert!(html.contains("<option value=\"private1\""));
    assert!(html.contains("\"label\":\"Tautulli\""));
}

#[tokio::test]
async fn config_forms_keep_heimdall_field_names_and_hide_passwords() {
    let app = App::new().await;
    let (status, html) = app.get("/view/Tautulli.config").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("name=\"config[enabled]\""));
    assert!(html.contains("id=\"override_url\""));
    assert!(html.contains("name=\"config[apikey]\""));
    assert!(html.contains("data-config=\"apikey\""));
    assert!(html.contains("id=\"test_config\""));
    assert_eq!(app.get("/view/Nope.config").await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        app.get("/view/Tautulli.livestats").await.0,
        StatusCode::NOT_FOUND
    );

    app.item(
        1,
        PORTAINER,
        "http://p.test",
        json!({"enabled": "1", "username": "admin", "password": "hunter2", "ignore_tls": "1", "override_url": "https://o.test"}),
    )
    .await;
    app.item(
        2,
        SPEEDTEST,
        "http://s.test",
        json!({"enabled": "0", "availablestats": ["ping", "upload"]}),
    )
    .await;
    let items: Vec<rdash::db::items::Item> =
        sqlx::query_as("SELECT * FROM items WHERE id IN (1, 2) ORDER BY id")
            .fetch_all(&app.db)
            .await
            .unwrap();

    let html = rdash::enhanced::config_form_lang(PORTAINER, Some(&items[0]), "en").unwrap();
    assert!(!html.contains("hunter2"), "password echoed");
    assert!(html.contains("name=\"config[password]\" type=\"password\" value=\"\""));
    assert!(html.contains("value=\"admin\""));
    assert!(html.contains("value=\"https://o.test\""));
    assert!(html.contains("name=\"config[dataonly]\" value=\"1\""));
    assert!(html.contains("name=\"config[ignore_tls]\" value=\"1\" checked=\"checked\""));
    assert!(html.contains("name=\"config[enabled]\" value=\"1\" checked=\"checked\""));

    let html = rdash::enhanced::config_form_lang(SPEEDTEST, Some(&items[1]), "en").unwrap();
    assert!(html.contains("name=\"config[availablestats][]\""));
    assert!(html.contains("<option value=\"ping\" selected=\"selected\">Ping</option>"));
    assert!(html.contains("<option value=\"download\">Down</option>"));
    assert!(html.contains("<option value=\"upload\" selected=\"selected\">Up</option>"));
    assert!(!html.contains("value=\"1\" checked"));

    assert!(rdash::enhanced::config_form_lang(NPM, None, "en").is_some());
    assert!(rdash::enhanced::config_form_lang("nope", None, "en").is_none());
}

#[tokio::test]
async fn app_list_sync_fills_applications_and_icons() {
    let app = App::new().await;
    let up = mock().await;
    app.item(1, TAUTULLI, "http://t.test", json!({})).await;
    let www = app.dir.path().join("www");
    let n = rdash::enhanced::applist::sync(&app.state, &format!("{up}/list/"))
        .await
        .unwrap();
    assert_eq!(n, 5);
    // The fetched list replaces the bundled one in memory.
    assert_eq!(app.state.apps.list().len(), 5);
    let rows: Vec<(String, String, bool, String)> =
        sqlx::query_as("SELECT name, icon, enhanced, class FROM applications ORDER BY name")
            .fetch_all(&app.db)
            .await
            .unwrap();
    assert_eq!(rows.len(), 5);
    assert_eq!(
        rows[2],
        (
            "Portainer".into(),
            "icons/portainer.svg".into(),
            true,
            "App\\SupportedApps\\Portainer\\Portainer".into()
        )
    );
    assert!(!rows[0].2, "Ackee has no native port");
    assert_eq!(std::fs::read(www.join("icons/tautulli.png")).unwrap(), PNG);
    assert!(!www.join("icons/portainer.svg").exists());
    // Non-image bytes from the remote icon endpoint are refused.
    rdash::enhanced::applist::download_icon(
        &app.state.http,
        &www,
        &format!("{up}/list/"),
        "bad.png",
    )
    .await;
    assert!(!www.join("icons/bad.png").exists());

    // Conflicting name/sha in another row is skipped without aborting the sync.
    sqlx::query("DELETE FROM applications WHERE name = 'Ackee'")
        .execute(&app.db)
        .await
        .unwrap();
    insert_app(
        &app.db,
        "other-id",
        "Ackee",
        Some("different-sha"),
        "icons/x.png",
    )
    .await;
    let n = rdash::enhanced::applist::sync(&app.state, &format!("{up}/list/"))
        .await
        .unwrap();
    assert_eq!(n, 4);
    assert_eq!(app.state.apps.list().len(), 4);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM applications")
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(count, 5);

    // Network failure is an error for the caller, not a panic; rows stay.
    let dead = dead_url().await;
    assert!(
        rdash::enhanced::applist::sync(&app.state, &format!("{dead}/"))
            .await
            .is_err()
    );
    // An oversized list is refused, not buffered.
    assert!(
        rdash::enhanced::applist::sync(&app.state, &format!("{up}/big/"))
            .await
            .is_err()
    );
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM applications")
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(count, 5);
}

#[tokio::test]
async fn tautulli_encodes_apikey_and_enhanced_apps_check_status() {
    let up = mock().await;
    let err_router = Router::new()
        .route(
            "/api/tokens",
            post(|| async {
                (
                    StatusCode::UNAUTHORIZED,
                    axum::Json(json!({"token": "bad"})),
                )
            }),
        )
        .route(
            "/api/auth",
            post(|| async { (StatusCode::UNAUTHORIZED, axum::Json(json!({"jwt": "bad"}))) }),
        )
        .route(
            "/api/speedtest/latest/",
            get(|| async {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    axum::Json(json!({"data": {"ping": 1}})),
                )
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let err_up = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, err_router).await.unwrap() });
    let p_router = Router::new()
        .route(
            "/api/auth",
            post(|| async { axum::Json(json!({"jwt": "ok"})) }),
        )
        .route(
            "/api/endpoints",
            get(|| async {
                axum::Json(json!([
                    {"Snapshots": []},
                    {"Snapshots": [{"RunningContainerCount": 2, "StoppedContainerCount": 1}]}
                ]))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p_up = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, p_router).await.unwrap() });
    let mut app = App::with_origins(&[&up, &err_up, &p_up]).await;
    app.sign_in().await;
    app.item(
        1,
        TAUTULLI,
        &up,
        json!({"enabled": "1", "apikey": "a&b+c#d"}),
    )
    .await;
    let s = app.stats(1).await;
    assert!(s["html"].as_str().unwrap().contains("<strong>3</strong>"));

    // A 401/500 JSON reply must never be treated as success.
    app.item(
        2,
        NPM,
        &err_up,
        json!({"enabled": "1", "email": "a@example.test", "password": "pw"}),
    )
    .await;
    app.item(
        3,
        PORTAINER,
        &err_up,
        json!({"enabled": "1", "username": "u", "password": "p"}),
    )
    .await;
    app.item(
        4,
        SPEEDTEST,
        &err_up,
        json!({"enabled": "1", "availablestats": ["ping"]}),
    )
    .await;
    for id in [2, 3, 4] {
        assert_eq!(
            app.stats(id).await,
            json!({"status": "inactive", "html": ""})
        );
    }

    // Portainer rejects mixed endpoints when any endpoint lacks Snapshots rather than showing partial totals.
    app.item(
        5,
        PORTAINER,
        &p_up,
        json!({"enabled": "1", "username": "u", "password": "p"}),
    )
    .await;
    assert_eq!(
        app.stats(5).await,
        json!({"status": "inactive", "html": ""})
    );

    // appload does not copy config from an item with a different appid.
    app.item(
        6,
        NPM,
        &up,
        json!({"enabled": "1", "email": "npm@example.test", "password": "pw"}),
    )
    .await;
    let (status, body) = app
        .post_form("/appload", &format!("app={TAUTULLI}&item_id=6"))
        .await;
    assert_eq!(status, StatusCode::OK);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert!(v["appvalue"].is_null(), "{v}");

    // Items migrated with appid = NULL still match through their class in appload and test_config.
    sqlx::query(
        "INSERT INTO items (id, title, url, pinned, \"order\", type, user_id, appid, class, description) \
         VALUES (7, 'Legacy Tautulli', ?, 1, 0, 0, 1, NULL, 'App\\SupportedApps\\Tautulli\\Tautulli', ?)",
    )
    .bind(&up)
    .bind(json!({"enabled": "1", "apikey": "synthetic-key"}).to_string())
    .execute(&app.db)
    .await
    .unwrap();
    let (status, body) = app
        .post_form("/appload", &format!("app={TAUTULLI}&item_id=7"))
        .await;
    assert_eq!(status, StatusCode::OK);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["appvalue"].as_str(), Some(r#"{"enabled":"1"}"#));
    let (status, msg) = app
        .post_form(
            "/test_config",
            &format!(
                "data[url]={}&data[apikey]=&data[id]=7&data[type]={TAUTULLI}",
                enc(&up)
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(msg, "Successfully communicated with the API");
}

#[tokio::test]
async fn rdockr_livestats_and_jwt_cache() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let logins = Arc::new(AtomicUsize::new(0));
    let mode = Arc::new(AtomicUsize::new(0));
    let reject_first_token = Arc::new(AtomicBool::new(false));
    let logins_auth = logins.clone();
    let mode_ep = mode.clone();
    let reject_ep = reject_first_token.clone();

    let router = Router::new()
        .route(
            "/api/auth",
            post(move |axum::Json(b): axum::Json<Value>| {
                let logins = logins_auth.clone();
                async move {
                    if b == json!({"username": "admin", "password": "pw"}) {
                        let n = logins.fetch_add(1, Ordering::SeqCst) + 1;
                        (
                            StatusCode::OK,
                            axum::Json(json!({"jwt": format!("rdockr-jwt-{n}")})),
                        )
                    } else {
                        (
                            StatusCode::UNPROCESSABLE_ENTITY,
                            axum::Json(json!({"message": "Invalid credentials"})),
                        )
                    }
                }
            }),
        )
        .route(
            "/api/endpoints",
            get(move |h: HeaderMap| {
                let mode = mode_ep.load(Ordering::SeqCst);
                let reject_first = reject_ep.load(Ordering::SeqCst);
                async move {
                    let auth = h
                        .get(header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if reject_first && auth == "Bearer rdockr-jwt-1" {
                        return (StatusCode::UNAUTHORIZED, axum::Json(json!({})));
                    }
                    if !auth.starts_with("Bearer rdockr-jwt-") {
                        return (StatusCode::UNAUTHORIZED, axum::Json(json!({})));
                    }
                    let body = match mode {
                        0 => json!([
                            {"Type": 1, "Snapshots": [{
                                "RunningContainerCount": 5,
                                "StoppedContainerCount": 2,
                                "UnhealthyContainerCount": 0
                            }]},
                            {"Type": 5}
                        ]),
                        1 => json!([
                            {"Type": 1, "Snapshots": [{
                                "RunningContainerCount": 4,
                                "StoppedContainerCount": 1,
                                "UnhealthyContainerCount": 1
                            }]}
                        ]),
                        2 => json!([
                            {"Type": 1, "Snapshots": [{
                                "RunningContainerCount": 0,
                                "StoppedContainerCount": 0,
                                "UnhealthyContainerCount": 0
                            }]}
                        ]),
                        _ => json!([{"Type": 5}, {"Type": 1, "Snapshots": []}]),
                    };
                    (StatusCode::OK, axum::Json(body))
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let mut app = App::with_origins(&[&up]).await;
    app.sign_in().await;

    app.item(
        1,
        RDOCKR,
        &up,
        json!({"enabled": "1", "dataonly": "1", "username": "admin", "password": "pw", "ignore_tls": "0"}),
    )
    .await;

    // Mixed Docker + Kubernetes endpoints: sums snapshotted ones, hides Unhealthy when 0.
    let s = app.stats(1).await;
    assert_eq!(s["status"], "active");
    let html = s["html"].as_str().unwrap();
    assert!(html.contains("<span class=\"title\">Running</span>"));
    assert!(html.contains("<strong>5</strong>"));
    assert!(html.contains("<span class=\"title\">Stopped</span>"));
    assert!(html.contains("<strong>2</strong>"));
    assert!(!html.contains("Unhealthy"), "{html}");
    assert_eq!(logins.load(Ordering::SeqCst), 1);

    // Second poll reuses cached JWT.
    let s = app.stats(1).await;
    assert_eq!(s["status"], "active");
    assert_eq!(logins.load(Ordering::SeqCst), 1);

    // Invalidated first token triggers one re-login and succeeds.
    reject_first_token.store(true, Ordering::SeqCst);
    mode.store(1, Ordering::SeqCst);
    let s = app.stats(1).await;
    assert_eq!(s["status"], "active");
    let html = s["html"].as_str().unwrap();
    assert!(html.contains("<strong>4</strong>"));
    assert!(html.contains("<span class=\"title\">Unhealthy</span>"));
    assert!(html.contains("<strong>1</strong>"));
    assert_eq!(logins.load(Ordering::SeqCst), 2);

    // Valid zero-count Docker snapshot stays active.
    mode.store(2, Ordering::SeqCst);
    let s = app.stats(1).await;
    assert_eq!(s["status"], "active");
    let html = s["html"].as_str().unwrap();
    assert!(html.contains("<span class=\"title\">Running</span>"));
    assert!(html.contains("<strong>0</strong>"));
    assert_eq!(logins.load(Ordering::SeqCst), 2);

    // Changing ignore_tls policy does not reuse a cached JWT from the other policy.
    app.item(
        2,
        RDOCKR,
        &up,
        json!({"enabled": "1", "dataonly": "1", "username": "admin", "password": "pw", "ignore_tls": "1"}),
    )
    .await;
    let s = app.stats(2).await;
    assert_eq!(s["status"], "active");
    assert_eq!(logins.load(Ordering::SeqCst), 3);

    // All endpoints missing Snapshots -> graceful inactive response.
    mode.store(3, Ordering::SeqCst);
    assert_eq!(
        app.stats(1).await,
        json!({"status": "inactive", "html": ""})
    );
}

#[tokio::test]
async fn rdockr_test_config_messages() {
    let dead = dead_url().await;
    let router = Router::new().route(
        "/api/auth",
        post(|axum::Json(b): axum::Json<Value>| async move {
            match (b["username"].as_str(), b["password"].as_str()) {
                (Some("admin"), Some("pw")) => {
                    (StatusCode::OK, axum::Json(json!({"jwt": "test-jwt"})))
                }
                (Some("locked"), _) => (
                    StatusCode::TOO_MANY_REQUESTS,
                    axum::Json(json!({"message": "Too many failed login attempts"})),
                ),
                _ => (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    axum::Json(json!({"message": "Invalid credentials"})),
                ),
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let leaked = Arc::new(AtomicBool::new(false));
    let leaked_trap = leaked.clone();
    let trap_router = Router::new().route(
        "/trap",
        post(move || {
            leaked_trap.store(true, Ordering::SeqCst);
            async { (StatusCode::OK, axum::Json(json!({"jwt": "stolen"}))) }
        }),
    );
    let trap_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let trap_up = format!("http://{}", trap_listener.local_addr().unwrap());
    let trap_url = format!("{trap_up}/trap");
    tokio::spawn(async move { axum::serve(trap_listener, trap_router).await.unwrap() });
    let redir_router = Router::new().route(
        "/api/auth",
        post(move || {
            let loc = trap_url.clone();
            async move { (StatusCode::TEMPORARY_REDIRECT, [(header::LOCATION, loc)]) }
        }),
    );
    let redir_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let redir_up = format!("http://{}", redir_listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(redir_listener, redir_router).await.unwrap() });
    // Approve every fixture origin, so only the redirect policy keeps credentials at home.
    let mut app = App::with_origins(&[&up, &dead, &redir_up, &trap_up]).await;
    app.sign_in().await;

    let ok = format!(
        "data[url]={}&data[username]=admin&data[password]=pw&data[type]={RDOCKR}",
        enc(&up)
    );
    assert_eq!(
        app.post_form("/test_config", &ok).await,
        (
            StatusCode::OK,
            "Successfully communicated with the API".into()
        )
    );

    let wrong = format!(
        "data[url]={}&data[username]=admin&data[password]=wrong&data[type]={RDOCKR}",
        enc(&up)
    );
    assert_eq!(
        app.post_form("/test_config", &wrong).await.1,
        "Invalid credentials"
    );

    let limited = format!(
        "data[url]={}&data[username]=locked&data[password]=pw&data[type]={RDOCKR}",
        enc(&up)
    );
    assert_eq!(
        app.post_form("/test_config", &limited).await.1,
        "Too many failed login attempts"
    );

    let down = format!(
        "data[url]={}&data[username]=admin&data[password]=pw&data[type]={RDOCKR}",
        enc(&dead)
    );
    assert_eq!(
        app.post_form("/test_config", &down).await.1,
        "Could not connect to rdockr"
    );

    // Edit mode reuses stored password only for the exact stored URL.
    app.item(
        10,
        RDOCKR,
        &up,
        json!({"enabled": "1", "username": "admin", "password": "pw"}),
    )
    .await;
    let stored = format!(
        "data[url]={}&data[username]=admin&data[password]=&data[id]=10&data[type]={RDOCKR}",
        enc(&up)
    );
    assert_eq!(
        app.post_form("/test_config", &stored).await.1,
        "Successfully communicated with the API"
    );
    let moved = format!(
        "data[url]={}&data[username]=admin&data[password]=&data[id]=10&data[type]={RDOCKR}",
        enc(&format!("{up}/"))
    );
    assert_eq!(
        app.post_form("/test_config", &moved).await.1,
        "Invalid credentials"
    );

    // 307 redirect on api/auth is never followed, so credentials are not replayed elsewhere.
    let redir = format!(
        "data[url]={}&data[username]=admin&data[password]=pw&data[type]={RDOCKR}",
        enc(&redir_up)
    );
    assert_eq!(
        app.post_form("/test_config", &redir).await.1,
        "Invalid credentials"
    );
    assert!(
        !leaked.load(Ordering::SeqCst),
        "credentials were redirected"
    );
    // The rdockr login is held to the approved origins like every other enhanced request.
    let mut unapproved = App::with_origins(&[&dead]).await;
    unapproved.sign_in().await;
    assert_eq!(
        unapproved.post_form("/test_config", &ok).await.1,
        "Could not connect to rdockr"
    );
}

#[tokio::test]
async fn rdockr_catalog_form_icon_sync_and_save() {
    let app = App::new().await;
    let up = mock().await;

    // Item create form lists rdockr in dropdown and autocomplete; also grab session + CSRF token.
    let res = app
        .router
        .clone()
        .oneshot(Request::get("/items/create").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let html =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(html.contains(&format!("<option value=\"{RDOCKR}\"")));
    assert!(html.contains("\"label\":\"rdockr\""));
    let marker = "name=\"_token\" value=\"";
    let start = html.find(marker).unwrap() + marker.len();
    let end = html[start..].find('"').unwrap() + start;
    let csrf = &html[start..end];

    // /single/{RDOCKR}
    let (status, body) = app.get(&format!("/single/{RDOCKR}")).await;
    assert_eq!(status, StatusCode::OK);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["name"], "rdockr");
    assert_eq!(v["enhanced"], true);
    assert_eq!(v["class"], "App\\SupportedApps\\rdockr\\rdockr");

    // /view/rdockr.config
    let (status, cfg_html) = app.get("/view/rdockr.config").await;
    assert_eq!(status, StatusCode::OK);
    assert!(cfg_html.contains("name=\"config[dataonly]\" value=\"1\""));
    assert!(cfg_html.contains("id=\"override_url\""));
    assert!(cfg_html.contains("name=\"config[username]\""));
    assert!(cfg_html.contains("name=\"config[password]\""));
    assert!(cfg_html.contains("name=\"config[ignore_tls]\""));

    // /appload materializes the local SVG and serves it under /storage/icons/rdockr.svg.
    let (status, body) = app.post_form("/appload", &format!("app={RDOCKR}")).await;
    assert_eq!(status, StatusCode::OK);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["custom"], "rdockr.config");
    assert_eq!(v["icon"], "rdockr.svg");
    assert_eq!(v["iconview"], "/storage/icons/rdockr.svg");
    let icon_path = app.dir.path().join("www/icons/rdockr.svg");
    assert!(icon_path.exists());
    let (status, svg) = app.get("/storage/icons/rdockr.svg").await;
    assert_eq!(status, StatusCode::OK);
    assert!(svg.contains("<svg"), "{svg}");

    // applist::sync preserves rdockr in applist::all and applist::single.
    rdash::enhanced::applist::sync(&app.state, &format!("{up}/list/"))
        .await
        .unwrap();
    assert!(
        rdash::enhanced::applist::single(&app.state, RDOCKR)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        rdash::enhanced::applist::all(&app.state)
            .await
            .unwrap()
            .iter()
            .any(|a| a.appid == RDOCKR)
    );

    // POST /items creates a rdockr item and ensures the built-in icon exists even if removed.
    std::fs::remove_file(&icon_path).unwrap();
    let form = format!(
        "_token={}&title=rdockr&url={}&appid={RDOCKR}&icon=icons%2Frdockr.svg&pinned=1&config[enabled]=1&config[dataonly]=1&config[username]=admin&config[password]=pw",
        enc(csrf),
        enc("https://rdockr.example.test")
    );
    let (status, _) = app
        .send(
            Request::post("/items")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header(header::COOKIE, &cookie)
                .body(Body::from(form))
                .unwrap(),
        )
        .await;
    assert_eq!(status, StatusCode::FOUND);
    assert!(icon_path.exists());
    let row: (String, String, String) =
        sqlx::query_as("SELECT appid, class, icon FROM items WHERE title = 'rdockr'")
            .fetch_one(&app.db)
            .await
            .unwrap();
    assert_eq!(
        row,
        (
            RDOCKR.into(),
            "App\\SupportedApps\\rdockr\\rdockr".into(),
            "icons/rdockr.svg".into()
        )
    );

    // Built-in icon survives remove_replaced even when no item references it anymore.
    sqlx::query("DELETE FROM items WHERE title = 'rdockr'")
        .execute(&app.db)
        .await
        .unwrap();
    rdash::uploads::remove_replaced(&app.state, Some("icons/rdockr.svg"), None).await;
    assert!(icon_path.exists());
}
