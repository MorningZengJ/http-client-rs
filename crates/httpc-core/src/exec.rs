//! Execute resolved HTTP requests via reqwest.

use std::time::{Duration, Instant};

use reqwest::header::{HeaderName, HeaderValue};
use reqwest::{Client, Method, Proxy, redirect};
use serde_json::Value;

use crate::error::{HttpcError, Result};
use crate::parser::HttpRequest;

/// Where a client picks up its proxy configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ProxySetting {
    /// reqwest's automatic detection from environment variables
    /// (CLI default; unaffected by the GUI settings file).
    #[default]
    Env,
    /// Never use a proxy.
    Direct,
    /// The OS proxy when configured (Windows: `Internet Settings`
    /// registry), falling back to environment detection when unset.
    System,
    /// One full proxy URL: `http://host:port`, `socks5://host:port`,
    /// optionally `scheme://user:pass@host:port`.
    Manual(String),
}

/// Options controlling how a request is sent.
#[derive(Debug, Clone)]
pub struct ExecOptions {
    /// Overall request timeout. Defaults to 30 seconds.
    pub timeout: Option<Duration>,
    /// Accept invalid TLS certificates (self-signed internal hosts).
    pub insecure: bool,
    /// Follow HTTP redirects. Defaults to `true`.
    pub follow_redirects: bool,
    /// Proxy configuration. Defaults to [`ProxySetting::Env`].
    pub proxy: ProxySetting,
}

impl Default for ExecOptions {
    fn default() -> Self {
        Self {
            timeout: Some(Duration::from_secs(30)),
            insecure: false,
            follow_redirects: true,
            proxy: ProxySetting::default(),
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

/// Build the HTTP client for one request. `follow_redirects` folds the
/// global option together with the per-request `# @no-redirect`
/// directive (either one disabling redirects is enough).
/// `pub(crate)` re-used by interceptor fetches (module downloads and
/// in-script `fetch()` follow redirects regardless of request flags).
pub(crate) fn build_client(options: &ExecOptions, follow_redirects: bool) -> Result<Client> {
    let mut builder = Client::builder();
    if let Some(timeout) = options.timeout {
        builder = builder.timeout(timeout);
    }
    if options.insecure {
        builder = builder.danger_accept_invalid_certs(true);
    }
    if !follow_redirects {
        builder = builder.redirect(redirect::Policy::none());
    }
    // reqwest docs: `proxy()` / `no_proxy()` each disable its automatic
    // env detection, so every mode below is authoritative once applied.
    match &options.proxy {
        ProxySetting::Env => {}
        ProxySetting::Direct => builder = builder.no_proxy(),
        ProxySetting::System => {
            // Unset system proxy leaves reqwest's env detection active —
            // "follow the system" includes shell-level configuration.
            if let Some(url) = system_proxy_url() {
                builder = builder.proxy(Proxy::all(url.as_str()).map_err(|err| {
                    HttpcError::InvalidUrl(url.clone(), err.to_string())
                })?);
            }
        }
        ProxySetting::Manual(url) => {
            builder = builder.proxy(Proxy::all(url.as_str()).map_err(|err| {
                HttpcError::InvalidUrl(url.clone(), err.to_string())
            })?);
        }
    }
    Ok(builder.build()?)
}

/// The Windows system proxy as a full reqwest URL (`HKCU\...\Internet
/// Settings`); `None` when disabled/unset.
#[cfg(windows)]
fn system_proxy_url() -> Option<String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    use winreg::RegKey;

    let internet = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings",
            KEY_READ,
        )
        .ok()?;
    let enabled: u32 = internet.get_value("ProxyEnable").unwrap_or(0);
    if enabled == 0 {
        return None;
    }
    let server: String = internet.get_value("ProxyServer").ok()?;
    normalize_proxy_server(&server)
}

#[cfg(not(windows))]
fn system_proxy_url() -> Option<String> {
    None
}

/// Normalize a `ProxyServer` registry value into a reqwest URL. The
/// value is either `host:port` (one proxy for every scheme) or the
/// per-protocol form `http=h:p;https=h:p;…`; HTTPS wins when both are
/// present. Already-qualified URLs pass through.
fn normalize_proxy_server(raw: &str) -> Option<String> {
    let value = if raw.contains('=') {
        let mut http_pick: Option<&str> = None;
        let mut https_pick: Option<&str> = None;
        for segment in raw.split(';') {
            let Some((key, val)) = segment.split_once('=') else {
                continue;
            };
            let val = val.trim();
            if val.is_empty() {
                continue;
            }
            match key.trim().to_ascii_lowercase().as_str() {
                "https" => {
                    https_pick = Some(val);
                    break;
                }
                "http" if http_pick.is_none() => http_pick = Some(val),
                _ => {}
            }
        }
        https_pick.or(http_pick)?.trim().to_string()
    } else {
        raw.trim().to_string()
    };
    if value.is_empty() {
        return None;
    }
    Some(if value.contains("://") {
        value
    } else {
        format!("http://{value}")
    })
}

/// The proxy URL a setting actually resolves to, for display (GUI
/// status bar) — `None` when traffic goes out directly or follows the
/// shell environment (`Env` is reqwest's own detection, not a URL we
/// can read back).
pub fn effective_proxy_url(setting: &ProxySetting) -> Option<String> {
    match setting {
        ProxySetting::Env | ProxySetting::Direct => None,
        ProxySetting::System => system_proxy_url(),
        ProxySetting::Manual(url) => Some(url.clone()),
    }
}

/// Send a fully resolved request (no remaining `{{variables}}`).
pub async fn execute(request: &HttpRequest, options: &ExecOptions) -> Result<ExecResponse> {
    let method = Method::from_bytes(request.method.as_bytes())
        .map_err(|_| HttpcError::InvalidMethod(request.method.clone()))?;
    let url = reqwest::Url::parse(&request.url)
        .map_err(|err| HttpcError::InvalidUrl(request.url.clone(), err.to_string()))?;

    let follow = options.follow_redirects && !request.flags.no_redirect;
    let client = build_client(options, follow)?;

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

/// Outcome of a proxy/connection probe (settings page 「测试连接」).
/// Serialized snake_case, matching the rest of the DTO surface.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ProbeResult {
    /// The request completed with a 2xx status.
    pub success: bool,
    /// HTTP status when a response arrived.
    pub status_code: Option<u16>,
    /// Round-trip milliseconds — measured even on failure, because
    /// time-to-error is useful signal too.
    pub latency_ms: u64,
    /// Human-readable failure description (full cause chain).
    pub error: Option<String>,
    /// Best-effort failure category: `timeout` | `dns` |
    /// `connection_refused` | `auth_failed` | `tls_error` |
    /// `http_error` | `unknown`.
    pub error_kind: Option<String>,
}

/// GET `url` through the proxy path described by `options`, timing the
/// round trip. Always resolves: every outcome (2xx, HTTP error, TLS
/// failure, refused, timeout) is a valid answer to "can I connect?".
pub async fn probe_connection(url: &str, options: &ExecOptions) -> ProbeResult {
    let mut probe = options.clone();
    probe.timeout = Some(Duration::from_secs(10));
    let started = Instant::now();

    let outcome: Result<reqwest::Response> = match build_client(&probe, true) {
        Ok(client) => client.get(url).send().await.map_err(HttpcError::Request),
        Err(err) => Err(err),
    };
    let latency_ms = started.elapsed().as_millis() as u64;

    match outcome {
        Ok(response) => {
            let status = response.status();
            let code = status.as_u16();
            let success = status.is_success();
            ProbeResult {
                success,
                status_code: Some(code),
                latency_ms,
                error: (!success).then(|| format!("server returned HTTP {code}")),
                error_kind: (!success).then(|| "http_error".to_string()),
            }
        }
        Err(err) => {
            let (kind, message) = classify_probe_error(&err);
            ProbeResult {
                success: false,
                status_code: None,
                latency_ms,
                error: Some(message),
                error_kind: Some(kind.to_string()),
            }
        }
    }
}

/// Best-effort category for probe failures. reqwest exposes no typed
/// cause for TLS/auth failures, so this matches on the rendered
/// chain — heuristic by design. Ordering matters: timeout, then
/// certificate/TLS, then proxy auth, then DNS-vs-connect.
fn classify_probe_error(err: &HttpcError) -> (&'static str, String) {
    let message = crate::error::display_chain(err);
    let lower = message.to_lowercase();
    if let HttpcError::Request(inner) = err
        && inner.is_timeout()
    {
        return ("timeout", message);
    }
    if lower.contains("certificate") || lower.contains("handshake") || lower.contains("ssl") {
        return ("tls_error", message);
    }
    if lower.contains("407") || lower.contains("proxy authentication") {
        return ("auth_failed", message);
    }
    if let HttpcError::Request(inner) = err
        && inner.is_connect()
    {
        if lower.contains("dns") || lower.contains("resolve") || lower.contains("no such host") {
            return ("dns", message);
        }
        return ("connection_refused", message);
    }
    ("unknown", message)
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

    #[test]
    fn normalize_proxy_server_registry_forms() {
        // Plain `host:port` gains the http:// scheme.
        assert_eq!(
            normalize_proxy_server("127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        // Per-protocol form: HTTPS preferred over HTTP.
        assert_eq!(
            normalize_proxy_server("http=127.0.0.1:1;https=127.0.0.1:2").as_deref(),
            Some("http://127.0.0.1:2")
        );
        assert_eq!(
            normalize_proxy_server("http=127.0.0.1:1").as_deref(),
            Some("http://127.0.0.1:1")
        );
        // Qualified URLs pass through unchanged.
        assert_eq!(
            normalize_proxy_server("socks5://127.0.0.1:1080").as_deref(),
            Some("socks5://127.0.0.1:1080")
        );
        // Blank / empty-value entries → no proxy.
        assert_eq!(normalize_proxy_server("  "), None);
        assert_eq!(normalize_proxy_server("http=;https="), None);
    }

    #[test]
    fn invalid_manual_proxy_url_is_rejected() {
        let options = ExecOptions {
            proxy: ProxySetting::Manual("not a url".into()),
            ..ExecOptions::default()
        };
        let err = build_client(&options, true).expect_err("bad proxy url must fail");
        assert!(
            matches!(err, HttpcError::InvalidUrl(_, _)),
            "got {err:?}"
        );
    }

    #[test]
    fn effective_proxy_url_resolves_each_setting() {
        // Env/Direct carry no URL of their own.
        assert_eq!(effective_proxy_url(&ProxySetting::Env), None);
        assert_eq!(effective_proxy_url(&ProxySetting::Direct), None);
        // Manual echoes its URL verbatim.
        assert_eq!(
            effective_proxy_url(&ProxySetting::Manual(
                "socks5://127.0.0.1:1080".into()
            ))
            .as_deref(),
            Some("socks5://127.0.0.1:1080")
        );
        // System delegates to the platform reader (registry on Windows,
        // None elsewhere) — must not panic either way.
        let _ = effective_proxy_url(&ProxySetting::System);
    }
}
