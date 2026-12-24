//! `items` (apps with type 0, tags with type 1) and the `item_tag` pivot.

use std::collections::HashMap;

use serde_json::Value;
use sqlx::{FromRow, SqliteConnection, SqlitePool};

/// The home dashboard tag (title `app.dashboard`, id 0).
pub const DASHBOARD_TAG: i64 = 0;
pub const TYPE_ITEM: i64 = 0;
pub const TYPE_TAG: i64 = 1;

#[derive(Clone, Debug, FromRow)]
pub struct Item {
    pub id: i64,
    pub title: String,
    pub colour: Option<String>,
    pub icon: Option<String>,
    pub url: String,
    /// Enhanced-app config JSON (Heimdall stores it here).
    pub description: Option<String>,
    pub pinned: bool,
    pub order: i64,
    pub deleted_at: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    #[sqlx(rename = "type")]
    pub item_type: i64,
    pub user_id: i64,
    pub class: Option<String>,
    pub appid: Option<String>,
    pub appdescription: Option<String>,
    pub role: Option<String>,
}

// Macros rather than consts so queries stay `&'static str` literals (sqlx's SqlSafeStr).

/// Global scopes of Item: not soft-deleted, owned by the user or shared (user 0).
/// `?1` must be bound to the current user's id.
macro_rules! scope {
    () => {
        "i.deleted_at IS NULL AND (i.user_id = ?1 OR i.user_id = 0)"
    };
}

/// `whereHas('parents', id = 0)`: the item hangs off the home dashboard tag.
macro_rules! on_dashboard {
    () => {
        "EXISTS (SELECT 1 FROM item_tag it JOIN items t ON t.id = it.tag_id \
         WHERE it.item_id = i.id AND t.id = 0 AND t.deleted_at IS NULL AND (t.user_id = ?1 OR t.user_id = 0))"
    };
}

macro_rules! by_order {
    () => {
        " ORDER BY i.\"order\" ASC, i.id ASC"
    };
}

impl Item {
    pub fn is_tag(&self) -> bool {
        self.item_type == TYPE_TAG
    }

    /// Item::title accessor: the dashboard tag's title is a translation key.
    pub fn display_title(&self, lang: &str) -> String {
        if self.title == "app.dashboard" {
            crate::i18n::get().t(lang, "app.dashboard")
        } else {
            self.title.clone()
        }
    }

    /// Item::link: tags link to `/tag/<slug>`, apps to their URL.
    pub fn link(&self) -> String {
        if self.is_tag() {
            format!("/tag/{}", self.url)
        } else if is_active_url(&self.url) {
            // Rows saved before the check (or by Heimdall) render, but never run script.
            "#".into()
        } else {
            self.url.clone()
        }
    }

    /// Item::tag_url: the taglist slug (`0-dash` for the home tag).
    pub fn tag_url(&self) -> String {
        if self.id == DASHBOARD_TAG {
            "0-dash".into()
        } else {
            self.url.clone()
        }
    }

    /// Item::icon_url
    pub fn icon_url(&self) -> String {
        match self.icon.as_deref() {
            Some(icon) if !icon.is_empty() => {
                format!("/storage/{}", icon.replace("supportedapps", "icons"))
            }
            _ => "/img/heimdall-icon-small.png".into(),
        }
    }

    pub fn link_icon(&self) -> &'static str {
        if self.is_tag() {
            "fa-tag"
        } else {
            "fa-arrow-alt-to-right"
        }
    }

    /// Route prefix of the edit link (`tags` or `items`).
    pub fn link_type(&self) -> &'static str {
        if self.is_tag() { "tags" } else { "items" }
    }

    /// Item::getconfig, minus the url/override_url fields Heimdall merges in.
    pub fn config(&self) -> Option<Value> {
        let d = self.description.as_deref().filter(|d| !d.is_empty())?;
        serde_json::from_str(d).ok()
    }

    /// Item::enabled: an enhanced app with `enabled` set in its config.
    pub fn enabled(&self) -> bool {
        self.config()
            .and_then(|c| c.get("enabled").map(php_bool))
            .unwrap_or(false)
    }
}

/// A URL whose scheme runs code when followed (`javascript:`, `data:`, `vbscript:`), read the
/// way browsers do: leading spaces/controls skipped, tabs and newlines inside ignored.
pub fn is_active_url(url: &str) -> bool {
    let scheme: String = url
        .trim_start_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .take_while(|c| *c != ':')
        .collect::<String>()
        .to_ascii_lowercase();
    url.contains(':') && matches!(scheme.as_str(), "javascript" | "data" | "vbscript")
}

/// PHP `(bool)` of a decoded JSON value.
pub fn php_bool(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !(s.is_empty() || s == "0"),
        Value::Array(a) => !a.is_empty(),
        Value::Object(_) => true,
    }
}

async fn fetch(pool: &SqlitePool, sql: &'static str, user_id: i64) -> sqlx::Result<Vec<Item>> {
    sqlx::query_as(sql).bind(user_id).fetch_all(pool).await
}

/// Folders mode dashboard: pinned items on the home tag plus pinned tags.
pub async fn dashboard_folders(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Vec<Item>> {
    const SQL: &str = concat!(
        "SELECT i.* FROM items i WHERE (",
        on_dashboard!(),
        " OR i.type = 1) AND i.pinned = 1 AND ",
        scope!(),
        by_order!()
    );
    fetch(pool, SQL, user_id).await
}

/// Folders mode pin list: items on the home tag and every tag but the home tag.
pub async fn pinlist_folders(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Vec<Item>> {
    const SQL: &str = concat!(
        "SELECT i.* FROM items i WHERE (",
        on_dashboard!(),
        " OR (i.type = 1 AND i.id <> 0)) AND ",
        scope!(),
        by_order!()
    );
    fetch(pool, SQL, user_id).await
}

/// All apps (type 0), optionally only pinned ones, by order (tags mode).
pub async fn apps(pool: &SqlitePool, user_id: i64, pinned_only: bool) -> sqlx::Result<Vec<Item>> {
    const PINNED: &str = concat!(
        "SELECT i.* FROM items i WHERE i.type = 0 AND i.pinned = 1 AND ",
        scope!(),
        by_order!()
    );
    const ALL: &str = concat!(
        "SELECT i.* FROM items i WHERE i.type = 0 AND ",
        scope!(),
        by_order!()
    );
    fetch(pool, if pinned_only { PINNED } else { ALL }, user_id).await
}

/// Item::taglist: the home tag plus every pinned tag, by order.
pub async fn taglist(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Vec<Item>> {
    const SQL: &str = concat!(
        "SELECT i.* FROM items i WHERE (i.id = 0 OR (i.type = 1 AND i.pinned = 1)) AND ",
        scope!(),
        by_order!()
    );
    fetch(pool, SQL, user_id).await
}

/// Categories mode: pinned items that have children, each with its pinned children.
pub async fn categories(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Vec<(Item, Vec<Item>)>> {
    const SQL: &str = concat!(
        "SELECT i.* FROM items i WHERE EXISTS (SELECT 1 FROM item_tag it JOIN items c ON c.id = it.item_id \
         WHERE it.tag_id = i.id AND c.deleted_at IS NULL AND (c.user_id = ?1 OR c.user_id = 0)) \
         AND i.pinned = 1 AND ",
        scope!(),
        by_order!()
    );
    let cats = fetch(pool, SQL, user_id).await?;
    if cats.is_empty() {
        return Ok(Vec::new());
    }
    #[derive(FromRow)]
    struct CatChild {
        tag_id: i64,
        #[sqlx(flatten)]
        item: Item,
    }
    // Two queries total instead of one per category; DISTINCT deduplicates duplicate pivots.
    const CHILDREN: &str = concat!(
        "SELECT DISTINCT it.tag_id, i.* FROM item_tag it JOIN items i ON i.id = it.item_id \
         WHERE i.pinned = 1 AND ",
        scope!(),
        " AND it.tag_id IN (SELECT id FROM items WHERE pinned = 1 AND deleted_at IS NULL AND (user_id = ?1 OR user_id = 0))",
        by_order!()
    );
    let rows: Vec<CatChild> = sqlx::query_as(CHILDREN)
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    let mut by_cat: HashMap<i64, Vec<Item>> = HashMap::new();
    for row in rows {
        by_cat.entry(row.tag_id).or_default().push(row.item);
    }
    Ok(cats
        .into_iter()
        .map(|cat| {
            let children = by_cat.remove(&cat.id).unwrap_or_default();
            (cat, children)
        })
        .collect())
}

/// Items tagged with `tag_id`, by order.
pub async fn children(
    pool: &SqlitePool,
    user_id: i64,
    tag_id: i64,
    pinned_only: bool,
) -> sqlx::Result<Vec<Item>> {
    // EXISTS, not a JOIN: item_tag has no unique key, so a pair attached twice is one child.
    const PINNED: &str = concat!(
        "SELECT i.* FROM items i WHERE EXISTS (SELECT 1 FROM item_tag it WHERE it.item_id = i.id AND it.tag_id = ?2) \
         AND i.pinned = 1 AND ",
        scope!(),
        by_order!()
    );
    const ALL: &str = concat!(
        "SELECT i.* FROM items i WHERE EXISTS (SELECT 1 FROM item_tag it WHERE it.item_id = i.id AND it.tag_id = ?2) AND ",
        scope!(),
        by_order!()
    );
    sqlx::query_as(if pinned_only { PINNED } else { ALL })
        .bind(user_id)
        .bind(tag_id)
        .fetch_all(pool)
        .await
}

/// A tag of an item: its id, slug and title.
#[derive(Clone, Debug, FromRow)]
pub struct ItemTag {
    pub id: i64,
    pub url: String,
    pub title: String,
}

/// The tags of every item visible to the user, keyed by item id, ordered by tag id
/// (what Item::tags() / parents yields).
pub async fn tags_by_item(
    pool: &SqlitePool,
    user_id: i64,
) -> sqlx::Result<HashMap<i64, Vec<ItemTag>>> {
    let rows: Vec<(i64, i64, String, String)> = sqlx::query_as(
        "SELECT DISTINCT it.item_id, i.id, i.url, i.title FROM item_tag it \
         JOIN items x ON x.id = it.item_id \
         JOIN items i ON i.id = it.tag_id \
         WHERE x.deleted_at IS NULL AND (x.user_id = ?1 OR x.user_id = 0) \
         AND i.deleted_at IS NULL AND (i.user_id = ?1 OR i.user_id = 0) \
         ORDER BY it.item_id, i.id",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let mut map: HashMap<i64, Vec<ItemTag>> = HashMap::new();
    for (item, id, url, title) in rows {
        map.entry(item)
            .or_default()
            .push(ItemTag { id, url, title });
    }
    Ok(map)
}
/// Item::getTagClass from the tags of one item.
pub fn tag_class(tags: &[ItemTag]) -> String {
    tags.iter()
        .map(|t| {
            if t.id == DASHBOARD_TAG {
                "0-dash"
            } else {
                t.url.as_str()
            }
        })
        .filter(|url| crate::db::truthy(Some(url)))
        .map(|url| format!("tag-{url}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Item visible to the user (not trashed).
pub async fn find(pool: &SqlitePool, user_id: i64, id: i64) -> sqlx::Result<Option<Item>> {
    sqlx::query_as(concat!(
        "SELECT i.* FROM items i WHERE i.id = ?2 AND ",
        scope!()
    ))
    .bind(user_id)
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// Item visible to the user, trashed or not (`withTrashed`).
pub async fn find_with_trashed(
    pool: &SqlitePool,
    user_id: i64,
    id: i64,
) -> sqlx::Result<Option<Item>> {
    sqlx::query_as("SELECT i.* FROM items i WHERE i.id = ?2 AND (i.user_id = ?1 OR i.user_id = 0)")
        .bind(user_id)
        .bind(id)
        .fetch_optional(pool)
        .await
}

/// Tag with the given slug (`/tag/{slug}`).
pub async fn find_tag_by_slug(
    pool: &SqlitePool,
    user_id: i64,
    slug: &str,
) -> sqlx::Result<Option<Item>> {
    sqlx::query_as(concat!(
        "SELECT i.* FROM items i WHERE i.type = 1 AND i.url = ?2 AND ",
        scope!()
    ))
    .bind(user_id)
    .bind(slug)
    .fetch_optional(pool)
    .await
}

/// `Item::ofType(type)->orderBy('title')`, the items/tags list pages.
pub async fn list_by_type(
    pool: &SqlitePool,
    user_id: i64,
    item_type: i64,
) -> sqlx::Result<Vec<Item>> {
    sqlx::query_as(concat!(
        "SELECT i.* FROM items i WHERE i.type = ?2 AND ",
        scope!(),
        " ORDER BY i.title ASC"
    ))
    .bind(user_id)
    .bind(item_type)
    .fetch_all(pool)
    .await
}

/// `Item::ofType(type)->onlyTrashed()`
pub async fn list_trashed(
    pool: &SqlitePool,
    user_id: i64,
    item_type: i64,
) -> sqlx::Result<Vec<Item>> {
    sqlx::query_as(
        "SELECT i.* FROM items i WHERE i.type = ?2 AND i.deleted_at IS NOT NULL \
         AND (i.user_id = ?1 OR i.user_id = 0)",
    )
    .bind(user_id)
    .bind(item_type)
    .fetch_all(pool)
    .await
}

/// HealthController: live apps (type 0) visible to the user.
pub async fn count_apps(pool: &SqlitePool, user_id: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar(concat!(
        "SELECT COUNT(i.id) FROM items i WHERE i.type = 0 AND ",
        scope!()
    ))
    .bind(user_id)
    .fetch_one(pool)
    .await
}

/// Fields written by create/update forms.
#[derive(Clone, Debug, Default)]
pub struct ItemInput {
    pub title: String,
    pub colour: Option<String>,
    pub icon: Option<String>,
    pub url: String,
    pub description: Option<String>,
    pub pinned: bool,
    pub item_type: i64,
    pub user_id: i64,
    pub class: Option<String>,
    pub appid: Option<String>,
    pub appdescription: Option<String>,
    pub role: Option<String>,
}

/// Inserts an item (Eloquent sets both timestamps, `order` defaults to 0). Returns the id.
pub async fn insert<'e>(db: impl sqlx::SqliteExecutor<'e>, it: &ItemInput) -> sqlx::Result<i64> {
    let res = sqlx::query(
        "INSERT INTO items (title, colour, icon, url, description, pinned, type, user_id, class, appid, \
         appdescription, role, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, datetime('now'), datetime('now'))",
    )
    .bind(&it.title)
    .bind(&it.colour)
    .bind(&it.icon)
    .bind(&it.url)
    .bind(&it.description)
    .bind(it.pinned)
    .bind(it.item_type)
    .bind(it.user_id)
    .bind(&it.class)
    .bind(&it.appid)
    .bind(&it.appdescription)
    .bind(&it.role)
    .execute(db)
    .await?;
    Ok(res.last_insert_rowid())
}

/// Updates the form fields of an item (not `user_id`, as Heimdall excludes it).
pub async fn update<'e>(
    db: impl sqlx::SqliteExecutor<'e>,
    id: i64,
    it: &ItemInput,
) -> sqlx::Result<bool> {
    let written = sqlx::query(
        "UPDATE items SET title = ?, colour = ?, icon = ?, url = ?, description = ?, pinned = ?, type = ?, \
         class = ?, appid = ?, appdescription = ?, role = ?, updated_at = datetime('now') WHERE id = ? AND user_id = ? AND deleted_at IS NULL",
    )
    .bind(&it.title)
    .bind(&it.colour)
    .bind(&it.icon)
    .bind(&it.url)
    .bind(&it.description)
    .bind(it.pinned)
    .bind(it.item_type)
    .bind(&it.class)
    .bind(&it.appid)
    .bind(&it.appdescription)
    .bind(&it.role)
    .bind(id)
    .bind(it.user_id)
    .execute(db)
    .await?;
    Ok(written.rows_affected() != 0)
}

pub async fn set_pinned(pool: &SqlitePool, item: &Item, pinned: bool) -> sqlx::Result<bool> {
    let written = sqlx::query("UPDATE items SET pinned = ?, updated_at = datetime('now') WHERE id = ? AND user_id = ? AND deleted_at IS NULL")
        .bind(pinned)
        .bind(item.id)
        .bind(item.user_id)
        .execute(pool)
        .await?;
    Ok(written.rows_affected() != 0)
}

/// Flips `pinned` in one statement, so concurrent toggles cannot cancel each other out.
pub async fn toggle_pinned(pool: &SqlitePool, item: &Item) -> sqlx::Result<bool> {
    let written = sqlx::query(
        "UPDATE items SET pinned = CASE WHEN pinned THEN 0 ELSE 1 END, updated_at = datetime('now') WHERE id = ? AND user_id = ? AND deleted_at IS NULL",
    )
    .bind(item.id)
    .bind(item.user_id)
    .execute(pool)
    .await?;
    Ok(written.rows_affected() != 0)
}

pub async fn set_order<'e>(
    db: impl sqlx::SqliteExecutor<'e>,
    id: i64,
    owner: i64,
    order: i64,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE items SET \"order\" = ?, updated_at = datetime('now') WHERE id = ? AND user_id = ? AND deleted_at IS NULL")
        .bind(order)
        .bind(id)
        .bind(owner)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn soft_delete(pool: &SqlitePool, item: &Item) -> sqlx::Result<bool> {
    let written = sqlx::query(
        "UPDATE items SET deleted_at = datetime('now'), updated_at = datetime('now') WHERE id = ? AND user_id = ? AND deleted_at IS NULL",
    )
    .bind(item.id)
    .bind(item.user_id)
    .execute(pool)
    .await?;
    Ok(written.rows_affected() != 0)
}

pub async fn restore(pool: &SqlitePool, item: &Item) -> sqlx::Result<bool> {
    let written = sqlx::query("UPDATE items SET deleted_at = NULL, updated_at = datetime('now') WHERE id = ? AND user_id = ? AND deleted_at IS NOT NULL")
        .bind(item.id)
        .bind(item.user_id)
        .execute(pool)
        .await?;
    Ok(written.rows_affected() != 0)
}

/// Permanent delete of a trashed row; item_tag rows go with it (ON DELETE CASCADE).
/// False when the row is not (or no longer) in the trash.
pub async fn force_delete(pool: &SqlitePool, item: &Item) -> sqlx::Result<bool> {
    let res =
        sqlx::query("DELETE FROM items WHERE id = ? AND user_id = ? AND deleted_at IS NOT NULL")
            .bind(item.id)
            .bind(item.user_id)
            .execute(pool)
            .await?;
    Ok(res.rows_affected() > 0)
}

/// Tag ids of an item (item_tag).
pub async fn tag_ids(pool: &SqlitePool, item_id: i64) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar("SELECT tag_id FROM item_tag WHERE item_id = ? ORDER BY tag_id")
        .bind(item_id)
        .fetch_all(pool)
        .await
}

/// `parents()->sync($tags)`: replaces the item's tags (run it inside the caller's transaction).
pub async fn set_tags(
    conn: &mut SqliteConnection,
    item_id: i64,
    tag_ids: &[i64],
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM item_tag WHERE item_id = ?")
        .bind(item_id)
        .execute(&mut *conn)
        .await?;
    for tag in tag_ids {
        sqlx::query(
            "INSERT INTO item_tag (item_id, tag_id, created_at, updated_at) VALUES (?, ?, datetime('now'), datetime('now'))",
        )
        .bind(item_id)
        .bind(tag)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// First tag with this exact title (ItemRestController::resolveTags).
pub async fn find_tag_by_title<'e>(
    db: impl sqlx::SqliteExecutor<'e>,
    user_id: i64,
    title: &str,
) -> sqlx::Result<Option<Item>> {
    sqlx::query_as(concat!(
        "SELECT i.* FROM items i WHERE i.type = 1 AND i.title = ?2 AND ",
        scope!(),
        " ORDER BY i.id LIMIT 1"
    ))
    .bind(user_id)
    .bind(title)
    .fetch_optional(db)
    .await
}

/// `children()->attach($item)`: adds one item_tag row for a live item of its owner, if the pair
/// is not already attached. True when the live item is attached afterwards.
pub async fn attach(pool: &SqlitePool, tag_id: i64, item: &Item) -> sqlx::Result<bool> {
    sqlx::query(
        "INSERT INTO item_tag (item_id, tag_id, created_at, updated_at) \
         SELECT id, ?1, datetime('now'), datetime('now') FROM items \
         WHERE id = ?2 AND user_id = ?3 AND deleted_at IS NULL \
         AND NOT EXISTS (SELECT 1 FROM item_tag WHERE item_id = ?2 AND tag_id = ?1)",
    )
    .bind(tag_id)
    .bind(item.id)
    .bind(item.user_id)
    .execute(pool)
    .await?;
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM item_tag JOIN items ON items.id = item_tag.item_id \
         WHERE item_tag.item_id = ?1 AND item_tag.tag_id = ?2 AND items.user_id = ?3 \
         AND items.deleted_at IS NULL)",
    )
    .bind(item.id)
    .bind(tag_id)
    .bind(item.user_id)
    .fetch_one(pool)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_classes() {
        let tag = |id, url: &str| ItemTag {
            id,
            url: url.into(),
            title: String::new(),
        };
        let tags = vec![tag(0, ""), tag(3, "media"), tag(4, "0")];
        assert_eq!(tag_class(&tags), "tag-0-dash tag-media");
        assert_eq!(tag_class(&[]), "");
    }

    #[test]
    fn active_urls() {
        for u in [
            "javascript:alert(1)",
            " JavaScript:x",
            "java\tscript:x",
            "data:text/html,x",
            "vbscript:x",
        ] {
            assert!(is_active_url(u), "{u}");
        }
        for u in [
            "https://a.test",
            "/relative",
            "a.test/javascript:",
            "javascript",
            "mailto:a@b",
        ] {
            assert!(!is_active_url(u), "{u}");
        }
    }

    #[test]
    fn php_truthiness() {
        assert!(php_bool(&serde_json::json!(true)));
        assert!(php_bool(&serde_json::json!("1")));
        assert!(!php_bool(&serde_json::json!("0")));
        assert!(!php_bool(&serde_json::json!(0)));
    }
}
