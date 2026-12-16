//! The launcher dashboard, drawn in the browser (`assets/public/launcher/launcher.js`) from a JSON island:
//! the pinned apps grouped by their first tag. `RDASH_LAYOUT=tiles` keeps Heimdall's tiles instead.

use std::collections::HashMap;

use serde::Serialize;
use sqlx::SqlitePool;

use crate::db::items::Item;
use crate::view::TileBuilder;

/// Apps without a category tag land here.
const OTHER: &str = "Other";

/// The dashboard is the launcher; `RDASH_LAYOUT=tiles` keeps Heimdall's tiles.
pub fn enabled() -> bool {
    std::env::var("RDASH_LAYOUT").map_or(true, |v| !v.trim().eq_ignore_ascii_case("tiles"))
}

#[derive(Serialize)]
struct App {
    id: i64,
    title: String,
    link: String,
    target: Option<String>,
    icon: String,
    cat: usize,
    /// Enhanced app with live stats (`/get_stats/<id>`).
    live: bool,
}

#[derive(Serialize)]
struct Island<'a> {
    cats: Vec<&'a str>,
    apps: Vec<App>,
}

/// Tag id and title of every tag the user can see, in dashboard order.
pub async fn tags(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Vec<(i64, String)>> {
    sqlx::query_as(
        "SELECT id, title FROM items WHERE type = 1 AND id != 0 AND deleted_at IS NULL \
         AND (user_id = ?1 OR user_id = 0) ORDER BY \"order\", id",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
}

/// The page's JSON island: categories in tag order (only those in use, `Other` last) and the apps.
/// Every `<` is escaped (`<`), so the JSON cannot close or confuse the surrounding `<script>`.
/// `stats`: the visitor may load live stats, so enhanced apps are marked `live`.
pub fn json(apps: &[Item], tiles: &TileBuilder, tags: &[(i64, String)], stats: bool) -> String {
    let order: HashMap<i64, usize> = tags
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (*id, i))
        .collect();
    let cat_of = |item: &Item| {
        tiles
            .tags
            .get(&item.id)
            .into_iter()
            .flatten()
            .filter_map(|t| order.get(&t.id).copied())
            .min()
    };
    let mut used: Vec<Option<usize>> = apps.iter().map(cat_of).collect();
    let mut present: Vec<usize> = used.iter().flatten().copied().collect();
    present.sort_unstable();
    present.dedup();
    let mut cats: Vec<&str> = present.iter().map(|&i| tags[i].1.as_str()).collect();
    let has_other = used.iter().any(Option::is_none);
    if has_other {
        cats.push(OTHER);
    }
    let index = |c: Option<usize>| match c {
        Some(i) => present.iter().position(|&p| p == i).unwrap_or(0),
        None => present.len(),
    };
    let apps = apps
        .iter()
        .zip(used.drain(..))
        .map(|(item, c)| {
            let tile = tiles.tile(item);
            App {
                id: item.id,
                title: tile.title,
                link: tile.link,
                target: tile.target,
                icon: tile.icon_url,
                cat: index(c),
                live: stats && tile.livestats.is_some(),
            }
        })
        .collect();
    serde_json::to_string(&Island { cats, apps })
        .unwrap_or_else(|_| "{\"cats\":[],\"apps\":[]}".into())
        .replace('<', "\\u003C")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, title: &str) -> Item {
        Item {
            id,
            title: title.into(),
            colour: None,
            icon: None,
            url: format!("https://{id}.example"),
            description: None,
            pinned: true,
            order: 0,
            deleted_at: None,
            created_at: None,
            updated_at: None,
            item_type: 0,
            user_id: 1,
            class: None,
            appid: None,
            appdescription: None,
            role: None,
        }
    }

    #[test]
    fn groups_by_first_tag_and_escapes_script_end() {
        let tags = vec![(5, "Media".to_string()), (7, "Security".to_string())];
        let tag = |id, url: &str| crate::db::items::ItemTag {
            id,
            url: url.into(),
            title: String::new(),
        };
        let mut by_item = HashMap::new();
        by_item.insert(1, vec![tag(0, "home"), tag(7, "security")]);
        by_item.insert(2, vec![tag(7, "security"), tag(5, "media")]);
        let tiles = TileBuilder {
            lang: "en",
            window_target: None,
            tags: by_item,
        };
        let apps = [item(1, "Vault</script>"), item(2, "Plex"), item(3, "Loose")];
        let out = json(&apps, &tiles, &tags, true);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["apps"][0]["title"], "Vault</script>");
        assert_eq!(v["cats"], serde_json::json!(["Media", "Security", "Other"]));
        let cats: Vec<i64> = v["apps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["cat"].as_i64().unwrap())
            .collect();
        assert_eq!(cats, [1, 0, 2]);
        assert!(!out.contains('<'));
    }
}
