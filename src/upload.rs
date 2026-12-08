//! Image uploads (ADR-008): content-sniffed images only, random names, size limit;
//! plus a small parser for the urlencoded/multipart forms that carry them.

use std::collections::HashMap;
use std::path::Path;

use axum::body::Bytes;
use axum::http::{HeaderMap, header};

pub use crate::uploads::MAX_IMAGE;
/// Request body limit for routes that take uploads (image plus form fields).
pub const MAX_BODY: usize = MAX_IMAGE + 1024 * 1024;

#[derive(Debug)]
pub enum UploadError {
    NotImage,
    TooBig,
    Io(std::io::Error),
}

impl std::fmt::Display for UploadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UploadError::NotImage => f.write_str("not an image"),
            UploadError::TooBig => f.write_str("file too big"),
            UploadError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for UploadError {}

/// The file extension for an accepted image (png/jpg/gif/webp/svg/ico), by content.
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    crate::uploads::sniff_image(bytes, true)
}

/// Checks size and content, then writes the image under `dir` with a random name
/// (Laravel's 40 character `hashName`) and returns that file name.
pub async fn save_image(dir: &Path, bytes: &[u8]) -> Result<String, UploadError> {
    if bytes.len() > MAX_IMAGE {
        return Err(UploadError::TooBig);
    }
    let ext = sniff(bytes).ok_or(UploadError::NotImage)?;
    let name = format!("{}.{ext}", crate::uploads::random_name());
    tokio::fs::create_dir_all(dir)
        .await
        .map_err(UploadError::Io)?;
    tokio::fs::write(dir.join(&name), bytes)
        .await
        .map_err(UploadError::Io)?;
    Ok(name)
}

/// A submitted form: fields (the last value of a repeated name wins, like PHP) and
/// uploaded files (only those with a file name and content, Laravel's `hasFile`).
#[derive(Default)]
pub struct Form {
    fields: HashMap<String, String>,
    files: HashMap<String, Vec<u8>>,
}

impl Form {
    pub async fn parse(headers: &HeaderMap, body: Bytes) -> Form {
        let ct = headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let mut form = Form::default();
        if let Ok(boundary) = multer::parse_boundary(ct) {
            let mut mp = multer::Multipart::with_reader(&body[..], boundary);
            while let Ok(Some(field)) = mp.next_field().await {
                let name = field.name().unwrap_or("").to_string();
                let is_file = field.file_name().is_some_and(|n| !n.is_empty());
                let Ok(data) = field.bytes().await else { break };
                if is_file {
                    if !data.is_empty() {
                        form.files.insert(name, data.to_vec());
                    }
                } else {
                    form.fields
                        .insert(name, String::from_utf8_lossy(&data).into_owned());
                }
            }
        } else {
            let pairs: Vec<(String, String)> =
                serde_urlencoded::from_bytes(&body).unwrap_or_default();
            form.fields.extend(pairs);
        }
        form
    }

    /// Laravel's input after TrimStrings and ConvertEmptyStringsToNull.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.fields
            .get(name)
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
    }

    /// Untrimmed input (TrimStrings skips password fields); empty is None.
    pub fn raw(&self, name: &str) -> Option<&str> {
        self.fields
            .get(name)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }

    pub fn file(&self, name: &str) -> Option<&[u8]> {
        self.files.get(name).map(Vec::as_slice)
    }
}
