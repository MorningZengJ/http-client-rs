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

    #[error("invalid variable assignment {0:?}; expected KEY=VALUE")]
    InvalidVarAssignment(String),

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

    #[error("invalid header at {path}:{line}: {message}")]
    InvalidHeader {
        path: PathBuf,
        line: usize,
        message: String,
    },

    #[error("invalid method {0:?}")]
    InvalidMethod(String),

    #[error("invalid URL {0:?}: {1}")]
    InvalidUrl(String, String),

    #[error("invalid header name {0:?}")]
    InvalidHeaderName(String),

    #[error("invalid header value for {0:?}: {1}")]
    InvalidHeaderValue(String, String),

    /// An interceptor script failed while loading, ordering, or running.
    /// `message` embeds the phase (`load` / `order` / `onRequest` /
    /// `onResponse`). A JS throw or timeout also carries the JS error and
    /// its stack — the type stripper preserves line layout, so stacks
    /// point at original `.ts` lines. A hook that returns normally but
    /// leaves a field with the wrong type is a Rust-side validation error
    /// instead: it has no JS stack, and names the field, the expected
    /// type, and the actual JSON kind (for example, `body` must be a
    /// string, got object). A failed in-script `runRequest()` /
    /// `resendRequest()` surfaces with a `runRequest:` / `resendRequest:`
    /// prefix followed by the target-file detail (missing file, unknown
    /// request, unresolved variable, transport failure, …).
    #[error("interceptor {file} failed: {message}")]
    Interceptor {
        file: PathBuf,
        message: String,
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
