//! Request and interceptor-script execution.

use std::path::PathBuf;

use httpc_core::facade::error::ErrorInfo;
use httpc_core::facade::intercept::{
    InterceptorMode, ScriptLog, ScriptPreviewOptions, ScriptPreviewReport, ScriptTrace,
    run_script_preview,
};
use httpc_core::facade::run::{
    RunOptions, RunReport, RunResult, parse_var_assignments, run_all_str, run_str,
};

use crate::context_cache::ContextCache;
use crate::output_paths;
use crate::path_policy::PathPolicy;
use crate::settings::SettingsStore;

use super::ipc::{IpcError, ensure_allowed, file_access_for, validated_roots};
use super::system::script_cache_dir;

/// Payload of a `run` invocation. Bundled so the command keeps a
/// manageable signature as parameters grow (all field names are single
/// words — identical in JS and Rust).
#[derive(Debug, serde::Deserialize)]
pub struct RunRequest {
    pub path: String,
    pub content: String,
    pub name: Option<String>,
    pub index: Option<usize>,
    pub all: bool,
    pub environment: Option<String>,
    pub vars: Vec<String>,
    /// Mounted workspace roots (absolute paths) — needed to resolve
    /// settings-relative output directories.
    #[serde(default)]
    pub roots: Vec<String>,
}

/// Payload returned by [`run`]: completed results plus the structured
/// first error, if any. A failed run keeps its results-so-far and
/// carries the failed phase's buffered console lines/traces in
/// `pending_*` — they used to die with the error string.
#[derive(serde::Serialize)]
pub struct RunOutcome {
    pub results: Vec<RunResult>,
    /// `None` on success; structured so the frontend can render a
    /// clickable stack instead of parsing free text.
    pub error: Option<ErrorInfo>,
    /// Buffered `console.*` lines not attached to any result.
    pub pending_logs: Vec<ScriptLog>,
    /// Buffered trace records not attached to any result.
    pub pending_traces: Vec<ScriptTrace>,
}

/// Run one request (or every request when `all` is true) from the
/// editor buffer. Selection: `name` wins over `index`; both `None` picks
/// the first request. Returns one result per executed request.
#[tauri::command]
pub async fn run(
    request: RunRequest,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
    cache: tauri::State<'_, ContextCache>,
    app: tauri::AppHandle,
) -> Result<RunOutcome, IpcError> {
    ensure_allowed(&request.path, "read", &settings, &policy)?;
    let RunRequest {
        path,
        content,
        name,
        index,
        all,
        environment,
        vars,
        roots,
    } = request;
    let cli_vars = parse_var_assignments(&vars)?;
    let file_path = PathBuf::from(&path);
    let roots = validated_roots(&roots, &settings, &policy)?;
    let mut file_access = file_access_for(&file_path, &roots);
    // Copy just the transport/output-relevant bits before any await; the
    // full AppSettings (including `ignored_dirs`) need not be cloned.
    let (exec, interceptors, output_resolution, trace_scripts) = {
        let snapshot = settings.snapshot();
        let interceptors = InterceptorMode::from_enabled(snapshot.interceptors_enabled);
        let resolution = snapshot.response_output.enabled.then(|| {
            output_paths::resolve_output_dir(&snapshot.response_output, &file_path, &roots)
        });
        (
            snapshot.exec_options(),
            interceptors,
            resolution,
            snapshot.script_debug,
        )
    };
    // The configured output directory is an approved target: it was
    // validated by `save_settings` or granted by the folder picker.
    if let Some(Ok(Some(dir))) = &output_resolution {
        file_access.read_roots.push(dir.clone());
        file_access.write_roots.push(dir.clone());
    }
    // A bad relative path is a warning, not a failed run: skip the save
    // and let the frontend surface `auto_save_error`.
    let (auto_save, auto_save_dir, output_error) = match output_resolution {
        None => (false, None, None),
        Some(Ok(dir)) => (true, dir, None),
        Some(Err(error)) => (false, None, Some(error)),
    };
    let options = RunOptions {
        env_name: environment,
        cli_vars,
        // Timeout, TLS policy and proxy come from settings — a
        // snapshot taken before any await, so later saves don't race.
        exec,
        interceptors,
        script_cache_dir: Some(script_cache_dir(&app)?),
        // Response output is opt-in (Settings → Workspace); the
        // frontend inserts the matching `<>` references into the buffer.
        auto_save,
        auto_save_dir,
        trace_scripts,
        file_access: Some(file_access),
    };

    let report = if all {
        run_all_str(&content, &file_path, &options).await
    } else {
        run_str(&content, &file_path, name.as_deref(), index, &options).await
    };
    // `>` extraction writes session values; editor diagnostics and
    // navigation must see them on the next call.
    cache.clear();
    let RunReport {
        mut results,
        error,
        pending_logs,
        pending_traces,
    } = report;
    if let Some(error) = output_error {
        for result in &mut results {
            if result.auto_save_error.is_none() {
                result.auto_save_error = Some(error.clone());
            }
        }
    }
    Ok(RunOutcome {
        results,
        error: error.map(|error| error.info()),
        pending_logs,
        pending_traces,
    })
}

/// Payload for [`run_script`].
#[derive(serde::Deserialize)]
pub struct ScriptRunRequest {
    /// Absolute path of the `*.interceptor.js|ts` file to run alone.
    pub script_path: String,
    /// Optional `.http` context supplying variables and the request
    /// the hooks see; `None` uses a synthetic default request.
    pub http_path: Option<String>,
    /// `### name` selection into `http_path` (wins over index).
    pub request_name: Option<String>,
    /// 0-based selection into `http_path` when no name is given.
    pub request_index: Option<usize>,
    pub environment: Option<String>,
    /// Run `onResponse` with a synthetic 200 JSON response after
    /// `onRequest`.
    pub synthetic_response: bool,
    /// Mounted workspace roots; `runRequest` targets reached from the
    /// preview obey the same file-access policy as a normal run.
    #[serde(default)]
    pub roots: Vec<String>,
}

/// Run one interceptor script standalone — load, `order()`,
/// `onRequest()`, optional synthetic `onResponse()` — **without
/// sending the request under test**. Traces are always on; in-script
/// network calls (`fetch` / `runRequest` / `resendRequest`) stay live.
#[tauri::command]
pub async fn run_script(
    request: ScriptRunRequest,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
    app: tauri::AppHandle,
) -> Result<ScriptPreviewReport, IpcError> {
    ensure_allowed(&request.script_path, "read", &settings, &policy)?;
    if let Some(http_path) = request.http_path.as_deref() {
        ensure_allowed(http_path, "read", &settings, &policy)?;
    }
    // Nested `runRequest` targets resolve like a normal run: the
    // workspace roots plus the context file's own directory. Without
    // this the preview would read files a run refuses.
    let roots = validated_roots(&request.roots, &settings, &policy)?;
    let context_path = request
        .http_path
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(&request.script_path));
    let file_access = file_access_for(&context_path, &roots);
    let options = {
        let snapshot = settings.snapshot();
        ScriptPreviewOptions {
            http_path: request.http_path.as_deref().map(PathBuf::from),
            request_name: request.request_name,
            request_index: request.request_index,
            env_name: request.environment,
            synthetic_response: request.synthetic_response,
            exec: snapshot.exec_options(),
            script_cache_dir: Some(script_cache_dir(&app)?),
            file_access: Some(file_access),
        }
    };
    Ok(run_script_preview(&PathBuf::from(&request.script_path), &options).await)
}
