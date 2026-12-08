//! Wave 2: owns POST /appload, POST /test_config, GET /get_stats/{id}, GET /single/{appid}, GET /view/{name_view} (enhanced apps, ADR-006/007).

use axum::Router;

use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
}
