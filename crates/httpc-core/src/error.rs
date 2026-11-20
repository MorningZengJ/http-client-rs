//! Error types for httpc-core.

use std::path::PathBuf;

/// Errors produced while parsing, resolving, or executing `.http` files.
#[derive(Debug, thiserror::Error)]
pub enum HttpcError {
    #[error("failed to read {path}: {source}")]
    Io {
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

    #[error("invalid environment file {path}: {source}")]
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

    #[error("invalid session file {path}: {source}")]
    SessionParse {
        path: PathBuf,
        source: serde_json::Error,
    },

    #[error("invalid request line at {path}:{line}: {message}")]
    InvalidRequestLine {
        path: PathBuf,
        line: usize,
        message: String,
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

    #[error("request failed: {0}")]
    Request(#[from] reqwest::Error),
}

/// Convenience result alias.
pub type Result<T> = std::result::Result<T, HttpcError>;
