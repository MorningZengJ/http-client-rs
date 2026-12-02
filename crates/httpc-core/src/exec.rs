//! Execute resolved HTTP requests via reqwest.

use std::sync::Arc;
use std::time::{Duration, Instant};

use regex::Regex;
use reqwest::cookie::Jar;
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
    build_client_inner(options, follow_redirects, None)
}

/// Build a client backed by `jar`: requests through it read and write
/// cookies for the whole run (IDEA's default cookie-jar semantics).
fn build_client_with_cookies(
    options: &ExecOptions,
    follow_redirects: bool,
    jar: Arc<Jar>,
) -> Result<Client> {
    build_client_inner(options, follow_redirects, Some(jar))
}

fn build_client_inner(
    options: &ExecOptions,
    follow_redirects: bool,
    jar: Option<Arc<Jar>>,
) -> Result<Client> {
    let mut builder = Client::builder();
    if let Some(jar) = jar {
        builder = builder.cookie_provider(jar);
    }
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
            if let Some(system) = system_proxy() {
                let proxy_url = reqwest::Url::parse(&system.url).map_err(|err| {
                    HttpcError::InvalidUrl(system.url.clone(), err.to_string())
                })?;
                let bypass = compile_bypass_rules(&system.bypass);
                // ProxyOverride applies per request URL: listed hosts
                // (and loopback, unconditionally) go out directly.
                builder = builder.proxy(Proxy::custom(move |url| {
                    if system_proxy_bypassed(url, &bypass) {
                        None
                    } else {
                        Some(proxy_url.clone())
                    }
                }));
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

/// Assemble a manual proxy URL from its parts, percent-encoding
/// credentials so `@` / `:` / `%` cannot break URL parsing. Shared by the
/// GUI settings layer and any future CLI settings so both encode
/// identically.
pub fn manual_proxy_url(
    scheme: &str,
    host: &str,
    port: u16,
    username: Option<&str>,
    password: Option<&str>,
) -> String {
    let host = host.trim();
    let auth = match (username, password) {
        (Some(user), Some(pass)) if !user.is_empty() => Some(format!(
            "{}:{}@",
            percent_encode(user),
            percent_encode(pass)
        )),
        (Some(user), _) if !user.is_empty() => Some(format!("{}@", percent_encode(user))),
        _ => None,
    };
    format!(
        "{scheme}://{}{host}:{}",
        auth.unwrap_or_default(),
        port
    )
}

/// Escape the characters that would break URL parsing of credentials.
fn percent_encode(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '@' => "%40".to_string(),
            ':' => "%3A".to_string(),
            '%' => "%25".to_string(),
            other => other.to_string(),
        })
        .collect()
}

/// The resolved system proxy: URL plus `ProxyOverride` bypass rules.
#[derive(Debug, Clone)]
struct SystemProxy {
    /// Full proxy URL (already normalized by [`normalize_proxy_server`]).
    url: String,
    /// Lowercased, scheme-free rules from `ProxyOverride`.
    bypass: Vec<String>,
}

/// The Windows system proxy from `HKCU\...\Internet Settings` —
/// `ProxyServer` (as a full reqwest URL) plus the `ProxyOverride`
/// bypass list; `None` when disabled/unset.
#[cfg(windows)]
fn system_proxy() -> Option<SystemProxy> {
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
    let url = normalize_proxy_server(&server)?;
    let override_raw: String = internet.get_value("ProxyOverride").unwrap_or_default();
    Some(SystemProxy {
        url,
        bypass: parse_proxy_override(&override_raw),
    })
}

#[cfg(not(windows))]
fn system_proxy() -> Option<SystemProxy> {
    None
}

/// Parse a `ProxyOverride` registry value (`;`-separated) into rules:
/// surrounding whitespace trimmed, lowercased, scheme prefixes stripped
/// (`http://proxy:8080` → `proxy:8080`). `<local>` and wildcard entries
/// are kept verbatim for [`compile_bypass_rules`].
fn parse_proxy_override(raw: &str) -> Vec<String> {
    raw.split(';')
        .map(str::trim)
        .filter(|rule| !rule.is_empty())
        .map(|rule| {
            let lower = rule.to_ascii_lowercase();
            ["http://", "https://"]
                .into_iter()
                .find_map(|prefix| lower.strip_prefix(prefix))
                .unwrap_or(&lower)
                .to_string()
        })
        .collect()
}

/// One `ProxyOverride` rule compiled for per-URL matching (built once
/// per client, not per request).
enum BypassRule {
    /// `<local>` — hostnames without a dot or colon.
    Local,
    /// Exact host, optionally requiring a specific port.
    Host { host: String, port: Option<u16> },
    /// Wildcard pattern (`127.*`, `*.local`), optionally with a port.
    Pattern { regex: Regex, port: Option<u16> },
}

fn compile_bypass_rules(rules: &[String]) -> Vec<BypassRule> {
    rules
        .iter()
        .map(|rule| {
            if rule == "<local>" {
                return BypassRule::Local;
            }
            // A trailing `:digits` is a port requirement.
            let (host, port) = match rule.rsplit_once(':') {
                Some((head, tail))
                    if !head.is_empty()
                        && !tail.is_empty()
                        && tail.chars().all(|c| c.is_ascii_digit()) =>
                {
                    (head, tail.parse::<u16>().ok())
                }
                _ => (rule.as_str(), None),
            };
            if host.contains('*') {
                // Glob → anchored regex: split on `*`, escape the
                // literal parts, rejoin with `.*`.
                let pattern = host
                    .split('*')
                    .map(regex::escape)
                    .collect::<Vec<_>>()
                    .join(".*");
                BypassRule::Pattern {
                    regex: Regex::new(&format!("^(?:{pattern})$")).expect("glob is a valid regex"),
                    port,
                }
            } else {
                BypassRule::Host {
                    host: host.to_string(),
                    port,
                }
            }
        })
        .collect()
}

/// Whether a request URL bypasses the system proxy: the Windows
/// `ProxyOverride` rules (`localhost;127.*;*.local;<local>;host:port`)
/// plus loopback, which is always direct regardless of configuration —
/// a proxy must never loop traffic back into the local machine.
fn system_proxy_bypassed(url: &reqwest::Url, rules: &[BypassRule]) -> bool {
    let Some(host) = url.host_str() else {
        return true;
    };
    let host = host.to_ascii_lowercase();
    // Loopback: IPv4 `127.0.0.0/8`, `localhost`, IPv6 `::1`
    // (`host_str` may or may not include the brackets).
    if host == "localhost" || host == "::1" || host == "[::1]" || host.starts_with("127.") {
        return true;
    }
    let port = url.port_or_known_default();
    rules.iter().any(|rule| {
        let (matches, rule_port) = match rule {
            BypassRule::Local => (!host.contains('.') && !host.contains(':'), None),
            BypassRule::Host {
                host: expected,
                port,
            } => (&host == expected, *port),
            BypassRule::Pattern { regex, port } => (regex.is_match(&host), *port),
        };
        matches && rule_port.is_none_or(|rule_port| Some(rule_port) == port)
    })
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
        ProxySetting::System => system_proxy().map(|system| system.url),
        ProxySetting::Manual(url) => Some(url.clone()),
    }
}

/// Send a fully resolved request (no remaining `{{variables}}`).
/// Builds a one-shot client; callers that run several requests should
/// reuse a [`ClientPool`] via [`execute_with_client`] instead.
pub async fn execute(request: &HttpRequest, options: &ExecOptions) -> Result<ExecResponse> {
    let follow = options.follow_redirects && !request.flags.no_redirect;
    let client = build_client(options, follow)?;
    execute_with_client(request, &client).await
}

/// Clients built from one [`ExecOptions`] so a multi-request run keeps
/// its connection pool, compiled proxy-bypass rules, and cookie jar
/// instead of rebuilding them for every request.
///
/// The cookie jar is per run: every request through a jar-backed client
/// shares it. A `@no-cookie-jar` request uses the jar-less clients, so
/// it neither reads cookies set earlier in the run nor writes the ones
/// it receives.
pub(crate) struct ClientPool {
    follow: Client,
    no_follow: Client,
    follow_cookies: Client,
    no_follow_cookies: Client,
}

impl ClientPool {
    pub(crate) fn new(options: &ExecOptions) -> Result<Self> {
        let jar = Arc::new(Jar::default());
        Ok(Self {
            follow: build_client(options, true)?,
            no_follow: build_client(options, false)?,
            follow_cookies: build_client_with_cookies(options, true, Arc::clone(&jar))?,
            no_follow_cookies: build_client_with_cookies(options, false, jar)?,
        })
    }

    /// Pick the client matching a request's effective redirect policy
    /// (`options.follow_redirects && !request.flags.no_redirect`) and
    /// cookie policy (`!request.flags.no_cookie_jar`).
    pub(crate) fn client_for(&self, follow_redirects: bool, cookies: bool) -> &Client {
        match (follow_redirects, cookies) {
            (true, true) => &self.follow_cookies,
            (true, false) => &self.follow,
            (false, true) => &self.no_follow_cookies,
            (false, false) => &self.no_follow,
        }
    }
}

/// Send a fully resolved request with a prebuilt client.
pub(crate) async fn execute_with_client(
    request: &HttpRequest,
    client: &Client,
) -> Result<ExecResponse> {
    let method = Method::from_bytes(request.method.as_bytes())
        .map_err(|_| HttpcError::InvalidMethod(request.method.clone()))?;
    let url = reqwest::Url::parse(&request.url)
        .map_err(|err| HttpcError::InvalidUrl(request.url.clone(), err.to_string()))?;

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
/// sending; other bodies go out as written. `@no-auto-encoding` keeps
/// even a form body byte-for-byte as the file wrote it.
fn encode_request_body(request: &HttpRequest, body: &str) -> String {
    if request.flags.no_auto_encoding {
        return body.to_string();
    }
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
    fn no_auto_encoding_sends_the_form_body_verbatim() {
        let mut request = form_request();
        assert_eq!(encode_request_body(&request, "a = 1 & b = 2"), "a=1&b=2");

        request.flags.no_auto_encoding = true;
        assert_eq!(
            encode_request_body(&request, "a = 1 & b = 2"),
            "a = 1 & b = 2",
            "@no-auto-encoding bypasses form encoding"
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

    /// Compile `rules` and ask whether `url` would bypass the proxy.
    fn bypassed(url: &str, rules: &[String]) -> bool {
        let url = reqwest::Url::parse(url).expect("test url parses");
        system_proxy_bypassed(&url, &compile_bypass_rules(rules))
    }

    #[test]
    fn proxy_override_parses_windows_rule_forms() {
        assert_eq!(
            parse_proxy_override("localhost;127.*;192.168.*;10.*;<local>;*.Corp.com;Proxy.Fr:8080"),
            vec![
                "localhost",
                "127.*",
                "192.168.*",
                "10.*",
                "<local>",
                "*.corp.com",
                "proxy.fr:8080"
            ]
        );
        // Scheme prefixes are stripped, whitespace trimmed.
        assert_eq!(parse_proxy_override(" http://proxy:8080 "), vec!["proxy:8080"]);
        assert!(parse_proxy_override("").is_empty());
        assert!(parse_proxy_override(" ; ; ").is_empty());
    }

    #[test]
    fn loopback_always_bypasses_even_with_empty_override() {
        assert!(bypassed("http://127.0.0.1:5000/x", &[]));
        assert!(bypassed("http://127.1.2.3/", &[]));
        assert!(bypassed("http://localhost:8080/", &[]));
        assert!(bypassed("http://[::1]:3000/", &[]));
        assert!(!bypassed("http://example.com/", &[]));
    }

    #[test]
    fn override_wildcards_local_and_ports_match_windows_semantics() {
        let rules = parse_proxy_override("127.*;*.local;<local>;intranet.corp:8080");
        // Wildcard prefix match.
        assert!(bypassed("http://127.0.0.9/", &rules));
        assert!(!bypassed("http://128.0.0.1/", &rules));
        // Wildcard suffix match (case-insensitive host).
        assert!(bypassed("http://NAS.Local/", &rules));
        // `<local>` = hostname without dots (but not IPv6 literals).
        assert!(bypassed("http://buildbox/", &rules));
        assert!(!bypassed("http://buildbox.corp/", &rules));
        // Port-qualified rule: same port bypasses, others don't.
        assert!(bypassed("http://intranet.corp:8080/", &rules));
        assert!(!bypassed("http://intranet.corp/", &rules));
        // Nothing matches → proxied.
        assert!(!bypassed("http://example.com/", &rules));
    }
}
