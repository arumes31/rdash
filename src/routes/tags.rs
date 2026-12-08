//! Wave 2: owns `Route::resource('tags')` (GET /tags, /tags/create, POST /tags, GET /tags/{id}, /tags/{id}/edit, PATCH|PUT /tags/{id}, DELETE /tags/{id}), GET /tag/{slug}, /tag/add/{tag}/{item}, /tag/restore/{id}.

use axum::Router;

use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
}
