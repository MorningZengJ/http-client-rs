use std::path::PathBuf;
use std::time::Duration;

use crate::HttpcError;
use crate::error::Result;

pub use crate::protocol::HttpVersion;

/// Per-request flags parsed from `# @name` directive comments.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct RequestFlags {
    /// `# @no-redirect` — do not follow redirects for this request.
    pub no_redirect: bool,
    /// `# @no-cookie-jar` — do not reuse stored cookies.
    pub no_cookie_jar: bool,
    /// `# @no-auto-encoding` — send the body exactly as written.
    pub no_auto_encoding: bool,
    /// `# @no-log` — do not record this request in the GUI history.
    pub no_log: bool,
}

/// A `>>` / `>>!` response-save directive.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SaveTarget {
    /// Destination path; may contain `{{variables}}` and
    /// `{{$historyFolder}}`. Relative paths resolve against the `.http`
    /// file's directory.
    pub path: String,
    /// `>>!` — overwrite an existing file. `>>` skips existing files.
    pub force: bool,
}

/// A `> name = source` variable-extraction rule: after the response
/// arrives, `source` is evaluated and the value is stored as `name` for
/// subsequent requests (see the session module).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ExtractRule {
    /// Variable name to set.
    pub name: String,
    /// Where to read the value from: `json.path.to.value`,
    /// `header.Header-Name`, or `body`.
    pub source: String,
}

/// Which side of the request a handler script runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScriptKind {
    PreRequest,
    ResponseHandler,
}

/// One handler script attached to a request. Inline source keeps the
/// original `.http` line so JS stacks can be mapped back to the editor.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum ScriptSource {
    Inline {
        /// Text between `{%` and `%}`. The opener line's remainder is
        /// the first source line, so JS line numbers map 1:1 to `.http`
        /// lines once the wrapper offset is applied.
        source: String,
        /// 1-based line of the opening `<` / `>` line.
        line: usize,
    },
    /// External JavaScript handler: `< scripts/pre.js` / `> scripts/post.js`.
    File {
        /// Path relative to the `.http` file.
        path: String,
        /// 1-based line of the directive in the `.http` file.
        line: usize,
    },
}

/// Per-request proxy override from `# @proxy <url>` / `# @no-proxy`.
///
/// `None` on [`HttpRequest`] keeps the run-wide proxy setting. A manual
/// value is resolved after `{{variable}}` substitution and accepts
/// `http://`, `https://`, `socks5://`, or a bare `host:port`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RequestProxy {
    /// `# @no-proxy` or `# @proxy direct` — bypass every proxy setting.
    Direct,
    /// Use this proxy regardless of the run-wide setting.
    Manual(String),
}

/// Serialize for history/UI without leaking proxy credentials. The
/// execution path keeps the resolved URL in memory; only the serialized
/// request (and therefore `RunResult`/history) is redacted.
impl serde::Serialize for RequestProxy {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeStruct;
        match self {
            Self::Direct => {
                let mut state = serializer.serialize_struct("RequestProxy", 1)?;
                state.serialize_field("kind", "direct")?;
                state.end()
            }
            Self::Manual(url) => {
                let mut state = serializer.serialize_struct("RequestProxy", 2)?;
                state.serialize_field("kind", "manual")?;
                state.serialize_field("url", &redact_proxy_url(url))?;
                state.end()
            }
        }
    }
}

/// Strip userinfo from a proxy URL for display. An unparseable value is
/// replaced entirely — a malformed URL may still contain a password.
fn redact_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let normalized = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let Ok(mut url) = reqwest::Url::parse(&normalized) else {
        return "<invalid proxy URL>".to_string();
    };
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.to_string()
}

/// A single request parsed from a `.http` file. Values may still contain
/// unresolved `{{variable}}` placeholders.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HttpRequest {
    /// Name given after `###`, if any.
    pub name: Option<String>,
    /// HTTP method (uppercased when alphabetic).
    pub method: String,
    /// Request URL, possibly containing `{{variables}}`.
    pub url: String,
    /// Headers in file order; values may contain `{{variables}}`.
    pub headers: Vec<(String, String)>,
    /// Raw body text after the header block, if present.
    pub body: Option<String>,
    /// 1-based line number of the request line, for error messages.
    pub line: usize,
    /// Directives (`@no-redirect`, …) parsed from comments.
    pub flags: RequestFlags,
    /// `>>` response-save targets.
    pub save_targets: Vec<SaveTarget>,
    /// `> name = source` extraction rules for subsequent requests.
    pub extract: Vec<ExtractRule>,
    /// Requested HTTP protocol version from the request line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<HttpVersion>,
    /// `@timeout` — read timeout for new packets on established
    /// connections. `None` keeps the run-wide option.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout: Option<Duration>,
    /// `@connection-timeout` — timeout for establishing a connection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection_timeout: Option<Duration>,
    /// `@proxy` / `@no-proxy` — per-request override of the run-wide
    /// proxy. `None` inherits the run setting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy: Option<RequestProxy>,
    /// `< {% ... %}` scripts, executed before variable substitution.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pre_scripts: Vec<ScriptSource>,
    /// `> {% ... %}` scripts, executed after the response arrives.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub response_scripts: Vec<ScriptSource>,
}

/// All requests parsed from one `.http` file.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct HttpFile {
    pub path: PathBuf,
    pub requests: Vec<HttpRequest>,
    /// In-place `@name = value` definitions; file-scoped and available
    /// to every request in this file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub file_variables: Vec<(String, String)>,
    /// File-level `={% ... %}` / `= path.js` common block. Its imports
    /// are shared with every pre-request/response script in the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub common_script: Option<ScriptSource>,
}

impl HttpFile {
    /// Select a request by name (first match), then by 0-based index, then
    /// the first request when neither is given.
    pub fn select(&self, name: Option<&str>, index: Option<usize>) -> Result<&HttpRequest> {
        if let Some(name) = name {
            return self
                .requests
                .iter()
                .find(|r| r.name.as_deref() == Some(name))
                .ok_or_else(|| HttpcError::RequestNotFound(format!("name {name:?}")));
        }
        if let Some(index) = index {
            return self
                .requests
                .get(index)
                .ok_or_else(|| HttpcError::RequestNotFound(format!("index {index}")));
        }
        self.requests
            .first()
            .ok_or_else(|| HttpcError::NoRequests(self.path.clone()))
    }
}

/// One parsed request plus the source line where its header section ends.
/// Editor previews anchor view zones after that line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RequestBlock {
    pub(crate) request: HttpRequest,
    /// 1-based line of the last explicit header; the request line when the
    /// block declares no headers.
    pub(crate) header_end_line: usize,
    /// In-place variables declared before this block's request line.
    pub(crate) file_variables: Vec<(String, String)>,
}
