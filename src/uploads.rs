//! Uploaded images (ADR-008) and the SSRF-guarded fetch Heimdall's SafeUrlFetcher does.
//!
//! Images are accepted by content, never by client file name or MIME type, stored
//! under `<config>/www/<dir>/<40 random chars>.<ext>` and recorded as `<dir>/<name>`
//! exactly like Laravel's `$file->store('<dir>', 'public')`.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use reqwest::{StatusCode, Url};

use crate::config::Config;

/// Largest image accepted (upload or icon download).
pub const MAX_IMAGE: usize = 10 * 1024 * 1024;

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
        || lower.contains("<foreignobject")
        || has_event_handler(&lower);
    starts_ok && has_svg && !active
}

/// ` on<letters>=` attribute anywhere in the markup.
fn has_event_handler(lower: &str) -> bool {
    let b = lower.as_bytes();
    (1..b.len().saturating_sub(2)).any(|i| {
        b[i - 1].is_ascii_whitespace() && b[i] == b'o' && b[i + 1] == b'n' && {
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

/// 40 random alphanumeric characters (Laravel's `Str::random(40)` file names).
pub(crate) fn random_name() -> String {
    (0..40)
        .map(|_| {
            let c = rand::random_range(0..62u8);
            (match c {
                0..=9 => b'0' + c,
                10..=35 => b'a' + c - 10,
                _ => b'A' + c - 36,
            }) as char
        })
        .collect()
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
    let name = format!("{}.{ext}", random_name());
    tokio::fs::write(folder.join(&name), data).await?;
    Ok(format!("{dir}/{name}"))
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
                || (o[0] == 100 && (o[1] & 0xc0) == 64))
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(v4));
            }
            let s = v6.segments();
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || s[0] == 0x2001 && s[1] == 0x0db8)
        }
    }
}

/// Checks scheme and host and resolves it; returns the address to pin (None when
/// internal requests are allowed).
async fn assert_allowed(url: &Url) -> Result<Option<SocketAddr>, Blocked> {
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
        return Ok(None);
    }
    let addrs: Vec<SocketAddr> = match host.parse::<IpAddr>() {
        Ok(ip) => vec![SocketAddr::new(ip, port)],
        Err(_) => tokio::net::lookup_host((host, port))
            .await
            .map(Iterator::collect)
            .unwrap_or_default(),
    };
    if addrs.is_empty() {
        return Err(Blocked("Host could not be resolved."));
    }
    if addrs.iter().any(|a| !is_public_ip(a.ip())) {
        tracing::warn!(host, "blocked access to a private or reserved address");
        return Err(Blocked("Access to private or reserved IPs is not allowed."));
    }
    Ok(Some(addrs[0]))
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
            .timeout(Duration::from_secs(15))
            // Heimdall fetches with `verify => false` (self-signed home-lab sites).
            .tls_danger_accept_invalid_certs(true);
        if let (Some(addr), Some(host)) = (pin, current.host_str()) {
            builder = builder.resolve(host, addr);
        }
        let Ok(client) = builder.build() else {
            return Ok(None);
        };
        let mut res = match client.get(current.clone()).send().await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(url = %current, "outbound request failed: {e}");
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
        let mut body = Vec::new();
        while let Ok(Some(chunk)) = res.chunk().await {
            if body.len() + chunk.len() > max_body {
                return Ok(None);
            }
            body.extend_from_slice(&chunk);
        }
        return Ok(Some(Fetched { status, body }));
    }
    Err(Blocked("Too many redirects."))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(
            sniff_image(b"<svg><script>alert(1)</script></svg>", true),
            None
        );
        assert_eq!(sniff_image(b"<svg onload =\"x()\"></svg>", true), None);
        assert_eq!(
            sniff_image(b"<svg><a href=\"javascript:x\"/></svg>", true),
            None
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
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(!is_public_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "8.8.8.8", "2606:4700:4700::1111"] {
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
