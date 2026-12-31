//! Execute resolved HTTP requests via reqwest.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use regex::Regex;
use reqwest::cookie::Jar;
use reqwest::header::{HeaderName, HeaderValue};
use reqwest::{Client, Method, Proxy, Version, redirect};
use serde_json::Value;

use crate::error::{HttpcError, Result};
use crate::parser::{HttpRequest, HttpVersion, RequestProxy};
use crate::text_stream::{
    StreamContext, StreamHandle, StreamKind, StreamLimits, StreamObserver, TextStream,
};

/// Per-request transport overrides. Empty values reuse the run-wide
/// clients from [`ClientPool`]; any non-empty value needs a dedicated
/// client because reqwest's timeouts, proxy and HTTP/2 prior knowledge
/// are client-level settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
struct ClientOverrides {
    read_timeout: Option<Duration>,
    connect_timeout: Option<Duration>,
    http2_prior_knowledge: bool,
    http3_prior_knowledge: bool,
    /// `# @proxy` / `# @no-proxy` — overrides the run-wide proxy when set.
    proxy: Option<crate::parser::RequestProxy>,
}

impl ClientOverrides {
    fn from_request(request: &HttpRequest) -> Self {
        Self {
            read_timeout: request.timeout,
            connect_timeout: request.connection_timeout,
            http2_prior_knowledge: request.version == Some(HttpVersion::Http2PriorKnowledge),
            http3_prior_knowledge: request.version == Some(HttpVersion::Http3),
            proxy: request.proxy.clone(),
        }
    }

    fn is_empty(&self) -> bool {
        self.read_timeout.is_none()
            && self.connect_timeout.is_none()
            && !self.http2_prior_knowledge
            && !self.http3_prior_knowledge
            && self.proxy.is_none()
    }
}

/// Keep the global total timeout from pre-empting a larger per-request
/// timeout. Smaller per-request timeouts still apply through reqwest's
/// read/connect timeouts.
fn effective_total_timeout(
    global: Option<Duration>,
    overrides: Option<&ClientOverrides>,
) -> Option<Duration> {
    let global = global?;
    let Some(overrides) = overrides else {
        return Some(global);
    };
    Some(
        overrides
            .read_timeout
            .into_iter()
            .chain(overrides.connect_timeout)
            .fold(global, |max, value| max.max(value)),
    )
}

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
    /// One full proxy URL: `http://host:port`, `https://host:port` (TLS to
    /// the proxy), `socks5://host:port`, optionally
    /// `scheme://user:{{proxyPassword}}@host:port`.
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

/// Turn a parsed per-request proxy directive into the transport setting.
/// The manual URL is resolved (variables substituted) before this point.
fn proxy_setting_for_override(proxy: &RequestProxy) -> ProxySetting {
    match proxy {
        RequestProxy::Direct => ProxySetting::Direct,
        RequestProxy::Manual(url) => ProxySetting::Manual(url.clone()),
    }
}

/// The proxy a request actually uses: its own `# @proxy` / `# @no-proxy`
/// override when present, otherwise the run-wide setting. Shared by HTTP
/// (through [`ClientOverrides`]) and the WebSocket transport.
pub(crate) fn request_proxy_setting(request: &HttpRequest, options: &ExecOptions) -> ProxySetting {
    request
        .proxy
        .as_ref()
        .map(proxy_setting_for_override)
        .unwrap_or_else(|| options.proxy.clone())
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
    build_client_inner(options, follow_redirects, None, None)
}

/// Build a client backed by `jar`: requests through it read and write
/// cookies for the whole run (IDEA's default cookie-jar semantics).
fn build_client_with_cookies(
    options: &ExecOptions,
    follow_redirects: bool,
    jar: Arc<Jar>,
) -> Result<Client> {
    build_client_inner(options, follow_redirects, Some(jar), None)
}

fn build_client_inner(
    options: &ExecOptions,
    follow_redirects: bool,
    jar: Option<Arc<Jar>>,
    overrides: Option<&ClientOverrides>,
) -> Result<Client> {
    let mut builder = Client::builder();
    if let Some(jar) = jar {
        builder = builder.cookie_provider(jar);
    }
    if let Some(timeout) = effective_total_timeout(options.timeout, overrides) {
        builder = builder.timeout(timeout);
    }
    if let Some(overrides) = overrides {
        if let Some(read_timeout) = overrides.read_timeout {
            builder = builder.read_timeout(read_timeout);
        }
        if let Some(connect_timeout) = overrides.connect_timeout {
            builder = builder.connect_timeout(connect_timeout);
        }
        if overrides.http2_prior_knowledge {
            builder = builder.http2_prior_knowledge();
        }
        if overrides.http3_prior_knowledge {
            #[cfg(reqwest_unstable)]
            {
                builder = builder.http3_prior_knowledge();
            }
            #[cfg(not(reqwest_unstable))]
            {
                return Err(HttpcError::UnsupportedHttpVersion(HttpVersion::Http3));
            }
        }
    }
    if options.insecure {
        builder = builder.danger_accept_invalid_certs(true);
    }
    if !follow_redirects {
        builder = builder.redirect(redirect::Policy::none());
    }
    // reqwest docs: `proxy()` / `no_proxy()` each disable its automatic
    // env detection, so every mode below is authoritative once applied.
    let proxy = overrides
        .and_then(|overrides| overrides.proxy.as_ref())
        .map(proxy_setting_for_override)
        .unwrap_or_else(|| options.proxy.clone());
    match &proxy {
        ProxySetting::Env => {}
        ProxySetting::Direct => builder = builder.no_proxy(),
        ProxySetting::System => {
            // Unset system proxy leaves reqwest's env detection active —
            // "follow the system" includes shell-level configuration.
            if let Some(system) = system_proxy() {
                let proxy_url = reqwest::Url::parse(&system.url)
                    .map_err(|err| HttpcError::InvalidUrl(system.url.clone(), err.to_string()))?;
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
            // `host:port` is accepted for parity with the WebSocket path
            // and the manual settings field; reqwest needs a scheme.
            let normalized = normalize_proxy_url(url);
            builder = builder.proxy(
                Proxy::all(normalized.as_str())
                    .map_err(|err| HttpcError::InvalidUrl(url.clone(), err.to_string()))?,
            );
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
    format!("{scheme}://{}{host}:{}", auth.unwrap_or_default(), port)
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
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};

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
///
/// Only the Windows registry reader and the unit tests construct these
/// rules; other platforms get no `ProxyOverride` list.
#[cfg(any(windows, test))]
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
///
/// Only the Windows registry reader and the unit tests parse this format.
#[cfg(any(windows, test))]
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

/// Outcome of consulting the OS proxy for one WebSocket target.
pub(crate) enum SystemProxyLookup {
    /// No system proxy is configured; environment detection may apply.
    Unset,
    /// A system proxy exists but the target is in the bypass list.
    Bypassed,
    /// Use this proxy URL.
    Proxy(String),
}

/// Resolve the Windows system proxy for a target URL. Kept separate
/// from [`system_proxy`] so WebSocket can distinguish "no proxy
/// configured" (fall back to env) from "bypassed" (go direct).
pub(crate) fn lookup_system_proxy(url: &str) -> std::result::Result<SystemProxyLookup, String> {
    let Some(system) = system_proxy() else {
        return Ok(SystemProxyLookup::Unset);
    };
    let target = reqwest::Url::parse(url).map_err(|err| err.to_string())?;
    if system_proxy_bypassed(&target, &compile_bypass_rules(&system.bypass)) {
        Ok(SystemProxyLookup::Bypassed)
    } else {
        Ok(SystemProxyLookup::Proxy(system.url))
    }
}

/// Normalize a proxy value that may omit its scheme (`host:port`) into a
/// URL reqwest and the WebSocket tunnel accept.
fn normalize_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProxyScheme {
    Http,
    Https,
    Socks5,
}

#[derive(Debug, Clone)]
pub(crate) struct ProxyEndpoint {
    pub(crate) scheme: ProxyScheme,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) username: Option<String>,
    pub(crate) password: Option<String>,
}

/// Parse a proxy URL (or bare `host:port`) into the endpoint a
/// WebSocket tunnel needs. `https://` proxies establish TLS to the proxy
/// before the CONNECT exchange.
pub(crate) fn parse_proxy_endpoint(raw: &str) -> std::result::Result<ProxyEndpoint, String> {
    let normalized = normalize_proxy_url(raw);
    let url = reqwest::Url::parse(&normalized)
        .map_err(|err| format!("invalid proxy URL {raw:?}: {err}"))?;
    let scheme = match url.scheme() {
        "http" => ProxyScheme::Http,
        "https" => ProxyScheme::Https,
        "socks5" | "socks5h" => ProxyScheme::Socks5,
        other => {
            return Err(format!(
                "WebSocket proxy scheme {other:?} is not supported (use http, https or socks5)"
            ));
        }
    };
    let host = url
        .host_str()
        .ok_or_else(|| format!("proxy URL {raw:?} has no host"))?
        .to_string();
    let port = url.port_or_known_default().unwrap_or(match scheme {
        ProxyScheme::Http => 80,
        ProxyScheme::Https => 443,
        ProxyScheme::Socks5 => 1080,
    });
    let username = (!url.username().is_empty()).then(|| url.username().to_string());
    let password = url.password().map(str::to_string);
    Ok(ProxyEndpoint {
        scheme,
        host,
        port,
        username,
        password,
    })
}

/// Resolve the WebSocket proxy for a target URL from the same setting
/// the HTTP transport uses. `Direct` is truly direct; `Env`/`System`
/// follow the environment / OS rules; `Manual` is honored even for
/// loopback targets.
pub(crate) fn websocket_proxy(
    url: &str,
    setting: &ProxySetting,
) -> std::result::Result<Option<ProxyEndpoint>, String> {
    let raw = match setting {
        ProxySetting::Direct => return Ok(None),
        ProxySetting::Manual(raw) => raw.clone(),
        ProxySetting::Env => match env_proxy_for(url) {
            Some(raw) => raw,
            None => return Ok(None),
        },
        ProxySetting::System => match lookup_system_proxy(url)? {
            SystemProxyLookup::Unset => match env_proxy_for(url) {
                Some(raw) => raw,
                None => return Ok(None),
            },
            SystemProxyLookup::Bypassed => return Ok(None),
            SystemProxyLookup::Proxy(raw) => raw,
        },
    };
    parse_proxy_endpoint(&raw).map(Some)
}

fn env_proxy_for(url: &str) -> Option<String> {
    let target = reqwest::Url::parse(url).ok()?;
    let host = target.host_str()?;
    let port = target
        .port_or_known_default()
        .unwrap_or(if target.scheme() == "wss" { 443 } else { 80 });
    if let Ok(no_proxy) = std::env::var("NO_PROXY").or_else(|_| std::env::var("no_proxy"))
        && no_proxy_bypassed(host, port, &no_proxy)
    {
        return None;
    }
    let keys: &[&str] = if target.scheme() == "wss" {
        &["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
    } else {
        &["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]
    };
    keys.iter().find_map(|key| {
        std::env::var(key)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    })
}

fn no_proxy_bypassed(host: &str, port: u16, no_proxy: &str) -> bool {
    let host = host.to_ascii_lowercase();
    no_proxy.split(',').any(|entry| {
        let entry = entry.trim().to_ascii_lowercase();
        if entry.is_empty() {
            return false;
        }
        if entry == "*" {
            return true;
        }
        let entry = entry
            .trim_start_matches('*')
            .trim_start_matches('.')
            .to_string();
        let (entry_host, entry_port) = match entry.rsplit_once(':') {
            Some((host, port)) if port.chars().all(|ch| ch.is_ascii_digit()) => {
                (host.to_string(), port.parse::<u16>().ok())
            }
            _ => (entry, None),
        };
        if entry_port.is_some_and(|expected| expected != port) {
            return false;
        }
        host == entry_host || host.ends_with(&format!(".{entry_host}"))
    })
}

/// Send a fully resolved request (no remaining `{{variables}}`).
/// Builds a one-shot client; callers that run several requests should
/// reuse a `ClientPool` via `execute_with_client` instead.
pub async fn execute(request: &HttpRequest, options: &ExecOptions) -> Result<ExecResponse> {
    let follow = options.follow_redirects && !request.flags.no_redirect;
    let overrides = ClientOverrides::from_request(request);
    let client = build_client_inner(options, follow, None, Some(&overrides))?;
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
    options: ExecOptions,
    jar: Arc<Jar>,
    follow: Client,
    no_follow: Client,
    follow_cookies: Client,
    no_follow_cookies: Client,
    /// Clients built for per-request timeouts / protocol overrides.
    /// Bounded so a run over thousands of distinct directives cannot
    /// grow without limit.
    overrides: Mutex<HashMap<(bool, bool, ClientOverrides), Client>>,
}

impl ClientPool {
    pub(crate) fn new(options: &ExecOptions) -> Result<Self> {
        let jar = Arc::new(Jar::default());
        Ok(Self {
            options: options.clone(),
            follow: build_client(options, true)?,
            no_follow: build_client(options, false)?,
            follow_cookies: build_client_with_cookies(options, true, Arc::clone(&jar))?,
            no_follow_cookies: build_client_with_cookies(options, false, Arc::clone(&jar))?,
            jar,
            overrides: Mutex::new(HashMap::new()),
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

    /// Client for one request, adding a dedicated client when the request
    /// carries `@timeout`, `@connection-timeout`, or an HTTP version that
    /// needs client-level configuration.
    pub(crate) fn client_for_request(
        &self,
        follow_redirects: bool,
        cookies: bool,
        request: &HttpRequest,
    ) -> Result<Client> {
        let overrides = ClientOverrides::from_request(request);
        if overrides.is_empty() {
            return Ok(self.client_for(follow_redirects, cookies).clone());
        }
        let key = (follow_redirects, cookies, overrides.clone());
        {
            let cache = self
                .overrides
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            if let Some(client) = cache.get(&key) {
                return Ok(client.clone());
            }
        }
        let jar = cookies.then(|| Arc::clone(&self.jar));
        let client = build_client_inner(&self.options, follow_redirects, jar, Some(&overrides))?;
        let mut cache = self
            .overrides
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if cache.len() < 32 {
            cache.insert(key, client.clone());
        }
        Ok(client)
    }
}

/// Map the `.http` request-line token to reqwest's version. HTTP/1.0 is
/// accepted but hyper's client speaks HTTP/1.1; HTTP/2 prior knowledge is
/// enforced by the client, not the request builder.
fn reqwest_version(version: HttpVersion) -> Version {
    match version {
        HttpVersion::Http10 | HttpVersion::Http11 => Version::HTTP_11,
        HttpVersion::Http2 | HttpVersion::Http2PriorKnowledge => Version::HTTP_2,
        HttpVersion::Http3 => Version::HTTP_3,
    }
}

/// Send a fully resolved request with a prebuilt client.
pub(crate) async fn execute_with_client(
    request: &HttpRequest,
    client: &Client,
) -> Result<ExecResponse> {
    let (response, started) = send_request(request, client).await?;
    let status = response.status();
    let final_url = response.url().to_string();
    let headers = response_headers(&response);
    let body = response.bytes().await?.to_vec();
    Ok(ExecResponse {
        status: status.as_u16(),
        reason: status.canonical_reason().unwrap_or("").to_string(),
        url: final_url,
        headers,
        body,
        elapsed: started.elapsed(),
    })
}

/// Send a request and, when the response is SSE/NDJSON, hand the body
/// back as a [`TextStream`] instead of buffering it. The returned
/// [`ExecResponse`] then carries the status/headers and an empty body.
///
/// `observer` receives live events without consuming the script channel;
/// an observed stream is also kept alive by the observer's handle.
pub(crate) async fn execute_with_client_streaming(
    request: &HttpRequest,
    client: &Client,
    limits: StreamLimits,
    observer: Option<Arc<dyn StreamObserver>>,
) -> Result<(ExecResponse, Option<StreamHandle>)> {
    let (response, started) = send_request(request, client).await?;
    let status = response.status();
    let final_url = response.url().to_string();
    let headers = response_headers(&response);
    if let Some(kind) = streaming_kind(&headers) {
        let stream = response.bytes_stream().map(|item| {
            item.map(|bytes| bytes.to_vec())
                .map_err(|err| err.to_string())
        });
        let handle = TextStream::spawn_lines(
            stream,
            limits,
            StreamContext {
                kind,
                name: request.name.clone(),
                method: request.method.clone(),
                url: final_url.clone(),
            },
            observer,
        );
        return Ok((
            ExecResponse {
                status: status.as_u16(),
                reason: status.canonical_reason().unwrap_or("").to_string(),
                url: final_url,
                headers,
                body: Vec::new(),
                elapsed: started.elapsed(),
            },
            Some(handle),
        ));
    }
    let body = response.bytes().await?.to_vec();
    Ok((
        ExecResponse {
            status: status.as_u16(),
            reason: status.canonical_reason().unwrap_or("").to_string(),
            url: final_url,
            headers,
            body,
            elapsed: started.elapsed(),
        },
        None,
    ))
}

async fn send_request(
    request: &HttpRequest,
    client: &Client,
) -> Result<(reqwest::Response, Instant)> {
    let method = Method::from_bytes(request.method.as_bytes())
        .map_err(|_| HttpcError::InvalidMethod(request.method.clone()))?;
    let url = reqwest::Url::parse(&request.url)
        .map_err(|err| HttpcError::InvalidUrl(request.url.clone(), err.to_string()))?;

    let mut builder = client.request(method, url);
    if let Some(version) = request.version {
        if version == HttpVersion::Http3 && !cfg!(reqwest_unstable) {
            return Err(HttpcError::UnsupportedHttpVersion(HttpVersion::Http3));
        }
        builder = builder.version(reqwest_version(version));
    }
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
    Ok((response, started))
}

fn response_headers(response: &reqwest::Response) -> Vec<(String, String)> {
    response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect()
}

/// Content types whose body is meant to be consumed incrementally.
fn streaming_kind(headers: &[(String, String)]) -> Option<StreamKind> {
    let content_type = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.as_str())?;
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match mime.as_str() {
        "text/event-stream" => Some(StreamKind::Sse),
        "application/x-ndjson"
        | "application/ndjson"
        | "application/jsonl"
        | "application/x-json-stream"
        | "application/stream+json" => Some(StreamKind::Ndjson),
        _ => None,
    }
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
            version: None,
            timeout: None,
            connection_timeout: None,
            proxy: None,
            pre_scripts: Vec::new(),
            response_scripts: Vec::new(),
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
        assert_eq!(
            format_form_body("id=1&name=hello world"),
            "id=1&name=hello+world"
        );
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
        request
            .headers
            .push(("Content-Type".into(), "application/json".into()));
        assert_eq!(encode_request_body(&request, "{\"a\": 1}"), "{\"a\": 1}");
    }

    #[test]
    fn form_content_type_match_is_case_insensitive() {
        let mut request = form_request();
        request.headers[0].1 = "Application/X-WWW-Form-Urlencoded; charset=UTF-8".into();
        assert_eq!(encode_request_body(&request, "a = 1"), "a=1");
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
        assert!(matches!(err, HttpcError::InvalidUrl(_, _)), "got {err:?}");
    }

    #[test]
    fn effective_proxy_url_resolves_each_setting() {
        // Env/Direct carry no URL of their own.
        assert_eq!(effective_proxy_url(&ProxySetting::Env), None);
        assert_eq!(effective_proxy_url(&ProxySetting::Direct), None);
        // Manual echoes its URL verbatim.
        assert_eq!(
            effective_proxy_url(&ProxySetting::Manual("socks5://127.0.0.1:1080".into())).as_deref(),
            Some("socks5://127.0.0.1:1080")
        );
        // System delegates to the platform reader (registry on Windows,
        // None elsewhere) — must not panic either way.
        let _ = effective_proxy_url(&ProxySetting::System);
    }

    #[test]
    fn proxy_endpoint_parses_http_and_socks5() {
        let http = parse_proxy_endpoint("http://user:pass@127.0.0.1:7890").expect("http proxy");
        assert_eq!(http.scheme, ProxyScheme::Http);
        assert_eq!(http.host, "127.0.0.1");
        assert_eq!(http.port, 7890);
        assert_eq!(http.username.as_deref(), Some("user"));
        assert_eq!(http.password.as_deref(), Some("pass"));

        let socks = parse_proxy_endpoint("socks5://127.0.0.1").expect("socks proxy");
        assert_eq!(socks.scheme, ProxyScheme::Socks5);
        assert_eq!(socks.port, 1080);

        let https = parse_proxy_endpoint("https://proxy.example").expect("https proxy");
        assert_eq!(https.scheme, ProxyScheme::Https);
        assert_eq!(https.port, 443);

        let bare = parse_proxy_endpoint("127.0.0.1:8080").expect("bare proxy");
        assert_eq!(bare.scheme, ProxyScheme::Http);
        assert_eq!(bare.port, 8080);

        assert!(parse_proxy_endpoint("ftp://proxy.example:21").is_err());
        assert!(parse_proxy_endpoint("not a url").is_err());
    }

    #[test]
    fn request_proxy_directive_overrides_the_run_setting() {
        let run = ExecOptions {
            proxy: ProxySetting::Manual("http://run-proxy:8080".into()),
            ..Default::default()
        };
        let mut request = HttpRequest {
            name: None,
            method: "GET".into(),
            url: "http://target.test/".into(),
            headers: Vec::new(),
            body: None,
            line: 1,
            flags: Default::default(),
            save_targets: Vec::new(),
            extract: Vec::new(),
            version: None,
            timeout: None,
            connection_timeout: None,
            proxy: None,
            pre_scripts: Vec::new(),
            response_scripts: Vec::new(),
        };
        assert_eq!(
            request_proxy_setting(&request, &run),
            ProxySetting::Manual("http://run-proxy:8080".into())
        );
        request.proxy = Some(RequestProxy::Direct);
        assert_eq!(request_proxy_setting(&request, &run), ProxySetting::Direct);
        request.proxy = Some(RequestProxy::Manual("https://request-proxy:443".into()));
        assert_eq!(
            request_proxy_setting(&request, &run),
            ProxySetting::Manual("https://request-proxy:443".into())
        );
    }

    #[test]
    fn no_proxy_rules_match_hosts_and_ports() {
        assert!(no_proxy_bypassed("api.example.com", 443, ".example.com"));
        assert!(no_proxy_bypassed("api.example.com", 443, "*.example.com"));
        assert!(no_proxy_bypassed("example.com", 443, "example.com"));
        assert!(no_proxy_bypassed("anything", 80, "*"));
        assert!(!no_proxy_bypassed("other.com", 443, "example.com"));
        assert!(!no_proxy_bypassed("example.com", 8080, "example.com:443"));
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
        assert_eq!(
            parse_proxy_override(" http://proxy:8080 "),
            vec!["proxy:8080"]
        );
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

    #[test]
    fn maps_http_versions_to_reqwest() {
        assert_eq!(reqwest_version(HttpVersion::Http10), Version::HTTP_11);
        assert_eq!(reqwest_version(HttpVersion::Http11), Version::HTTP_11);
        assert_eq!(reqwest_version(HttpVersion::Http2), Version::HTTP_2);
        assert_eq!(
            reqwest_version(HttpVersion::Http2PriorKnowledge),
            Version::HTTP_2
        );
        assert_eq!(reqwest_version(HttpVersion::Http3), Version::HTTP_3);
    }

    #[test]
    fn builds_client_overrides_from_request_fields() {
        let mut request = form_request();
        request.version = Some(HttpVersion::Http2PriorKnowledge);
        request.timeout = Some(Duration::from_secs(10));
        request.connection_timeout = Some(Duration::from_secs(5));
        let overrides = ClientOverrides::from_request(&request);
        assert_eq!(overrides.read_timeout, Some(Duration::from_secs(10)));
        assert_eq!(overrides.connect_timeout, Some(Duration::from_secs(5)));
        assert!(overrides.http2_prior_knowledge);
        assert!(!overrides.http3_prior_knowledge);
        assert!(!overrides.is_empty());

        let plain = form_request();
        assert!(ClientOverrides::from_request(&plain).is_empty());
    }

    #[test]
    fn per_request_timeouts_extend_the_global_total_only() {
        let global = Some(Duration::from_secs(30));
        let overrides = ClientOverrides {
            read_timeout: Some(Duration::from_secs(60)),
            connect_timeout: Some(Duration::from_secs(45)),
            ..ClientOverrides::default()
        };
        assert_eq!(
            effective_total_timeout(global, Some(&overrides)),
            Some(Duration::from_secs(60))
        );

        let shorter = ClientOverrides {
            read_timeout: Some(Duration::from_secs(5)),
            connect_timeout: Some(Duration::from_secs(1)),
            ..ClientOverrides::default()
        };
        assert_eq!(
            effective_total_timeout(global, Some(&shorter)),
            Some(Duration::from_secs(30))
        );

        assert_eq!(effective_total_timeout(None, Some(&shorter)), None);
        assert_eq!(effective_total_timeout(global, None), global);
    }
}
