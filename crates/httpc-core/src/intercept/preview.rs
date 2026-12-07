//! Standalone interceptor-script runs — the GUI "Run script" flow.
//!
//! Executes one `*.interceptor.js|ts` file's hooks against a real or
//! synthetic request **without sending the request under test**, so a
//! script can be debugged in isolation. In-script network calls
//! (`fetch` / `runRequest` / `resendRequest`) stay live: they are
//! explicit script behavior (a login retry is part of what's being
//! tested), bounded by `ExecOptions::timeout`.
//!
//! Tracing is forced on for previews — the whole point is seeing the
//! execution timeline.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::error::{ErrorInfo, HttpcError, Result};
use crate::exec::{ExecOptions, ExecResponse};
use crate::intercept::fetcher::fetcher_for;
use crate::intercept::{InterceptorMode, InterceptorSet, ScriptLog, ScriptTrace, VarsProvider};
use crate::parser::HttpRequest;
use crate::resolve;
use crate::vars::VarMap;
use crate::{RunOptions, parser};

/// Options for [`run_script_preview`].
#[derive(Debug, Clone, Default)]
pub struct ScriptPreviewOptions {
    /// `.http` file supplying variables and (optionally) the request
    /// under test; `None` = synthetic default request and no
    /// variables.
    pub http_path: Option<PathBuf>,
    /// `### name` selection into `http_path` (wins over index, same
    /// rule as a normal run).
    pub request_name: Option<String>,
    /// 0-based selection into `http_path` when no name is given.
    pub request_index: Option<usize>,
    /// Environment name when `http_path` has several environments.
    pub env_name: Option<String>,
    /// Run `onResponse` with a synthetic 200 JSON response after
    /// `onRequest` succeeds.
    pub synthetic_response: bool,
    /// Transport options for in-script network calls.
    pub exec: ExecOptions,
    /// Disk cache root for interceptor online modules / TS output.
    pub script_cache_dir: Option<PathBuf>,
    /// Request-controlled file access for nested `runRequest` targets.
    /// `None` keeps the core/CLI behavior (unrestricted); the GUI passes
    /// the same workspace policy as a normal run so a preview cannot
    /// read files a run would refuse.
    pub file_access: Option<crate::FileAccessPolicy>,
}

/// Everything a standalone script run produced — the console pane's
/// data model.
#[derive(Debug, serde::Serialize)]
pub struct ScriptPreviewReport {
    /// `console.*` lines from every phase that ran.
    pub logs: Vec<ScriptLog>,
    /// Hook lifecycle records (load / order / onRequest /
    /// onResponse-as-run).
    pub traces: Vec<ScriptTrace>,
    /// First fatal error, structured like a normal run's.
    pub error: Option<ErrorInfo>,
    /// Request after `onRequest` — `None` when that phase failed or
    /// never ran.
    pub request_after: Option<HttpRequest>,
    /// Response after the synthetic `onResponse` — `None` unless
    /// `synthetic_response` was requested and the phase succeeded.
    pub response_after: Option<ExecResponse>,
    /// Wall-clock duration of the whole preview.
    pub duration_ms: u64,
}

/// Run one interceptor script standalone: load → `order()` →
/// `onRequest()` (real or synthetic request) → optional synthetic
/// `onResponse()`. Never sends the request under test.
pub async fn run_script_preview(
    script: &Path,
    options: &ScriptPreviewOptions,
) -> ScriptPreviewReport {
    let started = Instant::now();
    let script = std::path::absolute(script).unwrap_or_else(|_| script.to_path_buf());

    // Anchor for relative `runRequest` targets: the `.http` file when
    // given, else the script file itself — `resolve_path` joins
    // against the base's *parent*, so a file path keeps the anchor
    // directory = the script's own directory.
    let anchor = options.http_path.clone().unwrap_or_else(|| script.clone());

    let (vars_map, request) = match build_context(options) {
        Ok(context) => context,
        Err(error) => {
            return finished(started, Vec::new(), Vec::new(), Some(error), None, None);
        }
    };
    let vars: VarsProvider = Arc::new(move || vars_map.clone());

    let fetcher = match fetcher_for(&options.exec) {
        Ok(fetcher) => fetcher,
        Err(error) => {
            return finished(started, Vec::new(), Vec::new(), Some(error), None, None);
        }
    };

    let run_options = RunOptions {
        env_name: options.env_name.clone(),
        exec: options.exec.clone(),
        // The preview IS the interceptor run — the directory toggle
        // must not silently disable the file being debugged.
        interceptors: InterceptorMode::Enabled,
        script_cache_dir: options.script_cache_dir.clone(),
        trace_scripts: true,
        // Preview hooks may call `runRequest`; those nested parses must
        // obey the caller's file-access policy, not the core default.
        file_access: options.file_access.clone(),
        ..RunOptions::default()
    };

    let set = match InterceptorSet::prepare_files(vec![script], anchor, &run_options, fetcher, vars)
        .await
    {
        Ok(set) => set,
        // Load/order failure: the engine was never built, so there
        // are no buffers to drain — the error itself is the story.
        Err(error) => {
            return finished(started, Vec::new(), Vec::new(), Some(error), None, None);
        }
    };

    let request_after = match set.on_request(request).await {
        Ok(request) => request,
        Err(error) => return failed_with_engine(started, &set, error),
    };

    let response_after = if options.synthetic_response {
        let synthetic = synthetic_response(&request_after);
        match set.on_response(&request_after, synthetic).await {
            Ok(response) => Some(response),
            Err(error) => return failed_with_engine(started, &set, error),
        }
    } else {
        None
    };

    finished(
        started,
        set.take_logs(),
        set.take_traces(),
        None,
        Some(request_after),
        response_after,
    )
}

/// Variables + the request under test: selected from `http_path`
/// with `{{variables}}` applied, or a synthetic default.
fn build_context(options: &ScriptPreviewOptions) -> Result<(VarMap, HttpRequest)> {
    let Some(http_path) = &options.http_path else {
        return Ok((VarMap::new(), synthetic_request()));
    };
    let content = std::fs::read_to_string(http_path).map_err(|source| HttpcError::Io {
        path: http_path.clone(),
        source,
    })?;
    let file = parser::parse_str(&content, http_path)?;
    let request = file
        .select(options.request_name.as_deref(), options.request_index)?
        .clone();
    // Match `run_one`'s pipeline so the preview shows hooks the exact
    // request that would go out, headers included.
    let resolution = resolve::load_resolution(http_path, options.env_name.as_deref())?;
    let request = resolve::resolve_request(&request, &resolution.vars, &resolution.headers)?;
    Ok((resolution.vars, request))
}

/// Neutral request used when no `.http` context is supplied.
fn synthetic_request() -> HttpRequest {
    HttpRequest {
        name: Some("preview".into()),
        method: "GET".into(),
        url: "https://example.com/".into(),
        headers: vec![("Accept".into(), "application/json".into())],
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
    }
}

/// Placeholder 200 the response hooks see when `synthetic_response`
/// is on — parseable JSON so `response.json()` works.
fn synthetic_response(request: &HttpRequest) -> ExecResponse {
    ExecResponse {
        status: 200,
        reason: "OK".into(),
        url: request.url.clone(),
        headers: vec![("content-type".into(), "application/json".into())],
        body: b"{}".to_vec(),
        elapsed: Duration::from_millis(0),
    }
}

fn failed_with_engine(
    started: Instant,
    set: &InterceptorSet,
    error: HttpcError,
) -> ScriptPreviewReport {
    finished(
        started,
        set.take_logs(),
        set.take_traces(),
        Some(error),
        None,
        None,
    )
}

fn finished(
    started: Instant,
    logs: Vec<ScriptLog>,
    traces: Vec<ScriptTrace>,
    error: Option<HttpcError>,
    request_after: Option<HttpRequest>,
    response_after: Option<ExecResponse>,
) -> ScriptPreviewReport {
    ScriptPreviewReport {
        logs,
        traces,
        error: error.map(|error| error.info()),
        request_after,
        response_after,
        duration_ms: started.elapsed().as_millis() as u64,
    }
}
