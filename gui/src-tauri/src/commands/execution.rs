//! Request and interceptor-script execution.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use httpc_core::facade::error::ErrorInfo;
use httpc_core::facade::intercept::{
    InterceptorMode, ScriptLog, ScriptPreviewOptions, ScriptPreviewReport, ScriptTrace,
    run_script_preview,
};
use httpc_core::facade::run::ScriptGlobals;
use httpc_core::facade::run::{
    RunOptions, RunReport, RunResult, parse_var_assignments, run_all_str, run_str,
};
use httpc_core::facade::stream::{
    StreamEvent, StreamHandle, StreamInfo, StreamKind, StreamObserver, StreamObserverHandle,
};
use tauri::Emitter;

use crate::context_cache::ContextCache;
use crate::header_rules_cache::HeaderRulesCache;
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
    snapshot_globals(&globals)
}

fn snapshot_globals(globals: &ScriptGlobals) -> ScriptGlobalsSnapshot {
    ScriptGlobalsSnapshot {
        variables: globals
            .variables
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
        headers: globals.headers.as_ref().clone(),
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
#[derive(Debug, serde::Serialize)]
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
// Tauri exposes every parameter as an IPC field; bundling them into a
// struct would change the frontend payload shape.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn run(
    request: RunRequest,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
    cache: tauri::State<'_, ContextCache>,
    rules_cache: tauri::State<'_, HeaderRulesCache>,
    script_globals: tauri::State<'_, ScriptGlobalsState>,
    live_streams: tauri::State<'_, LiveStreamsState>,
    app: tauri::AppHandle,
) -> Result<RunOutcome, IpcError> {
    let observer = StreamObserverHandle::new(TauriStreamObserver {
        app: app.clone(),
        streams: Arc::clone(&live_streams.0),
    });
    run_inner(
        request,
        &settings,
        &policy,
        &cache,
        &rules_cache,
        Arc::clone(&script_globals.0),
        script_cache_dir(&app)?,
        Some(observer),
    )
    .await
}

/// Body of [`run`] with the Tauri handles resolved, so tests can drive
/// the full command path (settings snapshot, path policy, auto-save,
/// script globals) without a runtime.
#[allow(clippy::too_many_arguments)]
async fn run_inner(
    request: RunRequest,
    settings: &SettingsStore,
    policy: &PathPolicy,
    cache: &ContextCache,
    rules_cache: &HeaderRulesCache,
    script_globals: Arc<RwLock<ScriptGlobals>>,
    script_cache_dir: PathBuf,
    stream_observer: Option<StreamObserverHandle>,
) -> Result<RunOutcome, IpcError> {
    ensure_allowed(&request.path, "read", settings, policy)?;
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
    let roots = validated_roots(&roots, settings, policy)?;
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
        script_cache_dir: Some(script_cache_dir),
        // Response output is opt-in (Settings → Workspace); the
        // frontend inserts the matching `<>` references into the buffer.
        auto_save,
        auto_save_dir,
        trace_scripts,
        file_access: Some(file_access),
        script_globals: Some(script_globals),
        stream_observer,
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
    // Scripts may rewrite `.headers.*` files; never serve a stale cascade.
    rules_cache.clear();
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
    run_script_inner(request, &settings, &policy, script_cache_dir(&app)?).await
}

/// Body of [`run_script`] with the app handle resolved; see [`run_inner`].
async fn run_script_inner(
    request: ScriptRunRequest,
    settings: &SettingsStore,
    policy: &PathPolicy,
    script_cache_dir: PathBuf,
) -> Result<ScriptPreviewReport, IpcError> {
    ensure_allowed(&request.script_path, "read", settings, policy)?;
    if let Some(http_path) = request.http_path.as_deref() {
        ensure_allowed(http_path, "read", settings, policy)?;
    }
    // Nested `runRequest` targets resolve like a normal run: the
    // workspace roots plus the context file's own directory. Without
    // this the preview would read files a run refuses.
    let roots = validated_roots(&request.roots, settings, policy)?;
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
            script_cache_dir: Some(script_cache_dir),
            file_access: Some(file_access),
        }
    };
    Ok(run_script_preview(&PathBuf::from(&request.script_path), &options).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::test_support::temp_workspace;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Serve `bodies` in order over one-shot HTTP/1.1 connections.
    fn serve(bodies: Vec<&'static str>) -> (u16, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let port = listener.local_addr().expect("local addr").port();
        let handle = std::thread::spawn(move || {
            for body in bodies {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        (port, handle)
    }

    /// Settings file with the proxy disabled so tests never depend on
    /// the machine's system proxy.
    fn settings_at(dir: &std::path::Path, extra: &str) -> SettingsStore {
        let path = dir.join("settings.toml");
        std::fs::write(&path, format!("[proxy]\nmode = \"direct\"\n{extra}")).unwrap();
        SettingsStore::open(path)
    }

    fn request_for(dir: &std::path::Path, content: String) -> RunRequest {
        RunRequest {
            path: dir.join("api.http").to_string_lossy().into_owned(),
            content,
            name: None,
            index: None,
            all: false,
            environment: None,
            vars: Vec::new(),
            iterate: None,
            roots: Vec::new(),
        }
    }

    #[tokio::test]
    async fn run_inner_executes_a_single_request() {
        let dir = temp_workspace("run-single");
        let (port, server) = serve(vec!["hello"]);
        let settings = settings_at(&dir, "");
        let policy = PathPolicy::default();
        policy.grant(&dir);
        let globals = Arc::new(RwLock::new(ScriptGlobals::default()));

        let outcome = run_inner(
            request_for(&dir, format!("GET http://127.0.0.1:{port}/ok\n")),
            &settings,
            &policy,
            &ContextCache::default(),
            &HeaderRulesCache::default(),
            globals,
            dir.join("cache"),
            None,
        )
        .await
        .expect("run succeeds");

        assert!(outcome.error.is_none());
        assert_eq!(outcome.results.len(), 1);
        assert_eq!(outcome.results[0].response.status, 200);
        assert_eq!(outcome.results[0].response.body_text(), "hello");
        assert!(outcome.results[0].auto_saved.is_none());
        assert!(outcome.results[0].auto_save_error.is_none());
        server.join().unwrap();
    }

    #[tokio::test]
    async fn run_inner_runs_every_request_when_all_is_set() {
        let dir = temp_workspace("run-all");
        let (port, server) = serve(vec!["one", "two"]);
        let settings = settings_at(&dir, "");
        let policy = PathPolicy::default();
        policy.grant(&dir);
        let content = format!(
            "### first\nGET http://127.0.0.1:{port}/a\n\n### second\nGET http://127.0.0.1:{port}/b\n"
        );
        let mut request = request_for(&dir, content);
        request.all = true;

        let outcome = run_inner(
            request,
            &settings,
            &policy,
            &ContextCache::default(),
            &HeaderRulesCache::default(),
            Arc::new(RwLock::new(ScriptGlobals::default())),
            dir.join("cache"),
            None,
        )
        .await
        .expect("run_all succeeds");

        assert!(outcome.error.is_none());
        assert_eq!(outcome.results.len(), 2);
        assert_eq!(outcome.results[0].response.body_text(), "one");
        assert_eq!(outcome.results[1].response.body_text(), "two");
        server.join().unwrap();
    }

    #[tokio::test]
    async fn run_inner_reports_a_missing_policy_grant() {
        let dir = temp_workspace("run-denied");
        let settings = settings_at(&dir, "");
        let policy = PathPolicy::default();

        let error = run_inner(
            request_for(&dir, "GET http://127.0.0.1:1/never\n".to_string()),
            &settings,
            &policy,
            &ContextCache::default(),
            &HeaderRulesCache::default(),
            Arc::new(RwLock::new(ScriptGlobals::default())),
            dir.join("cache"),
            None,
        )
        .await
        .expect_err("ungranted path is rejected");
        assert_eq!(error.code, "file_access_denied");
        assert_eq!(
            error.path.as_deref(),
            Some(request_for(&dir, String::new()).path.as_str())
        );
    }

    #[tokio::test]
    async fn run_inner_rejects_renderer_supplied_roots_it_cannot_read() {
        let dir = temp_workspace("run-bad-root");
        let settings = settings_at(&dir, "");
        let policy = PathPolicy::default();
        policy.grant(&dir);
        let mut request = request_for(&dir, "GET http://127.0.0.1:1/never\n".to_string());
        request.roots = vec![
            std::env::temp_dir()
                .join("httpc-outside-root")
                .to_string_lossy()
                .into_owned(),
        ];

        let error = run_inner(
            request,
            &settings,
            &policy,
            &ContextCache::default(),
            &HeaderRulesCache::default(),
            Arc::new(RwLock::new(ScriptGlobals::default())),
            dir.join("cache"),
            None,
        )
        .await
        .expect_err("root outside the policy is rejected");
        assert_eq!(error.code, "file_access_denied");
    }

    #[tokio::test]
    async fn run_inner_surfaces_invalid_cli_assignments() {
        let dir = temp_workspace("run-bad-var");
        let settings = settings_at(&dir, "");
        let policy = PathPolicy::default();
        policy.grant(&dir);
        let mut request = request_for(&dir, "GET http://127.0.0.1:1/never\n".to_string());
        request.vars = vec!["novalue".to_string()];

        let error = run_inner(
            request,
            &settings,
            &policy,
            &ContextCache::default(),
            &HeaderRulesCache::default(),
            Arc::new(RwLock::new(ScriptGlobals::default())),
            dir.join("cache"),
            None,
        )
        .await
        .expect_err("invalid --var is rejected");
        assert_eq!(error.code, "invalid_var");
    }

    #[tokio::test]
    async fn run_inner_marks_an_unresolvable_output_dir_on_every_result() {
        let dir = temp_workspace("run-output-error");
        let (port, server) = serve(vec!["body"]);
        let settings = settings_at(&dir, "[response_output]\nenabled = true\ndir = \"out\"\n");
        let policy = PathPolicy::default();
        policy.grant(&dir);

        let outcome = run_inner(
            request_for(&dir, format!("GET http://127.0.0.1:{port}/ok\n")),
            &settings,
            &policy,
            &ContextCache::default(),
            &HeaderRulesCache::default(),
            Arc::new(RwLock::new(ScriptGlobals::default())),
            dir.join("cache"),
            None,
        )
        .await
        .expect("the request still runs");

        assert!(outcome.error.is_none());
        let message = outcome.results[0]
            .auto_save_error
            .as_deref()
            .expect("resolution error is surfaced");
        assert!(message.contains("relative"), "{message}");
        assert!(outcome.results[0].auto_saved.is_none());
        server.join().unwrap();
    }

    #[tokio::test]
    async fn run_inner_writes_the_body_to_an_absolute_output_dir() {
        let dir = temp_workspace("run-output-ok");
        let (port, server) = serve(vec!["saved"]);
        let out = dir.join("out");
        let toml_dir = out.to_string_lossy().replace('\\', "/");
        let settings = settings_at(
            &dir,
            &format!("[response_output]\nenabled = true\ndir = \"{toml_dir}\"\n"),
        );
        let policy = PathPolicy::default();
        policy.grant(&dir);

        let outcome = run_inner(
            request_for(&dir, format!("GET http://127.0.0.1:{port}/ok\n")),
            &settings,
            &policy,
            &ContextCache::default(),
            &HeaderRulesCache::default(),
            Arc::new(RwLock::new(ScriptGlobals::default())),
            dir.join("cache"),
            None,
        )
        .await
        .expect("run succeeds");

        assert!(outcome.error.is_none());
        let saved = outcome.results[0].auto_saved.as_ref().expect("saved");
        assert!(saved.written);
        assert_eq!(std::fs::read_to_string(&saved.path).unwrap(), "saved");
        assert_eq!(saved.path.parent(), Some(out.as_path()));
        server.join().unwrap();
    }

    fn script_request(dir: &std::path::Path, script: &str) -> ScriptRunRequest {
        ScriptRunRequest {
            script_path: dir.join(script).to_string_lossy().into_owned(),
            http_path: None,
            request_name: None,
            request_index: None,
            environment: None,
            synthetic_response: false,
            roots: Vec::new(),
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_script_inner_returns_the_preview_report() {
        let dir = temp_workspace("script-preview");
        std::fs::write(
            dir.join("p.interceptor.js"),
            "export function onRequest(request) {\n    request.headers[\"X-Preview\"] = \"1\";\n}\n",
        )
        .unwrap();
        let settings = settings_at(&dir, "");
        let policy = PathPolicy::default();
        policy.grant(&dir);

        let report = run_script_inner(
            script_request(&dir, "p.interceptor.js"),
            &settings,
            &policy,
            dir.join("cache"),
        )
        .await
        .expect("preview runs");

        assert!(report.error.is_none(), "{:?}", report.error);
        let request = report.request_after.expect("request produced");
        assert!(
            request
                .headers
                .iter()
                .any(|(name, value)| name == "X-Preview" && value == "1")
        );
        assert!(
            report.traces.iter().any(|trace| trace.phase == "onRequest"
                && trace.status == httpc_core::facade::intercept::TraceStatus::Ok),
            "traces always on: {:?}",
            report.traces
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_script_inner_reports_a_missing_request_selection() {
        let dir = temp_workspace("script-missing");
        std::fs::write(
            dir.join("p.interceptor.js"),
            "export function onRequest() {}\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("api.http"),
            "### one\nGET https://example.com/one\n",
        )
        .unwrap();
        let settings = settings_at(&dir, "");
        let policy = PathPolicy::default();
        policy.grant(&dir);

        let mut request = script_request(&dir, "p.interceptor.js");
        request.http_path = Some(dir.join("api.http").to_string_lossy().into_owned());
        request.request_name = Some("missing".to_string());
        let report = run_script_inner(request, &settings, &policy, dir.join("cache"))
            .await
            .expect("the preview itself is a report");

        let error = report.error.expect("selection failure is reported");
        assert!(error.message.contains("missing"), "{}", error.message);
        assert!(report.request_after.is_none());
    }

    #[tokio::test]
    async fn run_script_inner_rejects_ungranted_script_and_context_paths() {
        let dir = temp_workspace("script-denied");
        std::fs::write(
            dir.join("p.interceptor.js"),
            "export function onRequest() {}\n",
        )
        .unwrap();
        std::fs::write(dir.join("api.http"), "GET https://example.com/\n").unwrap();
        let settings = settings_at(&dir, "");
        let policy = PathPolicy::default();

        let error = run_script_inner(
            script_request(&dir, "p.interceptor.js"),
            &settings,
            &policy,
            dir.join("cache"),
        )
        .await
        .expect_err("ungranted script is rejected");
        assert_eq!(error.code, "file_access_denied");

        // The script itself is allowed; only the context file is not.
        policy.grant(&dir.join("p.interceptor.js"));
        let mut request = script_request(&dir, "p.interceptor.js");
        request.http_path = Some(dir.join("api.http").to_string_lossy().into_owned());
        let error = run_script_inner(request, &settings, &policy, dir.join("cache"))
            .await
            .expect_err("ungranted context is rejected");
        assert_eq!(error.code, "file_access_denied");
        assert_eq!(
            error.path.as_deref(),
            Some(dir.join("api.http").to_string_lossy().as_ref())
        );
    }

    /// Contract snapshot: the hand-written `RunOutcome` interface in
    /// `gui/src/types.ts` must keep exactly these keys. Changing the DTO
    /// requires changing both sides and this test.
    #[test]
    fn run_outcome_serializes_the_contract_keys() {
        let outcome = RunOutcome {
            results: Vec::new(),
            error: None,
            pending_logs: Vec::new(),
            pending_traces: Vec::new(),
        };
        let json = serde_json::to_value(&outcome).unwrap();
        let keys: Vec<&str> = json
            .as_object()
            .expect("RunOutcome is an object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            vec!["error", "pending_logs", "pending_traces", "results"]
        );
    }

    #[test]
    fn snapshot_globals_sorts_variables_and_copies_headers() {
        let globals = ScriptGlobals {
            variables: Arc::new(
                [
                    ("b".to_string(), "2".to_string()),
                    ("a".to_string(), "1".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            headers: Arc::new(vec![("X-A".to_string(), "1".to_string())]),
        };

        let snapshot = snapshot_globals(&globals);
        assert_eq!(
            snapshot.variables.keys().cloned().collect::<Vec<_>>(),
            vec!["a".to_string(), "b".to_string()]
        );
        assert_eq!(snapshot.variables.get("a").map(String::as_str), Some("1"));
        assert_eq!(snapshot.headers, vec![("X-A".to_string(), "1".to_string())]);

        let empty = snapshot_globals(&ScriptGlobals::default());
        assert!(empty.variables.is_empty());
        assert!(empty.headers.is_empty());
    }
}
