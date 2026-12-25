//! Users and settings pages, end to end with synthetic data only.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::SqlitePool;
use tempfile::TempDir;
use tower::ServiceExt;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";

struct App {
    dir: TempDir,
    router: Router,
    cookie: Option<String>,
    token: String,
}

struct Res {
    status: StatusCode,
    location: String,
    body: String,
}

impl App {
    async fn new() -> App {
        Self::with_admin_js(false).await
    }

    async fn with_admin_js(allow_admin_js: bool) -> App {
        let dir = TempDir::new().unwrap();
        let mut config = rdash::config::Config::new(dir.path());
        config.allow_admin_js = allow_admin_js;
        let router = rdash::router(rdash::build_state_with(config).await.unwrap());
        let mut app = App {
            dir,
            router,
            cookie: None,
            token: String::new(),
        };
        let body = app.get("/login").await.body;
        let start = body.find("name=\"_token\" value=\"").unwrap() + 21;
        app.token = body[start..start + 40].to_string();
        app
    }

    async fn login_admin(&mut self) {
        let password = format!("admin-{:x}", rand::random::<u64>());
        sqlx::query("UPDATE users SET password = ? WHERE id = 1")
            .bind(rdash::db::users::hash_password(&password).unwrap())
            .execute(&self.db().await)
            .await
            .unwrap();
        assert_eq!(
            self.post("/login", &format!("password={password}"))
                .await
                .location,
            "/"
        );
        self.refresh_token().await;
    }

    async fn db(&self) -> SqlitePool {
        SqlitePool::connect(&format!(
            "sqlite://{}",
            self.dir.path().join("www/app.sqlite").display()
        ))
        .await
        .unwrap()
    }

    async fn send(&mut self, mut req: Request<Body>) -> Res {
        if let Some(c) = &self.cookie {
            req.headers_mut().insert(header::COOKIE, c.parse().unwrap());
        }
        let res = self.router.clone().oneshot(req).await.unwrap();
        if let Some(sc) = res.headers().get(header::SET_COOKIE) {
            self.cookie = Some(sc.to_str().unwrap().split(';').next().unwrap().into());
        }
        let status = res.status();
        let location = res
            .headers()
            .get(header::LOCATION)
            .map(|v| v.to_str().unwrap().to_string())
            .unwrap_or_default();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        Res {
            status,
            location,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    async fn get(&mut self, uri: &str) -> Res {
        self.send(
            Request::get(uri)
                .header(header::HOST, "dash.test")
                .body(Body::empty())
                .unwrap(),
        )
        .await
    }

    /// Re-reads the session's CSRF token from a form page (a login rotates it).
    async fn refresh_token(&mut self) {
        let body = self.get("/items/create").await.body;
        let start = body.find("name=\"_token\" value=\"").unwrap() + 21;
        self.token = body[start..start + 40].to_string();
    }

    /// POSTs a urlencoded form with the session's CSRF token.
    async fn post(&mut self, uri: &str, form: &str) -> Res {
        let body = format!("_token={}&{form}", self.token);
        self.send(
            Request::post(uri)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
    }

    /// POSTs a multipart form (`fields` plus one file) with the CSRF token.
    async fn post_multipart(
        &mut self,
        uri: &str,
        fields: &[(&str, &str)],
        file: (&str, &[u8]),
    ) -> Res {
        let mut body = Vec::new();
        let token = self.token.clone();
        for (k, v) in [("_token", token.as_str())].iter().chain(fields) {
            body.extend(
                format!("--XB\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                    .as_bytes(),
            );
        }
        body.extend(
            format!(
                "--XB\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"up.png\"\r\nContent-Type: image/png\r\n\r\n",
                file.0
            )
            .as_bytes(),
        );
        body.extend(file.1);
        body.extend(b"\r\n--XB--\r\n");
        self.send(
            Request::post(uri)
                .header(header::CONTENT_TYPE, "multipart/form-data; boundary=XB")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
    }

    async fn uservalue(&self, setting_id: i64) -> Option<String> {
        sqlx::query_scalar(
            "SELECT uservalue FROM setting_user WHERE setting_id = ? AND user_id = 1",
        )
        .bind(setting_id)
        .fetch_one(&self.db().await)
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn admin_creates_edits_and_deletes_a_user() {
    let mut app = App::new().await;
    app.login_admin().await;
    let index = app.get("/users").await;
    assert_eq!(index.status, StatusCode::OK);
    assert!(index.body.contains(r#"<a href="/users/create""#));
    assert!(
        app.get("/users/create")
            .await
            .body
            .contains(r#"id="userform""#)
    );

    // Validation: required fields, bad email, mismatched confirmation, non-image avatar.
    let res = app
        .post_multipart(
            "/users",
            &[
                ("email", "nope"),
                ("password", "a"),
                ("password_confirmation", "b"),
            ],
            ("file", b"not an image"),
        )
        .await;
    assert_eq!(res.location, "/users/create");
    let body = app.get("/users/create").await.body;
    for msg in [
        "The username field is required.",
        "The email field must be a valid email address.",
        "The password field must be at least 8 characters.",
        "The password field confirmation does not match.",
        "The file field must be an image.",
    ] {
        assert!(body.contains(msg), "{msg}");
    }

    let res = app
        .post_multipart(
            "/users",
            &[
                ("username", " bob "),
                ("email", "bob@example.test"),
                ("password", "pw1-long-enough"),
                ("password_confirmation", "pw1-long-enough"),
                ("public_front", "0"),
                ("autologin_allow", "0"),
                ("autologin_allow", "1"),
            ],
            ("file", PNG),
        )
        .await;
    assert_eq!(res.location, "/");
    assert!(
        app.get("/")
            .await
            .body
            .contains("User updated successfully")
    );
    let db = app.db().await;
    let (id, avatar, password, autologin, public_front): (i64, String, String, String, bool) =
        sqlx::query_as(
            "SELECT id, avatar, password, autologin, public_front FROM users WHERE username = 'bob'",
        )
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(avatar.starts_with("avatars/") && avatar.ends_with(".png"));
    assert!(app.dir.path().join("www").join(&avatar).is_file());
    assert!(password.starts_with("$2y$10$"));
    assert_eq!(autologin.len(), 36);
    assert!(!public_front);

    // Duplicate username is refused.
    let res = app.post("/users", "username=bob&email=b%40x.test").await;
    assert_eq!(res.location, "/users/create");
    assert!(
        app.get("/users/create")
            .await
            .body
            .contains("The username has already been taken.")
    );

    let edit = app.get(&format!("/users/{id}/edit")).await.body;
    assert!(
        edit.contains(r#"value="bob""#)
            && edit.contains(r#"name="autologin_allow" value="1" checked="checked""#)
    );
    assert!(
        app.get("/users")
            .await
            .body
            .contains(&format!("http://dash.test/autologin/{autologin}"))
    );

    // Update keeps the uuid while autologin stays on, keeps the password when empty.
    let res = app
        .post(
            &format!("/users/{id}"),
            "_method=PATCH&username=bobby&email=b%40x.test&password=&autologin_allow=0&autologin_allow=1",
        )
        .await;
    assert_eq!(res.location, "/");
    let (name, pw2, auto2): (String, String, Option<String>) =
        sqlx::query_as("SELECT username, password, autologin FROM users WHERE id = ?")
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!((name.as_str(), pw2.as_str()), ("bobby", password.as_str()));
    assert_eq!(auto2.as_deref(), Some(autologin.as_str()));
    // Turning it off clears the uuid.
    app.post(
        &format!("/users/{id}"),
        "_method=PATCH&username=bobby&email=b%40x.test&autologin_allow=0",
    )
    .await;
    let auto3: Option<String> = sqlx::query_scalar("SELECT autologin FROM users WHERE id = ?")
        .bind(id)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(auto3, None);

    // User 1 cannot be deleted; others are, with their items.
    let res = app.post("/users/1", "_method=DELETE").await;
    assert_eq!((res.status, res.location.as_str()), (StatusCode::OK, ""));
    sqlx::query("INSERT INTO items (title, url, user_id) VALUES ('t', 'u', ?)")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    let res = app.post(&format!("/users/{id}"), "_method=DELETE").await;
    assert_eq!(res.location, "/");
    let left: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM users), (SELECT COUNT(*) FROM items WHERE user_id = ?)",
    )
    .bind(id)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(left, (1, 0));
}

#[tokio::test]
async fn passwordless_admin_cannot_manage_accounts() {
    let mut app = App::new().await;
    assert_eq!(app.get("/users").await.location, "/login");
    let res = app
        .post("/users/1", "_method=PATCH&password=synthetic")
        .await;
    assert_ne!(res.status, StatusCode::OK);
    let unchanged: Option<String> = sqlx::query_scalar("SELECT password FROM users WHERE id = 1")
        .fetch_one(&app.db().await)
        .await
        .unwrap();
    assert!(unchanged.is_none());
}

#[tokio::test]
async fn non_admin_is_sent_to_the_dashboard() {
    let mut app = App::new().await;
    sqlx::query("INSERT INTO users (id, username, email) VALUES (2, 'kid', 'k@x.test')")
        .execute(&app.db().await)
        .await
        .unwrap();
    app.post("/userselect/2", "").await;
    app.refresh_token().await;
    for uri in ["/users", "/users/create", "/users/1/edit"] {
        assert_eq!(app.get(uri).await.location, "/", "{uri}");
    }
    assert_eq!(app.post("/users/1", "_method=DELETE").await.location, "/");
}

#[tokio::test]
async fn password_user_must_log_in_and_autologin_url_works() {
    let mut app = App::new().await;
    app.login_admin().await;
    app.post(
        "/users",
        "username=pat&email=p%40x.test&password=s3cret-pw&password_confirmation=s3cret-pw&public_front=0&autologin_allow=1",
    )
    .await;
    let (id, uuid): (i64, String) =
        sqlx::query_as("SELECT id, autologin FROM users WHERE username = 'pat'")
            .fetch_one(&app.db().await)
            .await
            .unwrap();
    app.post(&format!("/userselect/{id}"), "").await;
    assert_eq!(app.get("/").await.location, "/login");
    let body = app.get("/login").await.body;
    let start = body.find("name=\"_token\" value=\"").unwrap() + 21;
    app.token = body[start..start + 40].to_string();
    app.post("/login", "password=wrong").await;
    assert_eq!(app.get("/").await.location, "/login");
    assert_eq!(app.post("/login", "password=s3cret-pw").await.location, "/");
    assert_eq!(app.get("/").await.status, StatusCode::OK);
    app.refresh_token().await;

    // A password change elsewhere ends this session.
    let new_hash = rdash::db::users::hash_password("changed").unwrap();
    sqlx::query("UPDATE users SET password = ? WHERE id = ?")
        .bind(&new_hash)
        .bind(id)
        .execute(&app.db().await)
        .await
        .unwrap();
    assert_eq!(app.get("/").await.location, "/login");
    assert_eq!(app.post("/login", "password=changed").await.location, "/");

    // A fresh visitor gets in with the autologin URL.
    let mut other = App {
        dir: TempDir::new().unwrap(),
        router: app.router.clone(),
        cookie: None,
        token: String::new(),
    };
    assert_eq!(other.get(&format!("/autologin/{uuid}")).await.location, "/");
    let res = other.get("/").await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.body.contains("pat"));
}

#[tokio::test]
async fn settings_round_trip_into_setting_user() {
    let mut app = App::new().await;
    app.login_admin().await;
    let list = app.get("/settings").await.body;
    assert!(list.contains("Appearance") && list.contains(r#"href="/settings/edit/3""#));
    assert!(
        !list.contains(r#"href="/settings/edit/1""#),
        "system setting is not editable"
    );
    assert_eq!(
        app.get("/settings/edit/1").await.status,
        StatusCode::NOT_FOUND
    );

    // text
    assert!(
        app.get("/settings/edit/13").await.body.contains(
            r#"<input type="text" name="value" class="form-control" value="heimdall" />"#
        )
    );
    let res = app
        .post("/settings/edit/13", "_method=PATCH&value=+seed%3C1+")
        .await;
    assert_eq!(res.location, "/settings");
    assert_eq!(app.uservalue(13).await.as_deref(), Some("seed<1"));
    let list = app.get("/settings").await.body;
    assert!(list.contains("You have successfully edited this setting"));
    // User text is shown as text; the system support links stay links.
    assert!(list.contains("seed&lt;1") && !list.contains("seed<1"));
    assert!(list.contains(r#"<a rel="noopener" target="_blank" href="https://discord.gg/"#));
    // A body over the limit is refused, not read as an empty value that clears the setting.
    let patch = Request::patch("/settings/edit/13")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("x-csrf-token", &app.token)
        .body(Body::from(format!(
            "value=x&pad={}",
            "a".repeat(2 * 1024 * 1024)
        )))
        .unwrap();
    let res = app.send(patch).await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(app.uservalue(13).await.as_deref(), Some("seed<1"));
    // Textareas are escaped once, by the template.
    app.post("/settings/edit/11", "_method=PATCH&value=a+%3E+b+%26%26+c")
        .await;
    let list = app.get("/settings").await.body;
    assert!(
        list.contains("<pre>a &#62; b &#38;&#38; c</pre>"),
        "custom JS escaped once"
    );
    // boolean (hidden 0 then checkbox 1)
    app.post("/settings/edit/3", "_method=PATCH&value=0&value=1")
        .await;
    assert_eq!(app.uservalue(3).await.as_deref(), Some("1"));
    assert!(
        app.get("/settings/edit/3")
            .await
            .body
            .contains(r#"value="1" checked="checked""#)
    );
    // select, in the options' JSON order
    let edit = app.get("/settings/edit/7").await.body;
    let (c, b) = (
        edit.find(r#"value="current""#).unwrap(),
        edit.find(r#"value="_blank""#).unwrap(),
    );
    assert!(c < b);
    app.post("/settings/edit/7", "_method=PATCH&value=_blank")
        .await;
    assert_eq!(app.uservalue(7).await.as_deref(), Some("_blank"));
    // search_provider lists the search providers
    let edit = app.get("/settings/edit/4").await.body;
    assert!(edit.contains(r#"<option value="ddg" >DuckDuckGo</option>"#));
    app.post("/settings/edit/4", "_method=PATCH&value=ddg")
        .await;
    assert!(app.get("/settings").await.body.contains("DuckDuckGo"));
    // default_tag lists the tags
    assert!(
        app.get("/settings/edit/15")
            .await
            .body
            .contains(r#"<option value="0-dash" >Home dashboard</option>"#)
    );
    // textarea
    app.post("/settings/edit/11", "_method=PATCH&value=console.log(1)")
        .await;
    assert_eq!(app.uservalue(11).await.as_deref(), Some("console.log(1)"));
    // empty input stores NULL (ConvertEmptyStringsToNull)
    app.post("/settings/edit/13", "_method=PATCH&value=").await;
    assert_eq!(app.uservalue(13).await, None);
    // image
    let res = app
        .post_multipart("/settings/edit/2", &[("_method", "PATCH")], ("value", PNG))
        .await;
    assert_eq!(res.location, "/settings");
    let bg = app.uservalue(2).await.unwrap();
    assert!(bg.starts_with("backgrounds/") && bg.ends_with(".png"));
    assert!(app.dir.path().join("www").join(&bg).is_file());
    let dash = app.get("/").await.body;
    assert!(dash.contains(&format!("background-image: url(storage/{bg})")));
    assert!(
        app.get("/settings/edit/2")
            .await
            .body
            .contains(r#"href="/settings/clear/2""#)
    );
    // a new upload replaces the old file, and clear removes the last one
    app.post_multipart("/settings/edit/2", &[("_method", "PATCH")], ("value", PNG))
        .await;
    let bg2 = app.uservalue(2).await.unwrap();
    assert_ne!(bg, bg2);
    assert!(!app.dir.path().join("www").join(&bg).exists());
    assert!(app.dir.path().join("www").join(&bg2).is_file());
    // clear
    assert_eq!(app.get("/settings/clear/2").await.location, "/settings");
    assert_eq!(app.uservalue(2).await.as_deref(), Some(""));
    assert!(!app.dir.path().join("www").join(&bg2).exists());
    // language takes effect
    app.post("/settings/edit/5", "_method=PATCH&value=de").await;
    assert!(app.get("/").await.body.contains(r#"<html lang="de">"#));
}

#[tokio::test]
async fn custom_css_and_js_appear_on_the_dashboard() {
    let mut app = App::with_admin_js(true).await;
    app.login_admin().await;
    app.post(
        "/settings/edit/10",
        "_method=PATCH&value=body+%7B+color%3A+red%3B+%7D",
    )
    .await;
    app.post("/settings/edit/11", "_method=PATCH&value=window.x%3D1%3B")
        .await;
    let dash = app.get("/").await.body;
    assert!(dash.contains("body { color: red; }"));
    assert!(dash.contains("window.x=1;"));
}

#[tokio::test]
async fn custom_js_is_opt_in_and_passwordless_admin_cannot_save_it() {
    let mut app = App::new().await;
    assert_eq!(
        app.post(
            "/settings/edit/11",
            "_method=PATCH&value=window.synthetic%3D1%3B"
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    app.login_admin().await;
    app.post(
        "/settings/edit/11",
        "_method=PATCH&value=window.synthetic%3D1%3B",
    )
    .await;
    assert!(!app.get("/").await.body.contains("window.synthetic=1;"));
}

#[tokio::test]
async fn background_upload_rejects_non_images() {
    let mut app = App::new().await;
    for bad in [
        &b"<?php echo 1; ?>"[..],
        b"<svg><script>alert(1)</script></svg>",
    ] {
        let res = app
            .post_multipart("/settings/edit/2", &[("_method", "PATCH")], ("value", bad))
            .await;
        assert_eq!(res.location, "/settings");
        assert!(
            app.get("/settings")
                .await
                .body
                .contains("app.alert.error.The value field must be an image.")
        );
    }
    // No file at all is Heimdall's "too big" case.
    app.post("/settings/edit/2", "_method=PATCH").await;
    assert!(app.get("/settings").await.body.contains("File is too big."));
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM setting_user")
        .fetch_one(&app.db().await)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    assert!(!app.dir.path().join("www/backgrounds").exists());
}

#[tokio::test]
async fn csrf_is_required() {
    let mut app = App::new().await;
    for (uri, form) in [
        ("/users", "username=x&email=x%40x.test"),
        ("/users/1", "_method=DELETE"),
        ("/settings/edit/13", "_method=PATCH&value=x"),
    ] {
        let res = app
            .send(
                Request::post(uri)
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from(form))
                    .unwrap(),
            )
            .await;
        assert_eq!(res.status.as_u16(), 419, "{uri}");
    }
    assert_eq!(rdash_count(&app).await, 1);
}

async fn rdash_count(app: &App) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&app.db().await)
        .await
        .unwrap()
}

#[tokio::test]
async fn system_setting_clear_is_404_and_users_page_handles_empty_fields() {
    let mut app = App::new().await;
    assert_eq!(
        app.get("/settings/clear/1").await.status,
        StatusCode::NOT_FOUND
    );
    // The users page needs a password-authenticated admin; check the empty fields on another user.
    app.login_admin().await;
    sqlx::query(
        "INSERT INTO users (id, username, email, password, autologin) VALUES (2, 'kid', 'k@x.test', '', '')",
    )
    .execute(&app.db().await)
    .await
    .unwrap();
    let body = app.get("/users").await.body;
    assert!(!body.contains("/autologin/"), "{body}");
    assert!(body.contains(r#"<td><i class="fa fa-times"></i></td>"#));
}
