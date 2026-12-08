//! GET /titlecolour and anything else not owned by another module.

use std::collections::HashMap;

use axum::Router;
use axum::extract::Query;
use axum::response::Html;
use axum::routing::get;

use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/titlecolour", get(titlecolour))
}

/// `title_color($color)` as text, or nothing for a missing or PHP-falsy colour.
async fn titlecolour(Query(q): Query<HashMap<String, String>>) -> Html<&'static str> {
    Html(match q.get("color").map(String::as_str) {
        None | Some("") | Some("0") => "",
        Some(c) => crate::view::title_color(Some(c)),
    })
}
