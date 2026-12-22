//! Heimdall's compiled frontend (`assets/public`, embedded) and the uploads under `/storage`.

use std::collections::HashMap;
use std::path::{Component, Path};
use std::sync::LazyLock;

use axum::Router;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use rust_embed::Embed;

use crate::state::AppState;

#[derive(Embed)]
#[folder = "assets/public/"]
struct Public;

/// Upload folders under `<config>/www` that `/storage/*` may serve.
const STORAGE_DIRS: &[&str] = &["icons", "backgrounds", "avatars"];

static VITE: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let file = Public::get("build/manifest.json").expect("vite manifest");
    let manifest: HashMap<String, serde_json::Value> =
        serde_json::from_slice(&file.data).expect("valid vite manifest");
    manifest
        .into_iter()
        .filter_map(|(k, v)| Some((k, format!("build/{}", v.get("file")?.as_str()?))))
        .collect()
});

/// Built file for a Vite entry (what `@vite('<entry>')` links), relative to `/`.
pub fn vite(entry: &str) -> String {
    VITE.get(entry).cloned().unwrap_or_default()
}

/// `/<path>?v=<content hash>` of an embedded file: a changed file is a new URL, so a browser never
/// pairs a new page with a script or style it cached before an upgrade.
pub fn versioned(path: &str) -> String {
    let v: String = Public::get(path)
        .map(|f| {
            f.metadata.sha256_hash()[..4]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        })
        .unwrap_or_default();
    format!("/{path}?v={v}")
}

/// Exact routes for top-level files, wildcards for the asset folders, and `/storage`.
/// Kept out of the session layer so asset requests do not touch the session.
pub fn routes() -> Router<AppState> {
    let mut router = Router::new().route("/storage/{*path}", get(storage));
    let mut dirs = std::collections::BTreeSet::new();
    for name in Public::iter() {
        match name.split_once('/') {
            Some((dir, _)) => {
                dirs.insert(dir.to_string());
            }
            None => router = router.route(&format!("/{name}"), get(embedded)),
        }
    }
    for dir in dirs {
        router = router.route(&format!("/{dir}/{{*path}}"), get(embedded));
    }
    router
}

async fn embedded(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let Some(file) = Public::get(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // Vite output names carry a content hash, everything else may change on upgrade. rdash's own
    // launcher files change together with the page that loads them: always revalidated.
    let cache = if path.starts_with("build/assets/") {
        "public, max-age=31536000, immutable"
    } else if path.starts_with("launcher/") {
        "no-cache"
    } else {
        "public, max-age=86400"
    };
    (
        [
            (header::CONTENT_TYPE, mime(path)),
            (header::CACHE_CONTROL, HeaderValue::from_static(cache)),
        ],
        file.data,
    )
        .into_response()
}

fn mime(path: &str) -> HeaderValue {
    let m = mime_guess::from_path(path).first_or_octet_stream();
    HeaderValue::from_str(m.as_ref())
        .unwrap_or(HeaderValue::from_static("application/octet-stream"))
}

/// `/storage/<icons|backgrounds|avatars>/<file>` from `<config>/www`. Sandboxed so an
/// uploaded SVG or HTML file cannot run script in the dashboard's origin.
async fn storage(State(state): State<AppState>, UrlPath(path): UrlPath<String>) -> Response {
    let not_found = || StatusCode::NOT_FOUND.into_response();
    let rel = Path::new(&path);
    let mut comps = rel.components();
    let safe = !path.contains('\\')
        && !path.contains('\0')
        && rel.components().all(|c| matches!(c, Component::Normal(_)));
    let Some(Component::Normal(dir)) = comps.next() else {
        return not_found();
    };
    let dir_ok = STORAGE_DIRS.iter().any(|s| dir == *s);
    if !safe || !dir_ok {
        return not_found();
    }
    let www = state.config.www_dir();
    let (Ok(dir_root), Ok(full)) = (
        tokio::fs::canonicalize(www.join(dir)).await,
        tokio::fs::canonicalize(www.join(rel)).await,
    ) else {
        return not_found();
    };
    // Also refuses symlinks that lead out of the upload folder.
    if !full.starts_with(&dir_root) || !tokio::fs::metadata(&full).await.is_ok_and(|m| m.is_file())
    {
        return not_found();
    }
    match tokio::fs::read(&full).await {
        Ok(data) => (
            [
                (header::CONTENT_TYPE, mime(&path)),
                (
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("public, max-age=86400"),
                ),
                (
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static("sandbox"),
                ),
                (
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                ),
            ],
            data,
        )
            .into_response(),
        Err(_) => not_found(),
    }
}
