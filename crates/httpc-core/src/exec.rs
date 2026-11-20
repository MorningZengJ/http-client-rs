//! Execute resolved HTTP requests via reqwest.

use std::time::{Duration, Instant};

use reqwest::header::{HeaderName, HeaderValue};
use reqwest::{Client, Method, redirect};
use serde_json::Value;

use crate::error::{HttpcError, Result};
use crate::parser::HttpRequest;

/// Options controlling how a request is sent.
#[derive(Debug, Clone)]
pub struct ExecOptions {
    /// Overall request timeout. Defaults to 30 seconds.
    pub timeout: Option<Duration>,
    /// Accept invalid TLS certificates (self-signed internal hosts).
    pub insecure: bool,
    /// Follow HTTP redirects. Defaults to `true`.
    pub follow_redirects: bool,
}

impl Default for ExecOptions {
    fn default() -> Self {
        Self {
            timeout: Some(Duration::from_secs(30)),
            insecure: false,
            follow_redirects: true,
        }
    }
}

/// A completed HTTP response.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ExecResponse {
    /// Status code (e.g. `200`).
    pub status: u16,
    /// Reason phrase (e.g. `OK`); empty when the server sent none.
    pub reason: String,
    /// Final URL after redirects.
    pub url: String,
    /// Response headers in arrival order.
    pub headers: Vec<(String, String)>,
    /// Raw response body bytes (decompressed when gzip was used).
    pub body: Vec<u8>,
    /// Time from sending the request to fully reading the body.
    pub elapsed: Duration,
}

impl ExecResponse {
    /// Body decoded as UTF-8 (lossy).
    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// Body re-serialized as pretty-printed JSON when it parses as JSON.
    pub fn pretty_body(&self) -> Option<String> {
        let value: Value = serde_json::from_slice(&self.body).ok()?;
        serde_json::to_string_pretty(&value).ok()
    }

    /// Value of a response header, ASCII case-insensitive name match.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// Send a fully resolved request (no remaining `{{variables}}`).
pub async fn execute(request: &HttpRequest, options: &ExecOptions) -> Result<ExecResponse> {
    let method = Method::from_bytes(request.method.as_bytes())
        .map_err(|_| HttpcError::InvalidMethod(request.method.clone()))?;
    let url = reqwest::Url::parse(&request.url)
        .map_err(|err| HttpcError::InvalidUrl(request.url.clone(), err.to_string()))?;

    let mut client_builder = Client::builder();
    if let Some(timeout) = options.timeout {
        client_builder = client_builder.timeout(timeout);
    }
    if options.insecure {
        client_builder = client_builder.danger_accept_invalid_certs(true);
    }
    // Global option or per-request `# @no-redirect` directive.
    if !options.follow_redirects || request.flags.no_redirect {
        client_builder = client_builder.redirect(redirect::Policy::none());
    }
    let client = client_builder.build()?;

    let mut builder = client.request(method, url);
    for (name, value) in &request.headers {
        let header_name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| HttpcError::InvalidHeaderName(name.clone()))?;
        let header_value = HeaderValue::from_str(value)
            .map_err(|err| HttpcError::InvalidHeaderValue(name.clone(), err.to_string()))?;
        builder = builder.header(header_name, header_value);
    }
    if let Some(body) = &request.body {
        builder = builder.body(encode_request_body(request, body));
    }

    let started = Instant::now();
    let response = builder.send().await?;
    let status = response.status();
    let final_url = response.url().to_string();
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect();
    let body = response.bytes().await?.to_vec();
    let elapsed = started.elapsed();

    Ok(ExecResponse {
        status: status.as_u16(),
        reason: status.canonical_reason().unwrap_or("").to_string(),
        url: final_url,
        headers,
        body,
        elapsed,
    })
}

/// Form bodies are written as a human-readable spec (`key = value &`
/// across lines, raw special characters) and must be encoded before
/// sending; other bodies go out as written.
fn encode_request_body(request: &HttpRequest, body: &str) -> String {
    let is_form = request.headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("content-type")
            && value
                .to_ascii_lowercase()
                .starts_with("application/x-www-form-urlencoded")
    });
    if is_form {
        format_form_body(body)
    } else {
        body.to_string()
    }
}

/// Encode a human-readable form body into canonical
/// `application/x-www-form-urlencoded` syntax: segments split on `&`,
/// each `key = value` trimmed and percent-encoded (space → `+`).
fn format_form_body(raw: &str) -> String {
    raw.split('&')
        .filter_map(|segment| {
            let segment = segment.trim();
            if segment.is_empty() {
                return None;
            }
            let (key, value) = match segment.split_once('=') {
                Some((key, value)) => (key.trim(), value.trim()),
                None => (segment, ""),
            };
            Some(format!(
                "{}={}",
                form_urlencoded::byte_serialize(key.as_bytes()).collect::<String>(),
                form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>(),
            ))
        })
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form_request() -> HttpRequest {
        HttpRequest {
            name: None,
            method: "POST".into(),
            url: "http://a/".into(),
            headers: vec![(
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            )],
            body: None,
            line: 1,
            flags: Default::default(),
            save_targets: vec![],
            extract: vec![],
        }
    }

    #[test]
    fn formats_idea_multiline_form_example() {
        let raw = "id = 999 &\nvalue = content &\nfact = IntelliJ %+ HTTP Client %= <3";
        let encoded = format_form_body(raw);
        assert_eq!(
            encoded,
            "id=999&value=content&fact=IntelliJ+%25%2B+HTTP+Client+%25%3D+%3C3"
        );
    }

    #[test]
    fn single_line_form_is_encoded() {
        // Raw human-readable input: `+` is a literal plus (encoded as
        // `%2B`), while spaces serialize to `+`.
        assert_eq!(format_form_body("id=1&name=a+b"), "id=1&name=a%2Bb");
        assert_eq!(format_form_body("id=1&name=hello world"), "id=1&name=hello+world");
        // Input without special characters is stable across runs.
        let simple = "id=1&name=hello";
        assert_eq!(format_form_body(simple), simple);
    }

    #[test]
    fn form_value_may_contain_equals_sign() {
        let encoded = format_form_body("token = a=b=c");
        assert_eq!(encoded, "token=a%3Db%3Dc");
    }

    #[test]
    fn empty_segments_are_dropped() {
        assert_eq!(format_form_body("a=1&&b=2&"), "a=1&b=2");
        assert_eq!(format_form_body("  \n "), "");
    }

    #[test]
    fn non_form_body_is_untouched() {
        let mut request = form_request();
        request.headers.clear();
        request.headers.push(("Content-Type".into(), "application/json".into()));
        assert_eq!(
            encode_request_body(&request, "{\"a\": 1}"),
            "{\"a\": 1}"
        );
    }

    #[test]
    fn form_content_type_match_is_case_insensitive() {
        let mut request = form_request();
        request.headers[0].1 = "Application/X-WWW-Form-Urlencoded; charset=UTF-8".into();
        assert_eq!(
            encode_request_body(&request, "a = 1"),
            "a=1"
        );
    }
}
