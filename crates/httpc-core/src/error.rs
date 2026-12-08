//! Error types for httpc-core.

use std::path::PathBuf;

/// Errors produced while parsing, resolving, or executing `.http` files.
#[derive(Debug, thiserror::Error)]
pub enum HttpcError {
    #[error("failed to read {path}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },

    /// A write/create failure. Distinct from [`HttpcError::Io`] so error
    /// chains say "failed to write" instead of "failed to read".
    #[error("failed to write {path}")]
    IoWrite {
        path: PathBuf,
        source: std::io::Error,
    },

    /// A read was refused because the file exceeds the caller's safety
    /// limit (editor buffers, history, session files, settings).
    #[error("{path} is too large to read ({len} bytes; limit {max} bytes)")]
    TooLarge { path: PathBuf, len: u64, max: u64 },

    /// A request-controlled file reference (`< file`, `>>` save target)
    /// resolved outside the caller-provided workspace roots.
    #[error("refusing to {action} {path}: outside the workspace")]
    FileAccessDenied { action: &'static str, path: PathBuf },

    #[error("{path}:{line}: {message}")]
    Parse {
        path: PathBuf,
        line: usize,
        message: String,
    },

    #[error("no requests found in {0}")]
    NoRequests(PathBuf),

    #[error("request not found: {0}")]
    RequestNotFound(String),

    #[error("undefined variable: {{{{{0}}}}} (available: {1})")]
    UndefinedVariable(String, String),

    #[error("multiple environments available ({0}); select one with --env")]
    AmbiguousEnvironment(String),

    #[error("environment not found: {0}")]
    EnvironmentNotFound(String),

    #[error("invalid environment file {path}")]
    EnvParse {
        path: PathBuf,
        source: serde_json::Error,
    },

    /// A directory header-rule file (`.headers.yml|yaml|json|toml`)
    /// failed to parse or validate. Single-line `message` embeds the
    /// parser's line/column when available and always names the file
    /// path through `Display`.
    #[error("invalid headers file {path}: {message}")]
    HeadersFile { path: PathBuf, message: String },

    #[error("invalid variable assignment {0:?}; expected KEY=VALUE")]
    InvalidVarAssignment(String),

    #[error("iteration variable {0:?} must resolve to a JSON array")]
    InvalidIteration(String),

    #[error("invalid dynamic variable {{{{{0}}}}}: {1}")]
    InvalidDynamicVariable(String, String),

    #[error("{path}:{line}: unsupported feature: {feature} (not implemented yet)")]
    Unsupported {
        path: PathBuf,
        line: usize,
        feature: String,
    },

    #[error("cannot extract variable {var:?} from {from:?}: {reason}")]
    Extract {
        var: String,
        from: String,
        reason: String,
    },

    #[error("invalid session file {path}")]
    SessionParse {
        path: PathBuf,
        source: serde_json::Error,
    },

    /// Another process kept the session file locked past the bounded
    /// wait. The caller may retry; an interrupted writer releases the
    /// advisory lock automatically when its handle closes.
    #[error("session file is locked by another process: {path}")]
    SessionLocked { path: PathBuf },

    #[error("invalid header at {path}:{line}: {message}")]
    InvalidHeader {
        path: PathBuf,
        line: usize,
        message: String,
    },

    #[error("invalid method {0:?}")]
    InvalidMethod(String),

    #[error(
        "HTTP/3 is not supported by this build; rebuild with `--cfg reqwest_unstable` \
         or use HTTP/2 or HTTP/1.1"
    )]
    UnsupportedHttpVersion(crate::protocol::HttpVersion),

    /// A request carries `< {% ... %}` / `> {% ... %}` scripts while the
    /// interceptor/script switch is off. Failing closed avoids silently
    /// skipping variable setup or response assertions.
    #[error(
        "{path}:{line}: handler scripts are disabled; enable interceptors in settings \
         or omit --no-interceptor"
    )]
    ScriptsDisabled { path: PathBuf, line: usize },

    #[error("invalid URL {0:?}: {1}")]
    InvalidUrl(String, String),

    /// A WebSocket connection, handshake, or frame operation failed.
    #[error("WebSocket failed: {0}")]
    WebSocket(String),

    /// A `GRAPHQL` request was malformed (missing query or bad JSON).
    #[error("GraphQL request failed: {0}")]
    GraphQl(String),

    #[error("invalid header name {0:?}")]
    InvalidHeaderName(String),

    #[error("invalid header value for {0:?}: {1}")]
    InvalidHeaderValue(String, String),

    /// An interceptor script failed while loading, ordering, or running.
    /// `message` embeds the phase (`load` / `order` / `onRequest` /
    /// `onResponse`) as `"{phase}: {detail}"`; `phase` repeats it as a
    /// structured field for programmatic consumers. A JS throw carries
    /// the parsed call stack in `stack` with the topmost interceptor
    /// frame promoted to `position` — the type stripper preserves line
    /// layout, so positions point at original `.ts` lines. A hook that
    /// returns normally but leaves a field with the wrong type is a
    /// Rust-side validation error instead: it has no JS stack, and
    /// names the field, the expected type, and the actual JSON kind
    /// (for example, `body` must be a string, got object). A failed
    /// in-script `runRequest()` / `resendRequest()` surfaces with a
    /// `runRequest:` / `resendRequest:` prefix followed by the
    /// target-file detail (missing file, unknown request, unresolved
    /// variable, transport failure, …).
    ///
    /// `Display` renders `interceptor {file} failed: {message}` plus
    /// the parsed frames — the same top-down text the raw JS stack
    /// used to produce, so string consumers keep working.
    #[error("interceptor {file} failed: {message}{}", crate::diagnostics::render_stack(.stack))]
    Interceptor {
        file: PathBuf,
        message: String,
        /// `load` / `order` / `onRequest` / `onResponse`, when known.
        phase: Option<String>,
        /// Topmost interceptor-file frame of the JS stack, when a JS
        /// throw provided one.
        position: Option<crate::diagnostics::ScriptPosition>,
        /// Full parsed call stack (internal `<eval>` frames included)
        /// for complete display; empty for Rust-side failures.
        stack: Vec<crate::diagnostics::ScriptFrame>,
    },

    /// An inline `< {% ... %}` / `> {% ... %}` handler script failed.
    /// `message` embeds the phase (`preRequest` / `responseHandler`) as
    /// `"{phase}: {detail}"`; `line` is the 1-based `.http` script line
    /// after stack remapping. `Display` keeps the same stack rendering
    /// as [`Self::Interceptor`].
    #[error("script {path}:{line} failed: {message}{}", crate::diagnostics::render_stack(.stack))]
    Script {
        path: PathBuf,
        line: usize,
        phase: String,
        message: String,
        /// Topmost `.http` frame of the JS stack, when available.
        position: Option<crate::diagnostics::ScriptPosition>,
        /// Full parsed call stack for display; empty for Rust-side
        /// failures and timeouts.
        stack: Vec<crate::diagnostics::ScriptFrame>,
    },

    /// Kept intentionally terse: the transport cause (TLS, DNS,
    /// timeout, …) lives on `source()` and is surfaced by
    /// [`display_chain`], not duplicated here.
    #[error("request failed")]
    Request(#[from] reqwest::Error),
}

/// One-line rendering of `error` plus its full cause chain
/// (`"top: …: root"`), for surfaces that cannot rely on anyhow's
/// `{:#}` (the GUI's error banner). Causes already embedded in a
/// parent's `Display` are skipped so libraries that inline their
/// source never print it twice.
pub fn display_chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut message = error.to_string();
    let mut current = error.source();
    while let Some(cause) = current {
        let text = cause.to_string();
        if !text.is_empty() && !message.contains(&text) {
            message.push_str(": ");
            message.push_str(&text);
        }
        current = cause.source();
    }
    message
}

/// Convenience result alias.
pub type Result<T> = std::result::Result<T, HttpcError>;

/// Serializable view of an error for cross-boundary transport (Tauri
/// command results, script preview reports). The frontend mirrors
/// this shape as `RunErrorDto`; `kind` distinguishes script failures
/// (structured file/phase/position/stack) from everything else.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ErrorInfo {
    /// `interceptor` when a script failed, else `other`.
    pub kind: &'static str,
    /// Human text: `"{phase}: {detail}"` for interceptor errors (no
    /// stack — frames travel separately), the display chain otherwise.
    pub message: String,
    /// Interceptor file that failed, when a script failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// `load` / `order` / `onRequest` / `onResponse`, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// Topmost interceptor-frame position of a JS throw.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<crate::diagnostics::ScriptPosition>,
    /// Full parsed call stack (empty for Rust-side failures).
    pub stack: Vec<crate::diagnostics::ScriptFrame>,
}

impl HttpcError {
    /// The [`ErrorInfo`] view of this error.
    pub fn info(&self) -> ErrorInfo {
        match self {
            HttpcError::Interceptor {
                file,
                message,
                phase,
                position,
                stack,
            } => ErrorInfo {
                kind: "interceptor",
                message: message.clone(),
                file: Some(file.to_string_lossy().into_owned()),
                phase: phase.clone(),
                position: *position,
                stack: stack.clone(),
            },
            HttpcError::Script {
                path,
                line: _,
                phase,
                message,
                position,
                stack,
            } => ErrorInfo {
                kind: "script",
                message: message.clone(),
                file: Some(path.to_string_lossy().into_owned()),
                phase: Some(phase.clone()),
                position: *position,
                stack: stack.clone(),
            },
            other => ErrorInfo {
                kind: "other",
                message: display_chain(other),
                file: None,
                phase: None,
                position: None,
                stack: Vec::new(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_display_is_terse_and_chain_adds_the_cause() {
        let err = HttpcError::Io {
            path: "x.http".into(),
            source: std::io::Error::other("no such file"),
        };
        // Display no longer inlines the source (that duplicated it in
        // chain renderers); the chain carries the full story.
        assert_eq!(err.to_string(), "failed to read x.http");
        assert_eq!(display_chain(&err), "failed to read x.http: no such file");
    }

    #[test]
    fn write_failures_say_write_not_read() {
        let err = HttpcError::IoWrite {
            path: "out/body.json".into(),
            source: std::io::Error::other("access denied"),
        };
        assert_eq!(err.to_string(), "failed to write out/body.json");
        assert_eq!(
            display_chain(&err),
            "failed to write out/body.json: access denied"
        );
    }

    #[test]
    fn causes_embedded_by_parent_display_are_not_printed_twice() {
        #[derive(Debug)]
        struct Wrap(std::io::Error);

        impl std::fmt::Display for Wrap {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "wrapped: {}", self.0)
            }
        }

        impl std::error::Error for Wrap {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.0)
            }
        }

        let chain = display_chain(&Wrap(std::io::Error::other("boom")));
        assert_eq!(chain, "wrapped: boom");
    }
}
