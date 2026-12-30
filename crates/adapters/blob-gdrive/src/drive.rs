//! Drive v3 request pieces and response parsing: URLs, the search query, multipart bodies.

use crate::{APP_PROPERTY, HttpResponse};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub(crate) const API: &str = "https://www.googleapis.com/drive/v3/files";
pub(crate) const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";
pub(crate) const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

/// Everything but RFC 3986 unreserved characters is encoded, so values are safe in a query and
/// in a path segment.
const VALUE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

pub(crate) fn enc(value: &str) -> String {
    utf8_percent_encode(value, VALUE).to_string()
}

pub(crate) fn file_url(id: &str) -> String {
    format!("{API}/{}", enc(id))
}

/// A string literal in a Drive query: backslash and single quote escaped.
fn literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        if c == '\\' || c == '\'' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('\'');
    out
}

/// `files.list` for live files whose [`APP_PROPERTY`] is `tag`, optionally inside `parent`.
pub(crate) fn search_url(tag: &str, parent: Option<&str>) -> String {
    let mut q = format!(
        "appProperties has {{ key={} and value={} }} and trashed=false",
        literal(APP_PROPERTY),
        literal(tag)
    );
    if let Some(p) = parent {
        q.push_str(&format!(" and {} in parents", literal(p)));
    }
    format!(
        "{API}?q={}&fields={}&spaces=drive&pageSize=10",
        enc(&q),
        enc("files(id,parents)")
    )
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A `multipart/related` upload body: JSON metadata, then the media. Returns the content type
/// (with its boundary) and the body.
pub(crate) fn multipart(
    meta: &serde_json::Value,
    mime: &str,
    bytes: &[u8],
    sha256: &str,
) -> (String, Vec<u8>) {
    let mut boundary = format!("nanny_payroll_{}", &sha256[..32]);
    while bytes
        .windows(boundary.len())
        .any(|w| w == boundary.as_bytes())
    {
        boundary.push('x');
    }
    let mut body = Vec::with_capacity(bytes.len() + 512);
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(format!("--{boundary}\r\nContent-Type: {mime}\r\n\r\n").as_bytes());
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/related; boundary={boundary}"), body)
}

/// A malformed or unexpected response.
pub(crate) struct Bad(pub String);

pub(crate) fn ok(resp: HttpResponse) -> Result<HttpResponse, Bad> {
    if resp.status == 404 {
        Err(Bad(describe(&resp)))
    } else {
        Ok(resp)
    }
}

pub(crate) fn parse<T: for<'de> Deserialize<'de>>(resp: &HttpResponse) -> Result<T, Bad> {
    serde_json::from_slice(&resp.body)
        .map_err(|e| Bad(format!("unexpected answer from Google Drive: {e}")))
}

#[derive(Deserialize)]
pub(crate) struct Found {
    pub id: String,
    #[serde(default)]
    pub parents: Vec<String>,
}

#[derive(Deserialize)]
pub(crate) struct List {
    #[serde(default)]
    pub files: Vec<Found>,
}

#[derive(Deserialize)]
pub(crate) struct Meta {
    #[serde(default)]
    pub trashed: bool,
}

#[derive(Deserialize)]
pub(crate) struct Shared {
    #[serde(default)]
    pub trashed: bool,
    pub permissions: Option<Vec<Permission>>,
}

#[derive(Deserialize)]
pub(crate) struct Permission {
    /// `user`, `group`, `domain` or `anyone`.
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub role: String,
    #[serde(rename = "emailAddress")]
    pub email: Option<String>,
}

#[derive(Deserialize)]
struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Deserialize)]
struct ErrorDetail {
    #[serde(default)]
    message: String,
    #[serde(default)]
    errors: Vec<ErrorItem>,
}

#[derive(Deserialize)]
struct ErrorItem {
    #[serde(default)]
    reason: String,
}

fn error_detail(resp: &HttpResponse) -> Option<ErrorDetail> {
    serde_json::from_slice::<ErrorBody>(&resp.body)
        .ok()
        .map(|b| b.error)
}

/// 429, 5xx, and the 403s Drive uses for rate limits.
pub(crate) fn retryable(resp: &HttpResponse) -> bool {
    match resp.status {
        429 | 500..=599 => true,
        403 => error_detail(resp).is_some_and(|d| {
            d.errors
                .iter()
                .any(|e| e.reason == "rateLimitExceeded" || e.reason == "userRateLimitExceeded")
        }),
        _ => false,
    }
}

/// "Google Drive answered 429: <message>".
pub(crate) fn describe(resp: &HttpResponse) -> String {
    match error_detail(resp).filter(|d| !d.message.is_empty()) {
        Some(d) => format!("Google Drive answered {}: {}", resp.status, d.message),
        None => format!("Google Drive answered {}", resp.status),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_values_are_escaped_and_encoded() {
        let url = search_url("file:it's\\odd", Some("abc"));
        assert!(url.starts_with(API));
        let q = url.split("q=").nth(1).unwrap().split('&').next().unwrap();
        let decoded = percent_encoding::percent_decode_str(q)
            .decode_utf8()
            .unwrap();
        assert_eq!(
            decoded,
            "appProperties has { key='nanny_payroll' and value='file:it\\'s\\\\odd' } \
             and trashed=false and 'abc' in parents"
        );
        assert!(!q.contains(' ') && !q.contains('\'') && !q.contains('{'));
    }

    #[test]
    fn boundary_never_appears_in_the_content() {
        let sha = sha256_hex(b"x");
        let clash = format!("--nanny_payroll_{}", &sha[..32]);
        let (ct, body) = multipart(&serde_json::json!({}), "text/plain", clash.as_bytes(), &sha);
        let boundary = ct.split("boundary=").nth(1).unwrap();
        assert!(boundary.ends_with('x'));
        assert!(
            String::from_utf8(body)
                .unwrap()
                .ends_with(&format!("--{boundary}--\r\n"))
        );
    }

    #[test]
    fn sha256_is_lower_hex() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
