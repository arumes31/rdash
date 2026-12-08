//! Route table. Each wave-2 module owns its own file and returns a `Router<AppState>`.
//!
//! Handlers use `State<AppState>`, `auth::Session`, and one of the user extractors
//! (`CurrentUser`, `RequireUser`, `AllowPublic`, `RequireAdmin`); pages build a
//! `view::Page` and render an askama template with `view::render`.

pub mod dash;
pub mod enhanced;
pub mod items;
pub mod misc;
pub mod settings;
pub mod tags;
pub mod users;

use axum::Router;

use crate::state::AppState;

pub fn router(state: AppState) -> Router {
    Router::new()
        .merge(dash::routes())
        .merge(crate::auth::routes())
        .merge(items::routes())
        .merge(tags::routes())
        .merge(users::routes())
        .merge(settings::routes())
        .merge(enhanced::routes())
        .merge(misc::routes())
        .with_state(state)
}
