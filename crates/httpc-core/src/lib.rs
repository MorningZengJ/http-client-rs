//! httpc-core: parse and execute IDEA-style `.http` request files.
//!
//! The crate is organized as small, independently usable pieces so a CLI,
//! GUI, or editor integration can share the same pipeline:
//!
//! 1. [`parser`] — turn `.http` text into [`parser::HttpRequest`]s.
//! 2. Environment files — load `http-client.env.json` /
//!    `http-client.private.env.json` with directory-scoped private
//!    isolation (see [`facade::run::load_environments`]).
//! 3. Sessions — persist variables extracted by `> name = source` rules
//!    across runs (request chaining).
//! 4. Variables — resolve `{{variable}}` placeholders
//!    ([`facade::editor::substitute`]).
//! 5. [`exec`] — send the request with reqwest.
//!
//! [`facade`] is the stable surface for external consumers; internal
//! modules are private so the pipeline can evolve. Its `run` group
//! orchestrates parse → env → session → vars → exec:
//! [`facade::run::run_file`] executes one request;
//! [`facade::run::run_all`] executes every request in a file
//! sequentially, letting extracted variables flow forward.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use crate::exec::{ExecOptions, ExecResponse};
use crate::parser::HttpRequest;
use crate::vars::VarMap;

mod analyze;
mod chain;
mod context;
mod crypto;
mod dom;
mod env;
mod error;
pub mod exec;
pub mod facade;
mod faker;
mod fs_io;
mod header_positions;
mod header_rules;
mod intercept;
mod navigate;
pub mod parser;
mod paths;
mod resolve;
mod script;
mod session;
mod shell;
#[cfg(test)]
mod test_support;
mod text;
mod text_stream;
mod vars;
mod websocket;
mod workspace;
mod xml;
mod xpath;

pub use chain::{
    RunReport, context_vars, context_vars_union, run_all, run_all_str, run_file, run_str,
};
pub use error::{ErrorInfo, HttpcError, display_chain};
pub use script::ScriptGlobals;
pub use text_stream::StreamObserverHandle;

/// Optional filesystem allowlist for request-controlled file references.
///
/// The CLI leaves [`RunOptions::file_access`] as `None` (unrestricted).
/// The GUI builds it from the mounted workspace roots plus the `.http`
/// file's own directory, so a malicious `.http` cannot read or write
/// arbitrary files through `< file` / `>>` directives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileAccessPolicy {
    /// Directories a request may read `< file` references from.
    pub read_roots: Vec<PathBuf>,
    /// Directories a request may write `>>` / `>>!` targets to.
    pub write_roots: Vec<PathBuf>,
}

/// High-level options for [`run_file`] / [`run_all`].
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    /// Environment name; auto-selected when the file set has exactly one.
    pub env_name: Option<String>,
    /// CLI-level variable overrides (highest precedence).
    pub cli_vars: VarMap,
    /// Transport options.
    pub exec: ExecOptions,
    /// Whether directory interceptors (`*.interceptor.js|ts`) run.
    /// Defaults to [`intercept::InterceptorMode::Enabled`].
    pub interceptors: intercept::InterceptorMode,
    /// Disk cache root for interceptor online modules and TS output;
    /// `None` keeps any caching in-memory only (CLI one-shots).
    pub script_cache_dir: Option<PathBuf>,
    /// Optional allowlist for `< file` body references and `>>` save
    /// targets. `None` = unrestricted (CLI). The GUI supplies the mounted
    /// workspace roots plus the `.http` file's own directory.
    pub file_access: Option<FileAccessPolicy>,
    /// Auto-save every response body beside the `.http` file as
    /// `YYYY-MM-DDTHHMMSS.<status>.<ext>` (local wall clock) after a
    /// successful run. GUI-only; the CLI keeps `>>` as its only save
    /// channel (default `false`).
    pub auto_save: bool,
    /// Directory for auto-saved bodies; `None` keeps them beside the
    /// `.http` file. The caller resolves settings-relative paths to an
    /// absolute directory. A missing directory is created on demand.
    /// A relative value falls back to the `.http` file's directory.
    pub auto_save_dir: Option<PathBuf>,
    /// Emit [`intercept::ScriptTrace`] hook-lifecycle records into
    /// [`RunResult::traces`] (CLI `--script-debug`, GUI script-debug
    /// setting; script preview forces it on). Off by default so runs
    /// that don't debug stay lean in memory and `history.json`.
    pub trace_scripts: bool,
    /// Process-scoped `client.global` store shared by handler scripts.
    /// `None` gives each run a fresh store (CLI one-shots and tests);
    /// the GUI injects its app-level store so values survive separate
    /// runs until the application exits, matching IDEA.
    pub script_globals: Option<Arc<RwLock<ScriptGlobals>>>,
    /// Optional recipient of live SSE/NDJSON/WebSocket/GraphQL events.
    /// The GUI injects one so its Stream panel can display messages while
    /// they arrive; an observed stream is handed to the observer, which
    /// may keep it open after the response handler ends. `None` keeps the
    /// transport silent and closes unread streams with the run.
    pub stream_observer: Option<StreamObserverHandle>,
    /// Wall-clock budget per inline handler script. `None` uses the
    /// 30-second default. Interceptors keep their own 5-second budget.
    pub script_timeout: Option<std::time::Duration>,
    /// Allow handler scripts to execute shell commands. **Off by default.**
    /// This is a separate high-risk opt-in: enabling interceptors does not
    /// enable shell execution.
    pub script_exec_enabled: bool,
    /// Run every request once per element of this variable's JSON array
    /// (IDEA collection iteration). `None` runs each request once.
    pub iteration_variable: Option<String>,
}

/// A file written by a `>>` directive.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SavedFile {
    pub path: PathBuf,
    /// `false` when an existing file was kept because `>>` was used
    /// without `!`.
    pub written: bool,
}

/// Result of running one request.
#[derive(Debug, serde::Serialize)]
pub struct RunResult {
    /// Environment that was selected, if any.
    pub selected_environment: Option<String>,
    /// The request after variable substitution.
    pub request: HttpRequest,
    /// The HTTP response.
    pub response: ExecResponse,
    /// Files written by `>>` / `>>!` directives.
    pub saved: Vec<SavedFile>,
    /// Body written by [`RunOptions::auto_save`] this run; `None` when
    /// auto-save is off (CLI) or the option is disabled.
    pub auto_saved: Option<SavedFile>,
    /// Why the automatic body save failed, if it did. Automatic saving
    /// is best-effort: the response is still returned and the caller
    /// surfaces this as a warning. `None` when nothing was attempted
    /// or the write succeeded.
    pub auto_save_error: Option<String>,
    /// `console.*` lines emitted by interceptors for this request
    /// (the prepare/`order` phase lands on the first result).
    pub logs: Vec<intercept::ScriptLog>,
    /// Traced hook lifecycle records for this request when
    /// [`RunOptions::trace_scripts`] was on (prepare/`order` records
    /// land on the first result, like `logs`). Always serialized;
    /// history entries written before tracing existed simply lack the
    /// field on the frontend, which treats it as optional.
    pub traces: Vec<intercept::ScriptTrace>,
    /// `client.test()` results from `> {% ... %}` response handlers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<intercept::ScriptTest>,
}
