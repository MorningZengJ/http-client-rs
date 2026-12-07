//! Request and interceptor-script execution.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use httpc_core::ScriptGlobals;
use httpc_core::facade::error::ErrorInfo;
use httpc_core::facade::intercept::{
    InterceptorMode, ScriptLog, ScriptPreviewOptions, ScriptPreviewReport, ScriptTrace,
    run_script_preview,
};
use httpc_core::facade::run::{
    RunOptions, RunReport, RunResult, parse_var_assignments, run_all_str, run_str,
};
use httpc_core::facade::stream::{
    StreamEvent, StreamHandle, StreamInfo, StreamKind, StreamObserver, StreamObserverHandle,
};
use tauri::Emitter;

use crate::context_cache::ContextCache;
use crate::output_paths;
use crate::path_policy::PathPolicy;
use crate::settings::SettingsStore;

use super::ipc::{IpcError, ensure_allowed, file_access_for, validated_roots};
use super::system::script_cache_dir;

/// Process-scoped `client.global` storage for handler scripts. One
/// instance lives in Tauri app state for the application's lifetime,
/// matching IDEA's "cleared on restart" semantics.
#[derive(Default)]
pub struct ScriptGlobalsState(pub Arc<RwLock<ScriptGlobals>>);

/// Read-only view of the process-scoped `client.global` store.
#[derive(Debug, serde::Serialize)]
pub struct ScriptGlobalsSnapshot {
    variables: std::collections::BTreeMap<String, String>,
    headers: Vec<(String, String)>,
}

#[tauri::command]
pub fn script_globals(state: tauri::State<'_, ScriptGlobalsState>) -> ScriptGlobalsSnapshot {
    let globals = state.0.read().unwrap_or_else(|poison| poison.into_inner());
    ScriptGlobalsSnapshot {
        variables: globals
            .variables
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
        headers: globals.headers.clone(),
    }
}

/// Process-scoped handles for live SSE/WebSocket/GraphQL streams. The
/// Stream tool window uses them to send messages and close connections
/// after the run that created them has finished.
#[derive(Default, Clone)]
pub struct LiveStreamsState(pub Arc<Mutex<HashMap<u64, StreamHandle>>>);

/// Event payload for `stream-event`. Core already serializes
/// message/error/closed; `Opened` is emitted here because only the host
/// side has the handle and the run it belongs to.
#[derive(Clone, serde::Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum LiveStreamEvent {
    Opened {
        id: u64,
        kind: StreamKind,
        name: Option<String>,
        method: String,
        url: String,
        at: u64,
    },
}

/// Forwards core stream events to the webview and keeps the live handles
/// so the panel can write to / close a connection later.
struct TauriStreamObserver {
    app: tauri::AppHandle,
    streams: Arc<Mutex<HashMap<u64, StreamHandle>>>,
}

impl StreamObserver for TauriStreamObserver {
    fn opened(&self, info: &StreamInfo) {
        let event = LiveStreamEvent::Opened {
            id: info.id,
            kind: info.kind,
            name: info.name.clone(),
            method: info.method.clone(),
            url: info.url.clone(),
            at: now_ms(),
        };
        if let Err(error) = self.app.emit("stream-event", event) {
            log::warn!("stream-event emit failed: {error}");
        }
    }

    fn attach(&self, handle: StreamHandle) {
        // A stream that ended before it could be attached has nothing to
        // send/close; do not keep a dead handle around.
        if handle.is_closed() {
            return;
        }
        self.streams
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(handle.info().id, handle);
    }

    fn event(&self, event: StreamEvent) {
        if let StreamEvent::Closed { id, .. } = &event {
            self.streams
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .remove(id);
        }
        if let Err(error) = self.app.emit("stream-event", &event) {
            log::warn!("stream-event emit failed: {error}");
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// Send one text frame on an open WebSocket/GraphQL stream.
#[tauri::command]
pub async fn stream_send(
    id: u64,
    text: String,
    streams: tauri::State<'_, LiveStreamsState>,
) -> Result<(), IpcError> {
    let handle = streams
        .0
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(&id)
        .cloned()
        .ok_or_else(|| IpcError::new("stream_closed", "the stream is not open"))?;
    handle
        .send(text)
        .await
        .map_err(|message| IpcError::new("stream_closed", message))
}

/// Close a live stream. Idempotent: a connection that already ended is
/// not an error (the panel may race with the server).
#[tauri::command]
pub fn stream_close(id: u64, streams: tauri::State<'_, LiveStreamsState>) -> Result<(), IpcError> {
    let handle = streams
        .0
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .remove(&id);
    if let Some(handle) = handle {
        handle.close();
    }
    Ok(())
}

/// Close every live stream. The frontend calls this on startup so a
/// webview reload cannot leave backend connections without a panel
/// (during development hot reload, for example).
#[tauri::command]
pub fn stream_close_all(streams: tauri::State<'_, LiveStreamsState>) {
    let handles: Vec<StreamHandle> = streams
        .0
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .drain()
        .map(|(_, handle)| handle)
        .collect();
    for handle in handles {
        handle.close();
    }
}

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
    /// Optional JSON-array variable to iterate over (requires `all`).
    #[serde(default)]
    pub iterate: Option<String>,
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
    script_globals: tauri::State<'_, ScriptGlobalsState>,
    live_streams: tauri::State<'_, LiveStreamsState>,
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
        iterate,
    } = request;
    let cli_vars = parse_var_assignments(&vars)?;
    let file_path = PathBuf::from(&path);
    let roots = validated_roots(&roots, &settings, &policy)?;
    let mut file_access = file_access_for(&file_path, &roots);
    // Copy just the transport/output-relevant bits before any await; the
    // full AppSettings (including `ignored_dirs`) need not be cloned.
    let (
        exec,
        interceptors,
        output_resolution,
        trace_scripts,
        script_timeout_secs,
        script_exec_enabled,
    ) = {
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
            snapshot.script_timeout_secs.max(1),
            snapshot.script_exec_enabled,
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
        script_globals: Some(Arc::clone(&script_globals.0)),
        stream_observer: Some(StreamObserverHandle::new(TauriStreamObserver {
            app: app.clone(),
            streams: Arc::clone(&live_streams.0),
        })),
        script_timeout: Some(std::time::Duration::from_secs(script_timeout_secs)),
        script_exec_enabled,
        iteration_variable: iterate,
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
