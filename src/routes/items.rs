//! Wave 2: owns items CRUD (`Route::resource('items')`: GET /items, GET /items/create, POST /items, GET /items/{id}, GET /items/{id}/edit, PATCH|PUT /items/{id}, DELETE /items/{id}), GET /items/pin/{id}, /items/unpin/{id}, /items/restore/{id}, /items/pintoggle/{id}/{ajax?}/{tag?}, POST /order, GET /items/websitelookup/{url} (throttle 10/min), GET /search, /search/items, /search/autocomplete, `Route::resource('api/item')`, GET /import, GET /check_app_list.

use axum::Router;

use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
}
