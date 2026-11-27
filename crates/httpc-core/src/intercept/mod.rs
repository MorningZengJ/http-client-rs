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

pub mod api;
pub mod discover;
mod engine;
pub mod fetcher;
pub mod loader;
mod nested;

pub use engine::InterceptorSet;

/// Live `{{variable}}` view of the current run, read at hook-call time
/// — every `runRequest` call invokes it, so variables extracted
/// mid-`run_all` are visible to later hooks. The read guard is taken
/// and released inside the closure; never hold it across an `.await`.
pub type VarsProvider = Arc<dyn Fn() -> VarMap + Send + Sync>;

/// One `console.*` line emitted by an interceptor script, carried on
/// [`RunResult::logs`](crate::RunResult::logs) to the CLI/GUI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ScriptLog {
    /// `log` / `info` / `warn` / `error` / `debug`.
    pub level: String,
    /// Arguments joined with spaces (objects JSON-stringified).
    pub message: String,
    /// Interceptor file that emitted the line, when known.
    pub file: Option<String>,
    /// `load` / `order` / `onRequest` / `onResponse`.
    pub phase: Option<String>,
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
