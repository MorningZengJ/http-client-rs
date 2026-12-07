//! Directory-level request/response interceptors.
//!
//! A `.http` file's own directory may contain any number of
//! `*.interceptor.js` / `*.interceptor.ts` files. Every such file
//! applies to every request run from that directory (same-directory
//! scope only — no ancestor walk):
//!
//! ```js
//! export function order() { return 10; }                  // optional
//! export async function onRequest(request) { … }          // optional
//! export async function onResponse(response, request) { … } // optional
//! ```
//!
//! Files execute in ascending `order()` (missing export defaults to
//! `0`, ties break by file name). Scripts may import modules Deno
//! style — `./relative.ts`, `https://…`, `npm:pkg` (esm.sh) — and use
//! the globals `await fetch(url, init)`,
//! `await runRequest(file, nameOrIndex?)` (execute a request from
//! another `.http` file and get its response back — no target
//! interceptors, no `>>` saves, no `>` extraction), and
//! `await resendRequest(request)` (send an arbitrary fully-resolved
//! request object built by the script and get its response back —
//! same no-interceptors/no-saves/no-extraction contract; typically
//! used to re-authenticate and retry the current request from
//! `onResponse`).
//! Any script error or timeout **blocks the request** with the file
//! name and JS stack attached (see
//! [`HttpcError::Interceptor`](crate::HttpcError::Interceptor)).

use std::sync::Arc;

use crate::vars::VarMap;

mod api;
pub mod discover;
mod engine;
pub mod fetcher;
pub mod loader;
mod nested;
pub mod preview;

pub use engine::InterceptorSet;
pub use fetcher::HttpFetcher;
pub use loader::clear_script_cache;
pub use preview::{ScriptPreviewOptions, ScriptPreviewReport, run_script_preview};

/// Live `{{variable}}` view of the current run, read at hook-call time
/// — every `runRequest` call invokes it, so variables extracted
/// mid-`run_all` are visible to later hooks. The read guard is taken
/// and released inside the closure; never hold it across an `.await`.
pub type VarsProvider = Arc<dyn Fn() -> VarMap + Send + Sync>;

/// One `console.*` line emitted by an interceptor script, carried on
/// [`RunResult::logs`](crate::RunResult::logs) to the CLI/GUI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScriptLog {
    /// `log` / `info` / `warn` / `error` / `debug`.
    pub level: String,
    /// Arguments joined with spaces (objects JSON-stringified).
    pub message: String,
    /// Interceptor file that emitted the line, when known.
    pub file: Option<String>,
    /// `load` / `order` / `onRequest` / `onResponse`.
    pub phase: Option<String>,
    /// 1-based call site of the `console.*` call inside the script,
    /// when the engine could attribute a frame to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// 1-based column accompanying [`line`](Self::line).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
}

/// A 1-based line/column position inside a script file — the
/// topmost user frame of a JS failure, or a `console.*` call site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScriptPosition {
    /// 1-based line (maps to the original `.ts` line: the type
    /// stripper preserves line layout).
    pub line: u32,
    /// 1-based column.
    pub column: u32,
}

/// One parsed frame of a JS call stack.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScriptFrame {
    /// Frame file as the engine reported it (absolute interceptor
    /// path, module specifier, or `<eval>` for internal frames).
    pub file: String,
    /// 1-based line.
    pub line: u32,
    /// 1-based column.
    pub column: u32,
    /// Calling function name when the stack line carried one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
}

/// Render parsed frames as conventional stack lines
/// (`    at fn (file:line:col)`, empty when there are none) so
/// `Display` keeps embedding the stack exactly where the raw JS
/// text used to sit.
pub fn render_stack(frames: &[ScriptFrame]) -> String {
    let mut out = String::new();
    for frame in frames {
        out.push('\n');
        out.push_str("    at ");
        match &frame.function {
            Some(function) => {
                out.push_str(function);
                out.push_str(" (");
                out.push_str(&frame.file);
                out.push(':');
                out.push_str(&frame.line.to_string());
                out.push(':');
                out.push_str(&frame.column.to_string());
                out.push(')');
            }
            None => {
                out.push_str(&frame.file);
                out.push(':');
                out.push_str(&frame.line.to_string());
                out.push(':');
                out.push_str(&frame.column.to_string());
            }
        }
    }
    out
}

/// Outcome of one traced script phase execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TraceStatus {
    /// The phase ran to completion.
    Ok,
    /// The phase threw (JS error or Rust-side validation failure).
    Error,
    /// The phase hit its wall-clock budget.
    Timeout,
}

/// Lightweight request/response snapshot at a hook boundary —
/// coordinates and sizes only, never body contents (privacy + size).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TraceSummary {
    /// Present on request-shaped values.
    pub method: Option<String>,
    /// Target URL when the value carried one.
    pub url: Option<String>,
    /// Present on response-shaped values.
    pub status: Option<u16>,
    /// Header count at the boundary.
    pub headers: usize,
    /// Body length in bytes at the boundary.
    pub body_bytes: usize,
}

/// One traced script phase — a row of the GUI/CLI execution timeline.
/// Collected only when [`RunOptions::trace_scripts`](crate::RunOptions::trace_scripts)
/// is on (script preview forces it on).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScriptTrace {
    /// `load` / `order` / `onRequest` / `onResponse`.
    pub phase: String,
    /// Interceptor file that ran, when known.
    pub file: Option<String>,
    pub status: TraceStatus,
    /// Hook wall-clock duration; `None` for load frames (bootstrap
    /// imports all files in one guarded eval — no per-file timer).
    pub elapsed_ms: Option<u64>,
    /// Request/response state at the boundary: what the hook
    /// received on error/timeout, what it produced on success.
    pub summary: Option<TraceSummary>,
}

/// One `client.test()` result from a response handler script.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScriptTest {
    /// Test name passed to `client.test`.
    pub name: String,
    /// Whether the callback completed without throwing.
    pub passed: bool,
    /// Failure message when [`passed`](Self::passed) is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// 1-based `.http` line of the test declaration, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// Outcome of one or more inline handler scripts.
#[derive(Debug, Clone, Default)]
pub(crate) struct ScriptOutcome {
    /// Full `client.global` snapshot after the scripts ran.
    pub globals: VarMap,
    /// Global headers in insertion order.
    pub headers: Vec<(String, String)>,
    /// Per-request variables set by a pre-request script.
    pub request_vars: VarMap,
    /// `client.test` results (response handlers only).
    pub tests: Vec<ScriptTest>,
    /// The script called `client.exit()`.
    pub exited: bool,
}

impl ScriptOutcome {
    /// Merge a later script's snapshot into this one.
    pub(crate) fn merge(&mut self, next: ScriptOutcome) {
        self.globals = next.globals;
        self.headers = next.headers;
        self.request_vars = next.request_vars;
        self.tests.extend(next.tests);
        self.exited = next.exited;
    }
}

/// Whether directory interceptors run for a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InterceptorMode {
    /// Discover, load, and apply `*.interceptor.js|ts` files.
    #[default]
    Enabled,
    /// Skip discovery and loading entirely (no file is even parsed).
    Disabled,
}

impl InterceptorMode {
    /// Map a boolean on/off switch (CLI flag or GUI setting) to the mode.
    pub fn from_enabled(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}
