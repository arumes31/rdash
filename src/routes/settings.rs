//! Wave 2: owns GET /settings, GET /settings/edit/{id}, PATCH /settings/edit/{id}, GET /settings/clear/{id}.

use axum::Router;

use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
}
