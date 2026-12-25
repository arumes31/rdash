//! Request forms, uploaded images (ADR-008) and the SSRF-guarded fetch Heimdall's
//! SafeUrlFetcher does.
//!
//! Images are accepted by content, never by client file name or MIME type, stored
//! under `<config>/www/<dir>/<40 random chars>.<ext>` and recorded as `<dir>/<name>`
//! exactly like Laravel's `$file->store('<dir>', 'public')`.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use axum::body::Bytes;
use axum::http::{HeaderMap, header};
use reqwest::{StatusCode, Url};
use serde_json::{Map, Value};

use crate::config::Config;

/// Largest image accepted (upload or icon download).
pub const MAX_IMAGE: usize = 10 * 1024 * 1024;
/// Request body limit for routes that take uploads (image plus form fields).
pub const MAX_BODY: usize = MAX_IMAGE + 1024 * 1024;
/// Largest body without files: parsed into fields it can take 40 times its size in memory.
pub const MAX_FIELDS: usize = 1024 * 1024;

// ---------------------------------------------------------------------------
// Request input: Laravel's `$request->all()` for urlencoded, multipart and JSON
// bodies, after TrimStrings and ConvertEmptyStringsToNull.
// ---------------------------------------------------------------------------

pub enum Upload {
    Data(Bytes),
    TooBig,
}

#[derive(Default)]
pub struct Input {
    pub map: Map<String, Value>,
    /// Uploaded files by field name (only those with content, Laravel's `hasFile`).
    pub files: HashMap<String, Upload>,
}

impl Input {
    /// `$request->input($key)` as a string (null, arrays and false give None).
    pub fn s(&self, key: &str) -> Option<String> {
        match self.map.get(key)? {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(true) => Some("1".into()),
            _ => None,
        }
    }

    /// A string field as normalized (trimmed, empty is None).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.map.get(key)?.as_str()
    }

    pub fn has(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }

    pub fn file(&self, name: &str) -> Option<&Upload> {
        self.files.get(name)
    }
}

/// Top-level fields Laravel's TrimStrings leaves alone.
const UNTRIMMED: &[&str] = &["password", "password_confirmation", "current_password"];

/// Lowercased media type from `Content-Type` (without parameters such as `; charset=...`).
pub fn media_type(headers: &HeaderMap) -> String {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|ct| ct.split(';').next())
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default()
}

/// The largest body the request may have: only an upload that can be read as one may be large.
pub fn body_limit(headers: &HeaderMap) -> usize {
    let upload = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| multer::parse_boundary(ct).is_ok());
    if upload { MAX_BODY } else { MAX_FIELDS }
}

/// Reads only `_method` and `_token` for session middleware, skipping multipart file payloads.
pub async fn read_form_controls(
    headers: &HeaderMap,
    body: &[u8],
) -> (Option<String>, Option<String>) {
    let ct_raw = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let mt = media_type(headers);
    let mut method = None;
    let mut token = None;
    let mut record = |k: &str, v: String| {
        let t = v.trim();
        let val = (!t.is_empty()).then(|| t.to_string());
        match k {
            "_method" => method = val,
            "_token" => token = val,
            _ => {}
        }
    };
    if mt == "application/json" {
        if let Ok(Value::Object(m)) = serde_json::from_slice(body) {
            for k in ["_method", "_token"] {
                if let Some(v) = m.get(k).and_then(Value::as_str) {
                    record(k, v.to_string());
                }
            }
        }
    } else if mt == "multipart/form-data" {
        if let Ok(boundary) = multer::parse_boundary(ct_raw) {
            let mut mp = multer::Multipart::with_reader(body, boundary);
            while let Ok(Some(field)) = mp.next_field().await {
                if field.file_name().is_some() {
                    continue;
                }
                let name = field.name().unwrap_or("").to_string();
                if matches!(name.as_str(), "_method" | "_token")
                    && let Ok(text) = field.text().await
                {
                    record(&name, text);
                }
            }
        }
    } else {
        for (k, v) in
            serde_urlencoded::from_bytes::<Vec<(String, String)>>(body).unwrap_or_default()
        {
            if matches!(k.as_str(), "_method" | "_token") {
                record(&k, v);
            }
        }
    }
    (method, token)
}

pub async fn read_input(headers: &HeaderMap, body: &[u8]) -> Input {
    let ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let mt = media_type(headers);
    let mut input = Input::default();
    if mt == "application/json" {
        if let Ok(Value::Object(m)) = serde_json::from_slice(body) {
            input.map = m;
        }
    } else if mt == "multipart/form-data"
        && let Ok(boundary) = multer::parse_boundary(ct)
    {
        let mut mp = multer::Multipart::with_reader(body, boundary);
        while let Ok(Some(field)) = mp.next_field().await {
            let name = field.name().unwrap_or("").to_string();
            if field.file_name().is_some() {
                let Ok(data) = field.bytes().await else {
                    continue;
                };
                // An empty file input is "no file" (hasFile() is false).
                if !data.is_empty() {
                    let upload = if data.len() > MAX_IMAGE {
                        Upload::TooBig
                    } else {
                        Upload::Data(data)
                    };
                    input.files.insert(name, upload);
                }
            } else if let Ok(text) = field.text().await {
                insert_php(&mut input.map, &name, Value::String(text));
            }
        }
    } else {
        let pairs: Vec<(String, String)> = serde_urlencoded::from_bytes(body).unwrap_or_default();
        for (k, v) in pairs {
            insert_php(&mut input.map, &k, Value::String(v));
        }
    }
    for (k, v) in input.map.iter_mut() {
        match v {
            Value::String(s) if UNTRIMMED.contains(&k.as_str()) => {
                if s.is_empty() {
                    *v = Value::Null;
                }
            }
            _ => normalize(v),
        }
    }
    input
}

/// PHP's default `max_input_nesting_level`.
const MAX_NESTING: usize = 64;

/// PHP's `a[b][]=v` form key parsing into nested arrays/objects (last value wins).
fn insert_php(map: &mut Map<String, Value>, key: &str, val: Value) {
    let (base, mut rest) = match key.find('[') {
        Some(i) if i > 0 && key.ends_with(']') => (&key[..i], &key[i..]),
        _ => (key, ""),
    };
    let mut path = Vec::new();
    while let Some(s) = rest.strip_prefix('[') {
        let Some(end) = s.find(']') else { break };
        path.push(&s[..end]);
        rest = &s[end + 1..];
    }
    // PHP drops variables nested deeper than max_input_nesting_level (64); so does this,
    // which also bounds set_path's recursion.
    if path.len() > MAX_NESTING {
        return;
    }
    set_path(
        map.entry(base.to_string()).or_insert(Value::Null),
        &path,
        val,
    );
}

fn set_path(slot: &mut Value, path: &[&str], val: Value) {
    let Some((first, rest)) = path.split_first() else {
        *slot = val;
        return;
    };
    if first.is_empty() {
        if !slot.is_array() {
            *slot = Value::Array(Vec::new());
        }
        if let Value::Array(a) = slot {
            a.push(Value::Null);
            if let Some(last) = a.last_mut() {
                set_path(last, rest, val);
            }
        }
    } else {
        if !slot.is_object() {
            *slot = Value::Object(Map::new());
        }
        if let Value::Object(o) = slot {
            set_path(o.entry(first.to_string()).or_insert(Value::Null), rest, val);
        }
    }
}

/// TrimStrings + ConvertEmptyStringsToNull, recursively.
fn normalize(v: &mut Value) {
    match v {
        Value::String(s) => {
            let t = s.trim();
            *v = if t.is_empty() {
                Value::Null
            } else {
                Value::String(t.to_string())
            };
        }
        Value::Array(a) => a.iter_mut().for_each(normalize),
        Value::Object(o) => o.values_mut().for_each(normalize),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Images and outbound fetches
// ---------------------------------------------------------------------------

/// The extension (Laravel's `guessExtension()`) of an accepted image, by content.
pub fn sniff_image(data: &[u8], allow_svg: bool) -> Option<&'static str> {
    let ext = match data {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => "png",
        [0xff, 0xd8, 0xff, ..] => "jpg",
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => "gif",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "webp",
        [0, 0, 1, 0, n, _, ..] if *n > 0 => "ico",
        // BITMAPFILEHEADER: "BM", file size, two reserved u16 (zero), pixel offset.
        [b'B', b'M', _, _, _, _, 0, 0, 0, 0, ..] if data.len() >= 26 => "bmp",
        _ if allow_svg && is_svg(data) => "svg",
        _ => return None,
    };
    Some(ext)
}

/// An SVG document without script. Heimdall sanitizes SVGs and refuses ones that still
/// contain `<script`; rdash refuses any with script or event handlers instead, and
/// `/storage` is served sandboxed besides.
fn is_svg(data: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(data) else {
        return false;
    };
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let lower = text.to_ascii_lowercase();
    let starts_ok = ["<?xml", "<svg", "<!--", "<!doctype svg"]
        .iter()
        .any(|p| lower.starts_with(p));
    let has_svg = lower.contains("<svg");
    let active = lower.contains("<script")
        || lower.contains("javascript:")
        || lower.contains("vbscript:")
        || lower.contains("data:text/html")
        || lower.contains("<!entity")
        || lower.contains("<foreignobject")
        || lower.contains("<iframe")
        || lower.contains("<object")
        || lower.contains("<embed")
        || has_event_handler(&lower);
    starts_ok && has_svg && !active
}

/// An `on<letters>=` attribute after whitespace, `/` or a quote (`<svg/onload=...>`).
fn has_event_handler(lower: &str) -> bool {
    let b = lower.as_bytes();
    (1..b.len().saturating_sub(2)).any(|i| {
        (b[i - 1].is_ascii_whitespace() || matches!(b[i - 1], b'/' | b'"' | b'\''))
            && b[i] == b'o'
            && b[i + 1] == b'n'
            && {
                let rest = &b[i + 2..];
                let n = rest.iter().take_while(|c| c.is_ascii_alphabetic()).count();
                n > 0
                    && rest[n..]
                        .iter()
                        .find(|c| !c.is_ascii_whitespace())
                        .is_some_and(|c| *c == b'=')
            }
    })
}

/// Stores image bytes under `<www>/<dir>/` and returns the DB value `<dir>/<name>.<ext>`.
pub async fn store_image(
    config: &Config,
    dir: &str,
    data: &[u8],
    ext: &str,
) -> std::io::Result<String> {
    let folder = config.www_dir().join(dir);
    tokio::fs::create_dir_all(&folder).await?;
    let name = format!("{}.{ext}", crate::auth::random_token());
    tokio::fs::write(folder.join(&name), data).await?;
    Ok(format!("{dir}/{name}"))
}

/// Removes an upload recorded as `<dir>/<name>` (only directly inside the upload folders).
pub async fn remove_stored(config: &Config, rel: &str) {
    let ok = matches!(rel.split_once('/'), Some((dir, name))
        if ["icons", "backgrounds", "avatars"].contains(&dir)
            && !name.is_empty()
            && !name.contains(['/', '\\'])
            && name != ".."
            && name != ".");
    if ok
        && let Err(e) = tokio::fs::remove_file(config.www_dir().join(rel)).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("removing {rel}: {e}");
    }
}

/// An edit form posts the icon it was opened with. When that file is gone (an older copy of the
/// form, saved again after the icon was replaced), the item keeps the icon it has now: otherwise it
/// would point at the missing file and the save would remove the current one. On create (no
/// `existing`), only an existing plain `icons/<name>` file is accepted.
pub async fn keep_icon_if_missing(
    config: &Config,
    icon: &mut Option<String>,
    existing: Option<&crate::db::items::Item>,
) {
    let stored = existing.and_then(|i| i.icon.as_deref());
    // Only a plain `icons/<name>` is looked up: a posted path never probes other files.
    let mut keep = true;
    if let Some(posted) = icon.as_deref()
        && Some(posted) != stored
    {
        let key = posted.replace("supportedapps", "icons");
        let plain = matches!(key.split_once('/'), Some(("icons", name))
            if !name.is_empty() && !name.contains(['/', '\\']) && name != ".." && name != ".");
        keep = plain
            && tokio::fs::metadata(config.www_dir().join(key))
                .await
                .is_ok_and(|m| m.is_file());
    }
    if !keep {
        *icon = stored.map(str::to_string);
    }
}

/// Removes an upload that a save just replaced, unless something still references it. Call it
/// after the new value is stored; a failure is only logged, the save itself has worked.
pub async fn remove_replaced(state: &crate::state::AppState, old: Option<&str>, new: Option<&str>) {
    let Some(old) = old.filter(|o| {
        !o.is_empty() && Some(*o) != new && !crate::enhanced::applist::is_builtin_icon(o)
    }) else {
        return;
    };
    match crate::db::upload_in_use(&state.db, old).await {
        Ok(false) => remove_stored(&state.config, old).await,
        Ok(true) => {}
        Err(e) => tracing::warn!("checking replaced upload {old}: {e}"),
    }
}

/// Why a guarded fetch was refused (Heimdall's BlockedUrlException).
#[derive(Debug)]
pub struct Blocked(pub &'static str);

/// `ALLOW_INTERNAL_REQUESTS=true` turns the private-address check off, as in Heimdall.
fn allow_internal() -> bool {
    std::env::var("ALLOW_INTERNAL_REQUESTS")
        .is_ok_and(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on"))
}

/// Neither private nor reserved (PHP's FILTER_FLAG_NO_PRIV_RANGE | NO_RES_RANGE, roughly).
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || o[0] == 0
                || o[0] >= 240
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 192 && o[1] == 88 && o[2] == 99)
                || (o[0] == 198 && (o[1] & 0xfe) == 18))
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(v4));
            }
            let s = v6.segments();
            let v4 = |hi: u16, lo: u16| IpAddr::V4(((u32::from(hi) << 16) | u32::from(lo)).into());
            // Forms that carry an IPv4 address: judge the embedded one. NAT64 (64:ff9b::/96),
            // 6to4 (2002::/16) and the deprecated IPv4-compatible ::a.b.c.d.
            let compat = s[..6] == [0; 6] && !v6.is_loopback() && !v6.is_unspecified();
            if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] || compat {
                return is_public_ip(v4(s[6], s[7]));
            }
            if s[0] == 0x2002 {
                return is_public_ip(v4(s[1], s[2]));
            }
            // Local-use NAT64 (64:ff9b:1::/48) and Teredo (2001::/32) can reach private hosts too.
            if (s[0] == 0x64 && s[1] == 0xff9b && s[2] == 1) || (s[0] == 0x2001 && s[1] == 0) {
                return false;
            }
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || (s[0] & 0xffc0) == 0xfec0
                || (s[0] == 0x0100 && s[1] == 0 && s[2] == 0 && s[3] == 0)
                || (s[0] == 0x2001 && s[1] == 0x0db8)
                || (s[0] == 0x2001 && s[1] == 0x0002 && s[2] == 0)
                || (s[0] == 0x2001 && (s[1] & 0xfff0) == 0x0010)
                || (s[0] == 0x2001 && (s[1] & 0xfff0) == 0x0020))
        }
    }
}

enum Pin {
    Internal,
    Literal,
    Resolved(Vec<SocketAddr>),
}

/// Checks scheme and host and resolves it; returns the validated addresses to pin.
async fn assert_allowed(url: &Url) -> Result<Pin, Blocked> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Blocked("Only http and https URLs can be fetched."));
    }
    let host = url
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or(Blocked("URL has no host."))?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let port = url.port_or_known_default().unwrap_or(80);
    if allow_internal() {
        return Ok(Pin::Internal);
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if !is_public_ip(ip) {
            tracing::warn!(host, "blocked access to a private or reserved address");
            return Err(Blocked("Access to private or reserved IPs is not allowed."));
        }
        return Ok(Pin::Literal);
    }
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .map(Iterator::collect)
        .unwrap_or_default();
    if addrs.is_empty() {
        return Err(Blocked("Host could not be resolved."));
    }
    if addrs.iter().any(|a| !is_public_ip(a.ip())) {
        tracing::warn!(host, "blocked access to a private or reserved address");
        return Err(Blocked("Access to private or reserved IPs is not allowed."));
    }
    Ok(Pin::Resolved(addrs))
}

/// A fetched response: status and (size-capped) body.
pub struct Fetched {
    pub status: StatusCode,
    pub body: Vec<u8>,
}

/// GET `url` following up to 5 redirects, checking every hop and pinning the
/// connection to the checked address. `Ok(None)` is a transport failure.
pub async fn safe_fetch(url: &str, max_body: usize) -> Result<Option<Fetched>, Blocked> {
    let mut current = Url::parse(url).map_err(|_| Blocked("URL could not be parsed."))?;
    for _ in 0..=5 {
        let pin = assert_allowed(&current).await?;
        let mut builder = reqwest::Client::builder()
            .user_agent(concat!("rdash/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15));
        // A proxy would resolve the host itself and bypass the checked address, so
        // guarded fetches go direct; ALLOW_INTERNAL_REQUESTS=true keeps HTTP(S)_PROXY
        // and accepts self-signed LAN certificates.
        builder = match pin {
            Pin::Internal => builder.tls_danger_accept_invalid_certs(true),
            Pin::Literal => builder.no_proxy(),
            Pin::Resolved(addrs) => match current.host_str() {
                Some(host) => builder.resolve_to_addrs(host, &addrs).no_proxy(),
                None => builder.no_proxy(),
            },
        };
        let Ok(client) = builder.build() else {
            return Ok(None);
        };
        let res = match client.get(current.clone()).send().await {
            Ok(r) => r,
            Err(_) => {
                // Host only: the path and query can carry credentials, and so can the error text.
                tracing::warn!(
                    host = current.host_str().unwrap_or(""),
                    "outbound request failed"
                );
                return Ok(None);
            }
        };
        let status = res.status();
        if matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308)
            && let Some(next) = res
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|l| l.to_str().ok())
                .filter(|l| !l.is_empty())
                .and_then(|l| current.join(l).ok())
        {
            current = next;
            continue;
        }
        return Ok(read_capped(res, max_body)
            .await
            .map(|body| Fetched { status, body }));
    }
    Err(Blocked("Too many redirects."))
}

/// The response body, or None when it fails or grows past `max` bytes.
pub async fn read_capped(mut res: reqwest::Response, max: usize) -> Option<Vec<u8>> {
    if res.content_length().is_some_and(|n| n > max as u64) {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.ok()? {
        if body.len() + chunk.len() > max {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn php_form_keys_nesting_is_capped() {
        let mut m = Map::new();
        let deep = format!("a{}", "[x]".repeat(100_000));
        insert_php(&mut m, &deep, "1".into());
        assert!(m.is_empty());
        insert_php(
            &mut m,
            &format!("a{}", "[x]".repeat(MAX_NESTING)),
            "1".into(),
        );
        assert!(m.contains_key("a"));
    }

    #[test]
    fn sniffs_bmp() {
        let mut bmp = b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0".to_vec();
        bmp.resize(70, 0);
        assert_eq!(sniff_image(&bmp, false), Some("bmp"));
        assert_eq!(sniff_image(b"BMnot an image", false), None);
    }

    #[test]
    fn php_form_keys() {
        let mut m = Map::new();
        insert_php(&mut m, "config[enabled]", "0".into());
        insert_php(&mut m, "config[apikey]", "k".into());
        insert_php(&mut m, "config[enabled]", "1".into());
        insert_php(&mut m, "tags[]", "0".into());
        insert_php(&mut m, "tags[]", "3".into());
        insert_php(&mut m, "title", "x".into());
        assert_eq!(
            Value::Object(m).to_string(),
            r#"{"config":{"enabled":"1","apikey":"k"},"tags":["0","3"],"title":"x"}"#
        );
    }

    #[tokio::test]
    async fn input_trims_all_but_passwords() {
        let mut h = HeaderMap::new();
        h.insert(
            header::CONTENT_TYPE,
            "application/x-www-form-urlencoded".parse().unwrap(),
        );
        let i = read_input(
            &h,
            b"username=+bob+&password=+pw+&email=&password_confirmation=",
        )
        .await;
        assert_eq!(i.get("username"), Some("bob"));
        assert_eq!(i.get("password"), Some(" pw "));
        assert_eq!(i.get("email"), None);
        assert_eq!(i.get("password_confirmation"), None);
    }

    #[test]
    fn media_type_and_form_controls() {
        let mut h = HeaderMap::new();
        h.insert(
            header::CONTENT_TYPE,
            "APPLICATION/JSON; charset=UTF-8".parse().unwrap(),
        );
        assert_eq!(media_type(&h), "application/json");
    }

    #[tokio::test]
    async fn form_controls_skip_multipart_files() {
        let mut h = HeaderMap::new();
        h.insert(
            header::CONTENT_TYPE,
            "MULTIPART/FORM-DATA; boundary=B".parse().unwrap(),
        );
        let body = b"--B\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.png\"\r\n\r\nnot-parsed\r\n\
                     --B\r\nContent-Disposition: form-data; name=\"_method\"\r\n\r\npatch\r\n\
                     --B\r\nContent-Disposition: form-data; name=\"_token\"\r\n\r\nabc123\r\n--B--\r\n";
        assert_eq!(
            read_form_controls(&h, body).await,
            (Some("patch".into()), Some("abc123".into()))
        );
    }

    #[test]
    fn sniffs_images_by_content() {
        assert_eq!(sniff_image(b"\x89PNG\r\n\x1a\n....", false), Some("png"));
        assert_eq!(sniff_image(b"\xff\xd8\xff\xe0", false), Some("jpg"));
        assert_eq!(sniff_image(b"GIF89a..", false), Some("gif"));
        assert_eq!(sniff_image(b"RIFF\0\0\0\0WEBPVP8 ", false), Some("webp"));
        assert_eq!(sniff_image(b"\0\0\x01\0\x01\0", false), Some("ico"));
        assert_eq!(sniff_image(b"<?php echo 1;", true), None);
        assert_eq!(sniff_image(b"<html><svg></svg>", true), None);
        let svg = b"<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>";
        assert_eq!(sniff_image(svg, true), Some("svg"));
        assert_eq!(sniff_image(svg, false), None);
        for bad in [
            &b"<svg><script>alert(1)</script></svg>"[..],
            b"<svg onload =\"x()\"></svg>",
            b"<svg/onload=x()></svg>",
            b"<svg x=\"\"onload=x()></svg>",
            b"<svg><a href=\"javascript:x\"/></svg>",
            b"<svg><a href=\"vbscript:x\"/></svg>",
            b"<svg><a href=\"data:text/html,x\"/></svg>",
            b"<!DOCTYPE svg [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><svg/>",
            b"<svg><iframe src=\"x\"/></svg>",
            b"<svg><object data=\"x\"/></svg>",
            b"<svg><embed src=\"x\"/></svg>",
        ] {
            assert_eq!(
                sniff_image(bad, true),
                None,
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
        assert_eq!(
            sniff_image(b"<svg><text>on=1</text></svg>", true),
            Some("svg")
        );
    }

    #[test]
    fn private_addresses_are_not_public() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.0.1",
            "172.16.5.4",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "192.0.0.1",
            "192.88.99.1",
            "198.18.0.1",
            "::1",
            "100::1",
            "fd00::1",
            "fe80::1",
            "fec0::1",
            "2001:2::1",
            "2001:10::1",
            "2001:20::1",
            "::ffff:127.0.0.1",
            "64:ff9b::10.0.0.1",
            "64:ff9b::7f00:1",
            "64:ff9b:1::1",
            "2002:c0a8:0101::1",
            "::192.168.1.1",
            "2001::1",
        ] {
            assert!(!is_public_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "1.1.1.1",
            "8.8.8.8",
            "2606:4700:4700::1111",
            "64:ff9b::808:808",
            "2002:0808:0808::1",
        ] {
            assert!(is_public_ip(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn refuses_other_schemes_and_private_hosts() {
        assert!(safe_fetch("file:///etc/passwd", 10).await.is_err());
        assert!(safe_fetch("http://127.0.0.1:1/", 10).await.is_err());
        assert!(safe_fetch("http://[::1]/", 10).await.is_err());
    }
}
