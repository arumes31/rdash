//! Wave 2: owns `Route::resource('users')` (GET /users, /users/create, POST /users, GET /users/{id}, /users/{id}/edit, PATCH|PUT /users/{id}, DELETE /users/{id}); admin only via `auth::RequireAdmin`.

use axum::Router;

use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
}
