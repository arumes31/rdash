//! Items, tags, search and api/item end to end, on a temp config dir with synthetic data.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::SqlitePool;
use tempfile::TempDir;
use tower::ServiceExt;

const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";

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

enum Part<'a> {
    Text(&'a str, &'a str),
    File(&'a str, &'a str, &'a [u8]),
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

    async fn send(&mut self, mut req: Request<Body>) -> Res {
        if let Some(c) = &self.cookie {
            req.headers_mut().insert(header::COOKIE, c.parse().unwrap());
        }
        let res = self.router.clone().oneshot(req).await.unwrap();
        if let Some(sc) = res.headers().get(header::SET_COOKIE) {
            self.cookie = Some(sc.to_str().unwrap().split(';').next().unwrap().to_string());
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

    async fn post_multipart(&mut self, uri: &str, parts: &[Part<'_>]) -> Res {
        let b = "XboundaryX";
        let mut body = Vec::new();
        for p in parts {
            body.extend_from_slice(format!("--{b}\r\n").as_bytes());
            match p {
                Part::Text(n, v) => body.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"{n}\"\r\n\r\n{v}\r\n")
                        .as_bytes(),
                ),
                Part::File(n, f, data) => {
                    body.extend_from_slice(
                        format!(
                            "Content-Disposition: form-data; name=\"{n}\"; filename=\"{f}\"\r\nContent-Type: image/png\r\n\r\n"
                        )
                        .as_bytes(),
                    );
                    body.extend_from_slice(data);
                    body.extend_from_slice(b"\r\n");
                }
            }
        }
        body.extend_from_slice(format!("--{b}--\r\n").as_bytes());
        self.send(
            Request::post(uri)
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={b}"),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
    }

    /// The CSRF token a form page carries.
    async fn csrf(&mut self) -> String {
        let body = self.get("/items/create").await.body;
        let start = body.find("name=\"_token\" value=\"").expect("token field") + 21;
        body[start..start + 40].to_string()
    }
}

#[tokio::test]
async fn shared_tiles_are_readable_but_only_password_admin_can_mutate_them() {
    let mut app = App::new().await;
    let db = app.db().await;
    sqlx::query(
        "INSERT INTO items (id, title, url, pinned, type, user_id, \"order\") VALUES
                 (101, 'Shared tile', 'https://example.test', 1, 0, 0, 9),
                 (102, 'Personal tile', 'https://example.test', 1, 0, 1, 8)",
    )
    .execute(&db)
    .await
    .unwrap();
    assert!(app.get("/items").await.body.contains("Shared tile"));
    assert_eq!(
        app.get("/items/unpin/101").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(app.get("/items/unpin/102").await.status, StatusCode::FOUND);
    assert_eq!(
        app.post_form("/order", "order[]=101&order[]=102")
            .await
            .status,
        StatusCode::OK
    );
    let unchanged: (i64, i64) =
        sqlx::query_as("SELECT pinned, \"order\" FROM items WHERE id = 101")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(unchanged, (1, 9));
    let owned: (i64, i64) = sqlx::query_as("SELECT pinned, \"order\" FROM items WHERE id = 102")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(owned, (0, 1));

    let token = app.csrf().await;
    let password = format!("owner-{:x}", rand::random::<u64>());
    sqlx::query("UPDATE users SET password = ? WHERE id = 1")
        .bind(rdash::db::users::hash_password(&password).unwrap())
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        app.post_form("/login", &format!("_token={token}&password={password}"))
            .await
            .location(),
        "/"
    );
    assert_eq!(app.get("/items/unpin/101").await.status, StatusCode::FOUND);
    let pin: i64 = sqlx::query_scalar("SELECT pinned FROM items WHERE id = 101")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(pin, 0);
}

async fn insert_item(db: &SqlitePool, id: i64, title: &str, pinned: bool, tag: i64) {
    sqlx::query(
        "INSERT INTO items (id, title, colour, url, pinned, \"order\", type, user_id) \
         VALUES (?, ?, '#123456', 'https://example.test', ?, ?, 0, 1)",
    )
    .bind(id)
    .bind(title)
    .bind(pinned)
    .bind(id)
    .execute(db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO item_tag (item_id, tag_id) VALUES (?, ?)")
        .bind(id)
        .bind(tag)
        .execute(db)
        .await
        .unwrap();
}

async fn insert_tag(db: &SqlitePool, id: i64, title: &str, slug: &str) {
    sqlx::query(
        "INSERT INTO items (id, title, url, pinned, type, user_id) VALUES (?, ?, ?, 1, 1, 1)",
    )
    .bind(id)
    .bind(title)
    .bind(slug)
    .execute(db)
    .await
    .unwrap();
}

#[tokio::test]
async fn create_item_with_uploaded_png_appears_on_dashboard() {
    let mut app = App::tiles().await;
    let token = app.csrf().await;
    let res = app
        .post_multipart(
            "/items",
            &[
                Part::Text("_token", &token),
                Part::Text("title", "Synthetic App"),
                Part::Text("url", "https://app.example.test"),
                Part::Text("colour", "#ffffff"),
                Part::Text("pinned", "0"),
                Part::Text("pinned", "1"),
                Part::Text("appid", "null"),
                Part::Text("tags[]", "0"),
                Part::Text("config[enabled]", "0"),
                Part::Text("config[enabled]", "1"),
                Part::Text("config[override_url]", "http://x/é"),
                Part::File("file", "evil.php", PNG),
            ],
        )
        .await;
    assert_eq!(res.status, StatusCode::FOUND, "{}", res.body);
    assert_eq!(res.location(), "/");

    let db = app.db().await;
    let (icon, desc, appid, class): (String, String, String, Option<String>) = sqlx::query_as(
        "SELECT icon, description, appid, class FROM items WHERE title = 'Synthetic App'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(
        icon.starts_with("icons/") && icon.ends_with(".png") && icon.len() == 50,
        "{icon}"
    );
    assert_eq!(
        std::fs::read(app.dir.path().join("www").join(&icon)).unwrap(),
        PNG
    );
    let bs = '\x5c';
    assert_eq!(
        desc,
        format!(r#"{{"enabled":"1","override_url":"http:{bs}/{bs}/x{bs}/{bs}u00e9"}}"#)
    );
    assert_eq!((appid.as_str(), class), ("null", None));

    let dash = app.get("/").await.body;
    assert!(dash.contains("Item created successfully"));
    assert!(dash.contains(&format!("src=\"/storage/{icon}\"")));
    assert!(dash.contains("data-name=\"Synthetic App\""));
    // config[enabled]=1 makes it a live-stats tile.
    assert!(dash.contains("livestats-container"));
}

#[tokio::test]
async fn icon_uploads_over_two_megabytes_are_accepted() {
    let mut app = App::new().await;
    let token = app.csrf().await;
    let mut big = PNG.to_vec();
    big.resize(3 * 1024 * 1024, 0);
    for (uri, title) in [("/items", "Big App"), ("/tags", "Big Tag")] {
        let res = app
            .post_multipart(
                uri,
                &[
                    Part::Text("_token", &token),
                    Part::Text("title", title),
                    Part::Text("url", "https://big.example.test"),
                    Part::File("file", "big.png", &big),
                ],
            )
            .await;
        assert_eq!(res.status, StatusCode::FOUND, "{uri}: {}", res.body);
        let icon: String = sqlx::query_scalar("SELECT icon FROM items WHERE title = ?")
            .bind(title)
            .fetch_one(&app.db().await)
            .await
            .unwrap();
        assert!(icon.ends_with(".png"), "{icon}");
    }
}

#[tokio::test]
async fn home_tag_cannot_be_changed_or_deleted() {
    let mut app = App::new().await;
    let token = app.csrf().await;
    for (uri, form) in [
        ("/tags/0", format!("_token={token}&_method=PUT&title=X")),
        (
            "/items/0",
            format!("_token={token}&_method=PUT&title=X&url=y"),
        ),
        ("/tags/0", format!("_token={token}&_method=DELETE")),
        ("/items/0", format!("_token={token}&_method=DELETE&force=1")),
    ] {
        assert_eq!(
            app.post_form(uri, &form).await.status,
            StatusCode::NOT_FOUND,
            "{uri} {form}"
        );
    }
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM items WHERE id = 0 AND deleted_at IS NULL AND title = 'app.dashboard'",
    )
    .fetch_one(&app.db().await)
    .await
    .unwrap();
    assert_eq!(n, 1);
}

#[tokio::test]
async fn non_image_upload_is_rejected() {
    let mut app = App::new().await;
    let token = app.csrf().await;
    let res = app
        .post_multipart(
            "/items",
            &[
                Part::Text("_token", &token),
                Part::Text("title", "Bad"),
                Part::Text("url", "https://bad.example.test"),
                Part::File("file", "icon.png", b"<?php system($_GET['c']); ?>"),
            ],
        )
        .await;
    assert_eq!(res.status, StatusCode::FOUND);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM items WHERE type = 0")
        .fetch_one(&app.db().await)
        .await
        .unwrap();
    assert_eq!(n, 0);
    assert!(!app.dir.path().join("www/icons").exists());
    let page = app.get("/items/create").await.body;
    assert!(page.contains("The file field must be an image."));

    // Missing title/url: Heimdall's messages.
    let res = app
        .post_form("/items", &format!("_token={token}&title=+&url="))
        .await;
    assert_eq!(res.status, StatusCode::FOUND);
    let page = app.get("/items/create").await.body;
    assert!(page.contains("The title field is required."));
    assert!(page.contains("The url field is required."));
}

#[tokio::test]
async fn csrf_is_required_on_store() {
    let mut app = App::new().await;
    let res = app.post_form("/items", "title=x&url=https://x.test").await;
    assert_eq!(res.status.as_u16(), 419);
    let res = app
        .post_form("/items", "_token=wrong&title=x&url=https://x.test")
        .await;
    assert_eq!(res.status.as_u16(), 419);
}

#[tokio::test]
async fn update_with_tags() {
    let mut app = App::new().await;
    let token = app.csrf().await;
    let res = app
        .post_form(
            "/tags",
            &format!("_token={token}&title=Media+Box&colour=%23ff0000&pinned=0&pinned=1"),
        )
        .await;
    assert_eq!((res.status, res.location()), (StatusCode::FOUND, "/"));
    let db = app.db().await;
    let (tag_id, slug): (i64, String) =
        sqlx::query_as("SELECT id, url FROM items WHERE type = 1 AND title = 'Media Box'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(slug, "media-box");

    insert_item(&db, 10, "Old", true, 0).await;
    sqlx::query("UPDATE items SET icon = 'icons/keep.png', description = '{\"password\":\"s3cret\",\"enabled\":\"1\"}' WHERE id = 10")
        .execute(&db)
        .await
        .unwrap();
    let edit = app.get("/items/10/edit").await.body;
    assert!(
        edit.contains(r#"<form method="POST" action="/items/10" data-item-id="10" id="itemform""#)
    );
    assert!(edit.contains(r#"<option value="0" selected="selected">Home dashboard</option>"#));
    assert!(edit.contains(&format!(r#"<option value="{tag_id}">Media Box</option>"#)));
    assert!(edit.contains(r#"<div id="sapconfig" style="display: block;">"#));

    let res = app
        .post_form(
            "/items/10",
            &format!(
                "_token={token}&_method=PATCH&title=New+Title&url=https://example.test&pinned=0\
                 &tags[]=0&tags[]={tag_id}&tags[]=999&config[enabled]=1&config[password]="
            ),
        )
        .await;
    assert_eq!(
        (res.status, res.location()),
        (StatusCode::FOUND, "/"),
        "{}",
        res.body
    );
    let (title, pinned, icon, desc): (String, bool, String, String) =
        sqlx::query_as("SELECT title, pinned, icon, description FROM items WHERE id = 10")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(
        (title.as_str(), pinned, icon.as_str()),
        ("New Title", false, "icons/keep.png")
    );
    assert_eq!(desc, r#"{"enabled":"1","password":"s3cret"}"#);

    // The "*****" mask Heimdall's JS shows must never replace the stored password.
    app.post_form(
        "/items/10",
        &format!(
            "_token={token}&_method=PATCH&title=New+Title&url=https://example.test&pinned=0\
             &tags[]=0&tags[]={tag_id}&config[enabled]=1&config[password]=*****"
        ),
    )
    .await;
    let desc: String = sqlx::query_scalar("SELECT description FROM items WHERE id = 10")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(desc, r#"{"enabled":"1","password":"s3cret"}"#);
    // A new app URL drops the stored password: it must never be sent to another host.
    app.post_form(
        "/items/10",
        &format!(
            "_token={token}&_method=PATCH&title=New+Title&url=https://new.test&pinned=0\
             &tags[]=0&tags[]={tag_id}&config[enabled]=1&config[password]="
        ),
    )
    .await;
    let desc: String = sqlx::query_scalar("SELECT description FROM items WHERE id = 10")
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(!desc.contains("s3cret"), "{desc}");
    // The same when the form sends no config at all and the stored one is kept.
    sqlx::query("UPDATE items SET url = 'https://example.test', description = '{\"password\":\"s3cret\",\"apikey\":\"k\",\"enabled\":\"1\"}' WHERE id = 10")
        .execute(&db)
        .await
        .unwrap();
    app.post_form(
        "/items/10",
        &format!(
            "_token={token}&_method=PATCH&title=New+Title&url=https://elsewhere.test&pinned=0&tags[]=0&tags[]={tag_id}"
        ),
    )
    .await;
    let desc: String = sqlx::query_scalar("SELECT description FROM items WHERE id = 10")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(desc, r#"{"enabled":"1"}"#);
    let tags: Vec<i64> =
        sqlx::query_scalar("SELECT tag_id FROM item_tag WHERE item_id = 10 ORDER BY tag_id")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(tags, vec![0, tag_id]);
    let list = app.get("/items").await.body;
    assert!(list.contains("<td>Home dashboard, Media Box</td>"));
    assert!(
        list.contains("Item updated successfully")
            || app.get("/").await.body.contains("Item updated")
    );
}

#[tokio::test]
async fn soft_delete_restore_and_force_delete() {
    let mut app = App::new().await;
    let db = app.db().await;
    insert_item(&db, 5, "Doomed", true, 0).await;
    let token = app.csrf().await;
    let res = app
        .post_form("/items/5", &format!("_token={token}&_method=DELETE"))
        .await;
    assert_eq!((res.status, res.location()), (StatusCode::FOUND, "/items"));
    let deleted: Option<String> = sqlx::query_scalar("SELECT deleted_at FROM items WHERE id = 5")
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(deleted.is_some());
    let list = app.get("/items").await.body;
    assert!(list.contains("Item deleted successfully"));
    assert!(list.contains(r#"<a class="trashed" href="/items?trash=1">"#));
    assert!(
        app.get("/items?trash=1")
            .await
            .body
            .contains("/items/restore/5")
    );

    let res = app.get("/items/restore/5").await;
    assert_eq!((res.status, res.location()), (StatusCode::FOUND, "/items"));
    let deleted: Option<String> = sqlx::query_scalar("SELECT deleted_at FROM items WHERE id = 5")
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(deleted.is_none());

    // A stale trash page cannot permanently delete the restored row.
    let force = format!("_token={token}&_method=DELETE&force=1");
    let res = app.post_form("/items/5", &force).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM items WHERE id = 5")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(rows, 1);

    app.post_form("/items/5", &format!("_token={token}&_method=DELETE"))
        .await;
    let res = app.post_form("/items/5", &force).await;
    assert_eq!(res.status, StatusCode::FOUND);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM item_tag WHERE item_id = 5")
        .fetch_one(&db)
        .await
        .unwrap();
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM items WHERE id = 5")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!((n, rows), (0, 0));
}

#[tokio::test]
async fn pin_toggle_ajax_returns_sortable() {
    let mut app = App::new().await;
    let db = app.db().await;
    insert_item(&db, 1, "Pinned One", true, 0).await;
    insert_tag(&db, 2, "Folder", "folder").await;
    let res = app.get("/items/pintoggle/1/true/0").await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(
        res.body
            .trim_start()
            .starts_with(r#"<div id="sortable" class="">"#)
    );
    assert!(res.body.contains(r#"<section class="add-item active">"#));
    assert!(res.body.contains(r#"data-name="Folder""#));
    assert!(!res.body.contains("Pinned One"));
    let res = app.get("/items/pintoggle/1/true/0").await;
    assert!(res.body.contains(r#"data-name="Pinned One""#));
    // Without ajax: back to the dashboard.
    let res = app.get("/items/pintoggle/1").await;
    assert_eq!((res.status, res.location()), (StatusCode::FOUND, "/"));
    assert_eq!(
        app.get("/items/pintoggle/99/true/0").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn order_is_saved_without_csrf() {
    let mut app = App::new().await;
    let db = app.db().await;
    insert_item(&db, 1, "A", true, 0).await;
    insert_item(&db, 2, "B", true, 0).await;
    let res = app
        .post_form(
            "/order",
            "order%5B%5D=2&order%5B%5D=&order%5B%5D=1&order%5B%5D=77",
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let orders: Vec<(i64, i64)> =
        sqlx::query_as("SELECT id, \"order\" FROM items WHERE type = 0 ORDER BY id")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(orders, vec![(1, 1), (2, 0)]);
}

#[tokio::test]
async fn tag_page_shows_its_apps() {
    let mut app = App::new().await;
    let db = app.db().await;
    insert_tag(&db, 3, "Media", "media").await;
    insert_item(&db, 4, "Player", true, 3).await;
    insert_item(&db, 5, "Hidden", false, 3).await;
    let res = app.get("/tag/media").await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.body.contains(r#"data-name="Player""#));
    assert!(!res.body.contains(r#"data-name="Hidden""#));
    assert!(
        res.body
            .contains(r#"data-tag="3" data-id="5" href="/items/pintoggle/5""#)
    );
    assert!(res.body.contains(r#"id="config-button""#));
    assert!(res.body.contains("tag-media"));
    assert_eq!(app.get("/tags/media").await.status, StatusCode::OK);
    assert_eq!(app.get("/tag/nope").await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get("/tag/add/3/5").await.body, "1");
    assert_eq!(app.get("/tag/add/5/3").await.body, "0");
    let tags = app.get("/tags").await.body;
    assert!(tags.contains(r#"<td><a href="/tag/media">/tag/media</a></td>"#));
}

#[tokio::test]
async fn search_routes() {
    let mut app = App::new().await;
    let res = app.get("/search?provider=google&q=a%20b%26").await;
    assert_eq!(res.status, StatusCode::FOUND);
    assert_eq!(
        res.location(),
        "https://www.google.com/search?q=a+b%26amp%3B"
    );
    assert_eq!(
        app.get("/search?provider=nope&q=x").await.status,
        StatusCode::NOT_FOUND
    );

    assert_eq!(
        app.get("/search/autocomplete?provider=google&q=")
            .await
            .body,
        "[]"
    );
    assert_eq!(
        app.get("/search/autocomplete?provider=nope&q=x").await.body,
        "[]"
    );

    // A provider whose autocomplete endpoint is a local synthetic server.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = Router::new().route(
        "/ac",
        axum::routing::get(
            |axum::extract::RawQuery(q): axum::extract::RawQuery| async move {
                format!(r#"["{0}",["{0} one","{0} two"]]"#, q.unwrap_or_default())
            },
        ),
    );
    tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
    std::fs::write(
        app.dir.path().join("www/searchproviders.yaml"),
        format!(
            "local:\n  id: local\n  url: http://example.test/s\n  name: Local\n  query: q\n  autocomplete: http://{addr}/ac?{{query}}\n"
        ),
    )
    .unwrap();
    let res = app.get("/search/autocomplete?provider=local&q=abc").await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body, r#"["abc one","abc two"]"#);

    let db = app.db().await;
    insert_tag(&db, 3, "Media", "media").await;
    insert_item(&db, 4, "Player", false, 3).await;
    let res = app.get("/search/items").await;
    let v: serde_json::Value = serde_json::from_str(&res.body).unwrap();
    assert_eq!(v["items"][0]["title"], "Player");
    assert_eq!(v["items"][0]["tags"], serde_json::json!(["Media"]));
    assert_eq!(v["target"], "heimdall");
}

#[tokio::test]
async fn api_item_export_and_import() {
    let mut app = App::new().await;
    let db = app.db().await;
    insert_tag(&db, 3, "Media", "media").await;
    insert_item(&db, 4, "Player", true, 3).await;
    sqlx::query("INSERT INTO item_tag (item_id, tag_id) VALUES (4, 0)")
        .execute(&db)
        .await
        .unwrap();
    let res = app.get("/api/item").await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.body,
        r##"[{"title":"Player","colour":"#123456","url":"https:\/\/example.test","description":null,"appid":null,"appdescription":null,"pinned":1,"pinned_order":4,"tags":["Media"]}]"##
    );

    let token = app.csrf().await;
    let item = serde_json::json!({
        "pinned": 1, "order": 7, "tags": ["Media", "Brand New", 0],
        "appid": null, "title": "Imported", "colour": "#000000", "url": "https://imp.test",
        "appdescription": "d", "config": {"enabled": true, "apikey": "k"}
    });
    let res = app
        .send(
            Request::post("/api/item")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", &token)
                .body(Body::from(item.to_string()))
                .unwrap(),
        )
        .await;
    assert_eq!(
        (res.status, res.body.as_str()),
        (StatusCode::OK, r#"{"status":"OK"}"#)
    );
    let (id, order, desc): (i64, i64, String) =
        sqlx::query_as("SELECT id, \"order\", description FROM items WHERE title = 'Imported'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(order, 7);
    assert_eq!(desc, r#"{"enabled":true,"apikey":"k"}"#);
    let tags: Vec<String> = sqlx::query_scalar(
        "SELECT t.url FROM item_tag it JOIN items t ON t.id = it.tag_id WHERE it.item_id = ? ORDER BY t.id",
    )
    .bind(id)
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(tags, vec!["", "media", "brand-new"]);
    assert_eq!(app.get("/api/item/999").await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get("/import").await.status, StatusCode::OK);
}

#[tokio::test]
async fn websitelookup_refuses_bad_and_internal_urls() {
    use base64::Engine;
    let mut app = App::new().await;
    let enc = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);
    assert_eq!(
        app.get(&format!("/items/websitelookup/{}", enc("not a url")))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        app.get(&format!(
            "/items/websitelookup/{}",
            enc("file:///etc/passwd")
        ))
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.get(&format!(
            "/items/websitelookup/{}",
            enc("http://127.0.0.1:9/")
        ))
        .await
        .status,
        StatusCode::FORBIDDEN
    );
}

async fn post_json(app: &mut App, uri: &str, json: serde_json::Value, token: Option<&str>) -> Res {
    let mut req = Request::post(uri).header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = token {
        req = req.header("x-csrf-token", t);
    }
    app.send(req.body(Body::from(json.to_string())).unwrap())
        .await
}

#[tokio::test]
async fn active_url_schemes_are_refused_and_never_linked() {
    let mut app = App::new().await;
    let token = app.csrf().await;
    let res = app
        .post_form(
            "/items",
            &format!("_token={token}&title=X&url=+JavaScript%3Aalert(1)&tags%5B%5D=0"),
        )
        .await;
    assert_eq!(res.status, StatusCode::FOUND);
    assert!(
        app.get("/")
            .await
            .body
            .contains("The url field format is invalid.")
    );
    // A row Heimdall saved still renders, without the script link.
    let db = app.db().await;
    insert_item(&db, 5, "Old", true, 0).await;
    sqlx::query("UPDATE items SET url = 'javascript:alert(1)' WHERE id = 5")
        .execute(&db)
        .await
        .unwrap();
    for page in ["/", "/items"] {
        let body = app.get(page).await.body;
        assert!(body.contains("Old"), "{page}");
        assert!(!body.contains("href=\"javascript:"), "{page}");
    }
}

#[tokio::test]
async fn item_saves_keep_types_tags_and_config() {
    let mut app = App::new().await;
    let db = app.db().await;
    insert_tag(&db, 3, "Media", "media").await;
    insert_item(&db, 5, "Player", true, 0).await;
    sqlx::query("UPDATE items SET appid = 'noadapter', description = '{\"x\":1}' WHERE id = 5")
        .execute(&db)
        .await
        .unwrap();
    let token = app.csrf().await;

    // tags[0]=..&tags[1]=.. (a PHP indexed array) assigns both; a tile rdash renders no
    // config form for keeps its stored config.
    let res = app
        .post_form(
            "/items/5",
            &format!(
                "_token={token}&_method=PATCH&title=Player2&url=https://p.test&appid=noadapter&tags%5B0%5D=0&tags%5B1%5D=3"
            ),
        )
        .await;
    assert_eq!(res.status, StatusCode::FOUND, "{}", res.body);
    let (title, desc): (String, Option<String>) =
        sqlx::query_as("SELECT title, description FROM items WHERE id = 5")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(
        (title.as_str(), desc.as_deref()),
        ("Player2", Some(r#"{"x":1}"#))
    );
    let tags: Vec<i64> =
        sqlx::query_scalar("SELECT tag_id FROM item_tag WHERE item_id = 5 ORDER BY tag_id")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(tags, vec![0, 3]);

    // Apps and tags stay on their own routes.
    assert_eq!(app.get("/tags/5/edit").await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get("/items/3/edit").await.status, StatusCode::NOT_FOUND);
    let res = app
        .post_form(
            "/tags/5",
            &format!("_token={token}&_method=PATCH&title=Hijack"),
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = app
        .post_form("/items/3", &format!("_token={token}&_method=DELETE"))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // A posted type cannot turn a tag into an app.
    let res = app
        .post_form(
            "/tags/3",
            &format!("_token={token}&_method=PATCH&title=Films&type=0"),
        )
        .await;
    assert_eq!(res.status, StatusCode::FOUND);
    let ty: i64 = sqlx::query_scalar("SELECT type FROM items WHERE id = 3")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(ty, 1);

    // Attached twice, shown once.
    for _ in 0..2 {
        assert_eq!(app.get("/tag/add/3/5").await.body, "1");
    }
    let body = app.get("/tag/films").await.body;
    assert_eq!(body.matches("data-name=\"Player2\"").count(), 1, "{body}");
}

#[tokio::test]
async fn pin_toggle_in_tags_mode_and_missing_tag() {
    let mut app = App::new().await;
    let db = app.db().await;
    insert_tag(&db, 3, "Media", "media").await;
    insert_item(&db, 5, "Home", true, 0).await;
    insert_item(&db, 6, "Elsewhere", true, 3).await;
    sqlx::query("UPDATE settings SET value = 'tags' WHERE key = 'treat_tags_as'")
        .execute(&db)
        .await
        .unwrap();
    let pinned = |db: SqlitePool| async move {
        sqlx::query_scalar::<_, bool>("SELECT pinned FROM items WHERE id = 5")
            .fetch_one(&db)
            .await
            .unwrap()
    };
    // Tags mode lists every pinned app, so the AJAX answer must too.
    let res = app.get("/items/pintoggle/5/1/0").await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.body.contains("Elsewhere"), "{}", res.body);
    assert!(!pinned(db.clone()).await);
    // A missing tag answers 404 and changes nothing.
    let res = app.get("/items/pintoggle/5/1/999").await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert!(!pinned(db.clone()).await);
}

#[tokio::test]
async fn api_import_validates_before_creating_tags_and_reads_json_token() {
    let mut app = App::new().await;
    let db = app.db().await;
    let token = app.csrf().await;
    let item = serde_json::json!({"title": "No URL", "tags": ["Orphan"]});
    let res = post_json(&mut app, "/api/item", item, Some(&token)).await;
    assert_eq!(res.status, StatusCode::FOUND);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM items WHERE title = 'Orphan'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(n, 0);

    // `_token` in a JSON body counts, as in Laravel; a wrong one does not.
    let item = serde_json::json!({"_token": token, "title": "J", "url": "https://j.test"});
    let res = post_json(&mut app, "/api/item", item, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let item = serde_json::json!({"_token": "nope", "title": "J", "url": "https://j.test"});
    let res = post_json(&mut app, "/api/item", item, None).await;
    assert_eq!(res.status.as_u16(), 419);
}

#[tokio::test]
async fn cross_site_posts_to_token_free_routes_are_refused() {
    let mut app = App::new().await;
    let db = app.db().await;
    insert_item(&db, 1, "A", true, 0).await;
    for uri in ["/order", "/appload", "/test_config"] {
        let req = Request::post(uri)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("sec-fetch-site", "cross-site")
            .body(Body::from("order%5B%5D=1"))
            .unwrap();
        assert_eq!(app.send(req).await.status, StatusCode::FORBIDDEN, "{uri}");
    }
}

#[tokio::test]
async fn another_users_items_are_out_of_reach() {
    let mut app = App::new().await;
    let db = app.db().await;
    sqlx::query("INSERT INTO users (id, username, email) VALUES (2, 'kid', 'k@x.test')")
        .execute(&db)
        .await
        .unwrap();
    insert_item(&db, 5, "Theirs", true, 0).await;
    sqlx::query("UPDATE items SET user_id = 2 WHERE id = 5")
        .execute(&db)
        .await
        .unwrap();
    // The session is user 1 (admin): every way to read or change item 5 finds nothing.
    for uri in ["/items/5/edit", "/api/item/5", "/api/item/5/edit"] {
        let res = app.get(uri).await;
        assert!(!res.body.contains("Theirs"), "{uri} leaked the item");
        assert_ne!(res.status, StatusCode::OK, "{uri}");
    }
    let token = app.csrf().await;
    app.post_form(
        "/items/5",
        &format!("_token={token}&_method=PATCH&title=Mine&url=https%3A%2F%2Fevil.test"),
    )
    .await;
    app.post_form("/items/5", &format!("_token={token}&_method=DELETE"))
        .await;
    app.get("/items/pintoggle/5").await;
    let (title, deleted, pinned, user): (String, Option<String>, bool, i64) =
        sqlx::query_as("SELECT title, deleted_at, pinned, user_id FROM items WHERE id = 5")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(
        (title.as_str(), deleted, pinned, user),
        ("Theirs", None, true, 2)
    );
}

#[tokio::test]
async fn redirects_back_never_leave_the_site() {
    let mut app = App::new().await;
    let token = app.csrf().await;
    let req = Request::post("/items")
        .header("content-type", "application/x-www-form-urlencoded")
        .header("referer", "https://dash.example.test//evil.example/x")
        .body(Body::from(format!("_token={token}")))
        .unwrap();
    let res = app.send(req).await;
    assert_eq!(res.status, StatusCode::FOUND);
    assert_eq!(res.location(), "/");
}

/// Icon files: one still in use survives a replace, an old copy of the edit form cannot lose the
/// current icon, and a permanent delete removes the file once nothing uses it.
#[tokio::test]
async fn icon_files_follow_the_items_that_use_them() {
    let mut app = App::new().await;
    let db = app.db().await;
    let icons = app.dir.path().join("www/icons");
    std::fs::create_dir_all(&icons).unwrap();
    std::fs::write(icons.join("shared.png"), PNG).unwrap();
    for id in [20, 21] {
        insert_item(&db, id, "Twin", true, 0).await;
    }
    sqlx::query("UPDATE items SET icon = 'icons/shared.png' WHERE id IN (20, 21)")
        .execute(&db)
        .await
        .unwrap();
    let icon_of = |id: i64| {
        let db = db.clone();
        async move {
            sqlx::query_scalar::<_, String>("SELECT icon FROM items WHERE id = ?")
                .bind(id)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    let token = app.csrf().await;
    let edit = |icon: &'static str| {
        vec![
            Part::Text("_method", "PATCH"),
            Part::Text("title", "Twin"),
            Part::Text("url", "https://example.test"),
            Part::Text("tags[]", "0"),
            Part::Text("icon", icon),
        ]
    };

    // Item 20 gets its own icon: item 21 still uses the shared file.
    let mut parts = edit("icons/shared.png");
    parts.push(Part::Text("_token", &token));
    parts.push(Part::File("file", "new.png", PNG));
    app.post_multipart("/items/20", &parts).await;
    let own = icon_of(20).await;
    assert_ne!(own, "icons/shared.png");
    assert!(icons.join("shared.png").is_file());
    assert!(app.dir.path().join("www").join(&own).is_file());

    // An older copy of the form names an icon that is gone: the current one stays.
    let mut parts = edit("icons/gone.png");
    parts.push(Part::Text("_token", &token));
    app.post_multipart("/items/20", &parts).await;
    assert_eq!(icon_of(20).await, own);
    assert!(app.dir.path().join("www").join(&own).is_file());

    // Deleted for good: the file goes with its last user.
    let delete = format!("_token={token}&_method=DELETE");
    for id in [20, 21] {
        app.post_form(&format!("/items/{id}"), &delete).await;
        let res = app
            .post_form(&format!("/items/{id}"), &format!("{delete}&force=1"))
            .await;
        assert_eq!(res.status, StatusCode::FOUND);
        assert_eq!(icons.join("shared.png").exists(), id == 20);
    }
    assert!(!app.dir.path().join("www").join(&own).exists());
}

#[tokio::test]
async fn audit_regressions_items_and_tags() {
    let mut app = App::new().await;
    let db = app.db().await;
    insert_tag(&db, 3, "Media", "media").await;
    insert_item(&db, 5, "App", true, 3).await;
    let token = app.csrf().await;

    // Creating an item with a bogus/missing icon path drops it to NULL.
    let res = app
        .post_form(
            "/items",
            &format!(
                "_token={token}&title=NoIcon&url=https://x.test&icon=../../rdash.key&tags[]=0"
            ),
        )
        .await;
    assert_eq!(res.status, StatusCode::FOUND);
    let icon: Option<String> = sqlx::query_scalar("SELECT icon FROM items WHERE title = 'NoIcon'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(icon, None);

    // Updating an item with type=1 keeps it as an app.
    let res = app
        .post_form(
            "/items/5",
            &format!("_token={token}&_method=PATCH&title=App&url=https://x.test&type=1&tags[]=3"),
        )
        .await;
    assert_eq!(res.status, StatusCode::FOUND);
    let ty: i64 = sqlx::query_scalar("SELECT type FROM items WHERE id = 5")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(ty, 0);

    // Restoring a missing or live item returns 404.
    assert_eq!(
        app.get("/items/restore/999").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.get("/items/restore/5").await.status,
        StatusCode::NOT_FOUND
    );

    // Home tag cannot be pin-toggled; pintoggle rejects a non-tag target.
    assert_eq!(
        app.get("/items/pintoggle/0").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.get("/items/pintoggle/5/1/5").await.status,
        StatusCode::NOT_FOUND
    );

    // tag/add rejects non-tag targets and deduplicates repeated attaches.
    assert_eq!(app.get("/tag/add/5/5").await.body, "0");
    for _ in 0..2 {
        assert_eq!(app.get("/tag/add/3/5").await.body, "1");
    }
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM item_tag WHERE tag_id = 3 AND item_id = 5")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(count, 1);

    // A search provider without a URL redirects home.
    assert_eq!(
        app.get("/search?provider=tiles&q=foo").await.location(),
        "/"
    );

    // Failed API import (invalid file/missing url) leaves no orphan tags.
    let bad = serde_json::json!({"title": "Bad", "url": "javascript:x", "tags": ["GhostTag"]});
    let res = post_json(&mut app, "/api/item", bad, Some(&token)).await;
    assert_eq!(res.status, StatusCode::FOUND);
    let ghosts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM items WHERE title = 'GhostTag'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(ghosts, 0);

    // Categories mode renders properly via the batched query.
    let mut tiles = App::tiles().await;
    let tdb = tiles.db().await;
    insert_tag(&tdb, 3, "Media", "media").await;
    insert_item(&tdb, 5, "Player", true, 3).await;
    sqlx::query("UPDATE settings SET value = 'categories' WHERE key = 'treat_tags_as'")
        .execute(&tdb)
        .await
        .unwrap();
    let body = tiles.get("/").await.body;
    assert!(body.contains("data-name=\"Media\"") && body.contains("data-name=\"Player\""));
}

/// Parsed, `[0,0,...]` or `a&a&...` takes 40 times its size: 11 MB from one visitor would be 450 MB.
#[tokio::test]
async fn large_bodies_without_files_are_not_parsed() {
    let mut app = App::new().await;
    let db = app.db().await;
    insert_item(&db, 1, "A", true, 0).await;
    let pad = "0,".repeat(1024 * 1024);
    let json = format!("{{\"order\":[1],\"pad\":[{pad}0]}}");
    let form = format!("order[]=1&pad={pad}");
    let post = |uri: &str, content_type: &str, body: &str| {
        Request::post(uri)
            .header(header::CONTENT_TYPE, content_type)
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    for (content_type, body) in [
        ("application/json", &json),
        ("application/x-www-form-urlencoded", &form),
    ] {
        let res = app.send(post("/order", content_type, body)).await;
        assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE, "{content_type}");
    }
    // The session layer does not read other types; the handler must not parse them either.
    app.send(post("/order", "text/plain", &form)).await;
    let order: i64 = sqlx::query_scalar("SELECT \"order\" FROM items WHERE id = 1")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(order, 1);
    let res = app
        .send(post(
            "/appload",
            "application/vnd.api+json",
            &json[..100_000],
        ))
        .await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE);
}
