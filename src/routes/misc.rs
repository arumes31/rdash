//! Wave 2: owns GET /titlecolour and anything else not owned by another module.

use axum::Router;

use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
}
