//! Tauri IPC surface for the GUI.
//!
//! Commands are thin wrappers over `httpc-core`: they map errors to
//! strings, assemble editor context (environment + session variables),
//! and pass in-memory buffers so unsaved edits can be analyzed and run.
//! Positions crossing this boundary are 0-based (Monaco positions are
//! converted in the frontend).

use std::path::{Path, PathBuf};

use httpc_core::analyze::{self, CompletionItem, Diagnostic};
use httpc_core::{RunOptions, RunResult, env, parser};
use tauri_plugin_dialog::DialogExt;

use crate::output_paths;
use crate::path_policy::PathPolicy;
use crate::settings::{AppSettings, SettingsStore};

/// Whole-buffer IPC limits. They keep a runaway file or history from
/// freezing the webview or exhausting memory; the frontend shows the
/// explicit error instead of silently truncating.
const MAX_EDITOR_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_EXTERNAL_CHECK_BYTES: u64 = 32 * 1024 * 1024;
const MAX_HISTORY_BYTES: u64 = 64 * 1024 * 1024;

/// Render an error together with its full cause chain (TLS, DNS, IO
/// roots …) — the GUI banner shows this verbatim, so a bare
/// `Display` ("error sending request for url") would hide the cause.
fn to_string<E: std::error::Error + 'static>(error: E) -> String {
    httpc_core::display_chain(&error)
}

/// [`to_string`] for an environment-resolution failure shown in the
/// GUI. Only `AmbiguousEnvironment` is reworded: its `Display` names
/// the CLI's `--env` flag, which does not exist in the desktop app —
/// there the environment is picked from the "Run with" selector.
fn context_warning(error: httpc_core::HttpcError) -> String {
    if let httpc_core::HttpcError::AmbiguousEnvironment(names) = &error {
        return format!("multiple environments available ({names}); select one in Run with");
    }
    to_string(error)
}

/// Request-controlled file allowlist for `< file` body references and
/// `>>` save targets: mounted workspace roots plus the `.http` file's
/// own directory. The CLI never sets a policy, so it stays unrestricted.
fn file_access_for(
    file_path: &Path,
    roots: &[PathBuf],
) -> httpc_core::FileAccessPolicy {
    let mut read_roots = roots.to_vec();
    let mut write_roots = roots.to_vec();
    if let Some(parent) = file_path.parent() {
        read_roots.push(parent.to_path_buf());
        write_roots.push(parent.to_path_buf());
    }
    httpc_core::FileAccessPolicy {
        read_roots,
        write_roots,
    }
}

/// Workspace roots the backend currently owns (settings, not the
/// renderer's copy).
fn configured_roots(settings: &SettingsStore) -> Vec<PathBuf> {
    settings
        .workspace_roots()
        .into_iter()
        .map(PathBuf::from)
        .collect()
}

/// Absolute output directories from settings. They were validated when
/// saved (or granted by the folder picker), so opening/reading files the
/// `<>` index resolved there is allowed; relative dirs live under a
/// workspace root already.
fn approved_output_roots(settings: &SettingsStore) -> Vec<PathBuf> {
    let snapshot = settings.get_ref();
    let mut roots = Vec::new();
    let mut push = |value: &str| {
        let path = Path::new(value);
        if path.is_absolute() {
            roots.push(path.to_path_buf());
        }
    };
    push(&snapshot.response_output.dir);
    for rule in &snapshot.response_output.rules {
        push(&rule.path);
    }
    roots
}

/// Reject a path outside the configured roots and session grants.
fn ensure_allowed(
    path: &str,
    action: &str,
    settings: &SettingsStore,
    policy: &PathPolicy,
) -> Result<(), String> {
    let mut roots = configured_roots(settings);
    roots.extend(approved_output_roots(settings));
    policy.ensure(Path::new(path), &roots, action)
}

/// Newly configured absolute output directories must be writable under
/// the current roots/grants. Unchanged values stay trusted: they were
/// approved when first added and a restart drops session grants.
fn validate_output_changes(
    current: &AppSettings,
    draft: &AppSettings,
    settings: &SettingsStore,
    policy: &PathPolicy,
) -> Result<(), String> {
    let roots = configured_roots(settings);
    let check = |old: &str, new: &str, label: &str| -> Result<(), String> {
        if old == new || new.trim().is_empty() {
            return Ok(());
        }
        let path = Path::new(new);
        if path.is_relative() {
            // Relative output dirs resolve under a configured root.
            return Ok(());
        }
        policy
            .ensure(path, &roots, "write")
            .map_err(|error| format!("{label}: {error}"))
    };
    check(
        &current.response_output.dir,
        &draft.response_output.dir,
        "output directory",
    )?;

    let current_rule_paths: Vec<&str> = current
        .response_output
        .rules
        .iter()
        .map(|rule| rule.path.as_str())
        .collect();
    for rule in &draft.response_output.rules {
        if current_rule_paths.contains(&rule.path.as_str()) {
            continue;
        }
        check("", &rule.path, "output rule")?;
    }
    Ok(())
}

/// One filter row for a native open dialog (frontend-provided labels).
#[derive(Debug, serde::Deserialize)]
pub struct FileDialogFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

/// Add a workspace root through the native folder picker.
///
/// This is the only way to extend the root list: the selected folder is
/// granted for this session and persisted as backend-owned settings.
#[tauri::command]
pub async fn pick_workspace_root(
    app: tauri::AppHandle,
    store: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
    title: Option<String>,
) -> Result<Option<Vec<String>>, String> {
    let mut dialog = app.dialog().file();
    if let Some(title) = title {
        dialog = dialog.set_title(title);
    }
    let Some(folder) = dialog.blocking_pick_folder() else {
        return Ok(None);
    };
    let path = folder.into_path().map_err(|error| error.to_string())?;
    if !path.is_dir() {
        return Err(format!("not a folder: {}", path.display()));
    }
    let canonical = std::fs::canonicalize(&path).map_err(to_string)?;
    policy.grant(&canonical);
    let store = store.inner().clone();
    let root = canonical.to_string_lossy().into_owned();
    let roots = tokio::task::spawn_blocking(move || store.add_workspace_root(&root))
        .await
        .map_err(|error| error.to_string())??;
    Ok(Some(roots))
}

/// Drop one workspace root (the folder was unmounted, not deleted).
#[tauri::command]
pub async fn remove_workspace_root(
    path: String,
    store: tauri::State<'_, SettingsStore>,
) -> Result<Vec<String>, String> {
    let store = store.inner().clone();
    tokio::task::spawn_blocking(move || store.remove_workspace_root(&path))
        .await
        .map_err(|error| error.to_string())?
}

/// One-time adoption of roots older builds kept in localStorage. Only
/// existing directories are accepted, and only while the backend list is
/// still empty (see [`SettingsStore::migrate_workspace_roots`]).
#[tauri::command]
pub async fn migrate_workspace_roots(
    roots: Vec<String>,
    store: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<String>, String> {
    let existing: Vec<String> = roots
        .into_iter()
        .filter(|root| Path::new(root).is_dir())
        .collect();
    for root in &existing {
        policy.grant(Path::new(root));
    }
    let store = store.inner().clone();
    tokio::task::spawn_blocking(move || store.migrate_workspace_roots(existing))
        .await
        .map_err(|error| error.to_string())?
}

/// Open-file picker. The selected file is granted for this session so
/// the subsequent `open_file` / `save_file` calls pass the policy.
#[tauri::command]
pub async fn pick_file(
    app: tauri::AppHandle,
    policy: tauri::State<'_, PathPolicy>,
    filters: Vec<FileDialogFilter>,
    title: Option<String>,
) -> Result<Option<String>, String> {
    let mut dialog = app.dialog().file();
    if let Some(title) = title {
        dialog = dialog.set_title(title);
    }
    for filter in filters {
        let extensions: Vec<&str> = filter.extensions.iter().map(String::as_str).collect();
        dialog = dialog.add_filter(filter.name, &extensions);
    }
    let Some(file) = dialog.blocking_pick_file() else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|error| error.to_string())?;
    let canonical = std::fs::canonicalize(&path).map_err(to_string)?;
    policy.grant(&canonical);
    Ok(Some(canonical.to_string_lossy().into_owned()))
}

/// Folder picker for settings that write files (response output).
#[tauri::command]
pub async fn pick_directory(
    app: tauri::AppHandle,
    policy: tauri::State<'_, PathPolicy>,
    title: Option<String>,
) -> Result<Option<String>, String> {
    let mut dialog = app.dialog().file();
    if let Some(title) = title {
        dialog = dialog.set_title(title);
    }
    let Some(folder) = dialog.blocking_pick_folder() else {
        return Ok(None);
    };
    let path = folder.into_path().map_err(|error| error.to_string())?;
    let canonical = std::fs::canonicalize(&path).map_err(to_string)?;
    policy.grant(&canonical);
    Ok(Some(canonical.to_string_lossy().into_owned()))
}

/// `<app_cache_dir>/httpc-script-cache` — disk cache for interceptor
/// online modules and stripped TS output (shared by `run` and
/// `clear_script_cache` so both always target the same directory).
fn script_cache_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    Ok(app
        .path()
        .app_cache_dir()
        .map_err(to_string)?
        .join("httpc-script-cache"))
}

/// `<app_config_dir>` — shared by the history store and the settings file.
fn app_config_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    app.path().app_config_dir().map_err(to_string)
}

/// One entry of the request list.
#[derive(serde::Serialize)]
pub struct RequestSummary {
    pub index: usize,
    pub name: Option<String>,
    pub method: String,
    pub url: String,
    /// 1-based line of the request line (for reveal-in-editor).
    pub line: usize,
}

/// Payload returned when a file is opened.
#[derive(serde::Serialize)]
pub struct OpenedFile {
    pub path: String,
    pub content: String,
    pub requests: Vec<RequestSummary>,
    pub environments: Vec<String>,
    /// Auto-selected when there is exactly one environment.
    pub active_environment: Option<String>,
}

fn summarize(file: &parser::HttpFile) -> Vec<RequestSummary> {
    file.requests
        .iter()
        .enumerate()
        .map(|(index, request)| RequestSummary {
            index,
            name: request.name.clone(),
            method: request.method.clone(),
            url: request.url.clone(),
            line: request.line,
        })
        .collect()
}

/// Open a `.http` file: content plus enough context to populate the UI.
///
/// Parse failures do not fail the open (the file may be mid-edit);
/// `requests` is then empty and diagnostics explain what is wrong.
#[tauri::command]
pub async fn open_file(
    path: String,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<OpenedFile, String> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    tokio::task::spawn_blocking(move || {
        let file_path = PathBuf::from(&path);
        let content = httpc_core::fs_io::read_to_string_capped(
            &file_path,
            MAX_EDITOR_FILE_BYTES,
        )
        .map_err(to_string)?;

        let environments: Vec<String> = env::load_environments(&file_path)
            .map(|envs| {
                envs.names()
                    .into_iter()
                    .map(str::to_string)
                    .collect::<Vec<String>>()
            })
            .unwrap_or_default();
        let active_environment = match environments.len() {
            1 => environments.first().cloned(),
            _ => None,
        };

        let requests = match parser::parse_str(&content, &file_path) {
            Ok(file) => summarize(&file),
            Err(_) => Vec::new(),
        };

        Ok(OpenedFile {
            path,
            content,
            requests,
            environments,
            active_environment,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Re-parse the editor buffer to refresh the request list. Returns an
/// error when the buffer does not parse; the frontend keeps the last
/// good list in that case.
#[tauri::command]
pub fn list_requests(
    path: String,
    content: String,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<RequestSummary>, String> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    let file = parser::parse_str(&content, Path::new(&path)).map_err(to_string)?;
    Ok(summarize(&file))
}

/// Requests of a `.http` file **on disk** — powers `runRequest("…")`
/// name completions inside interceptor scripts, where the target file
/// is usually not open in a tab (no buffer to re-parse).
#[tauri::command]
pub fn requests_in_file(
    path: String,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<RequestSummary>, String> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    let file = parser::parse_file(Path::new(&path)).map_err(to_string)?;
    Ok(summarize(&file))
}

/// Diagnostics for the editor buffer (0-based positions).
#[tauri::command]
pub fn diagnostics(
    path: String,
    content: String,
    environment: Option<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<Diagnostic>, String> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    let vars = httpc_core::context_vars_union(Path::new(&path), environment.as_deref());
    Ok(analyze::diagnostics(&content, Path::new(&path), &vars))
}

/// Completions for the cursor. `line`/`column` are 0-based (the
/// frontend subtracts 1 from Monaco's 1-based position). Prefix
/// case-sensitivity comes from the `completion_ignore_case` setting.
#[tauri::command]
pub fn completions(
    path: String,
    content: String,
    line: usize,
    column: usize,
    environment: Option<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<CompletionItem>, String> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    let vars = httpc_core::context_vars_union(Path::new(&path), environment.as_deref());
    let ignore_case = settings.get_ref().completion_ignore_case;
    Ok(analyze::completions(&content, line, column, &vars, ignore_case))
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
    pub error: Option<httpc_core::ErrorInfo>,
    /// Buffered `console.*` lines not attached to any result.
    pub pending_logs: Vec<httpc_core::intercept::ScriptLog>,
    /// Buffered trace records not attached to any result.
    pub pending_traces: Vec<httpc_core::intercept::ScriptTrace>,
}

/// Run one request (or every request when `all` is true) from the
/// editor buffer. Selection: `name` wins over `index`; both `None` picks
/// the first request. Returns one result per executed request.
#[tauri::command]
pub async fn run(
    request: RunRequest,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
    app: tauri::AppHandle,
) -> Result<RunOutcome, String> {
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
    let cli_vars = env::parse_var_assignments(&vars).map_err(to_string)?;
    let file_path = PathBuf::from(&path);
    let roots = output_paths::parse_roots(&roots);
    let mut file_access = file_access_for(&file_path, &roots);
    // Copy just the transport/output-relevant bits before any await; the
    // full AppSettings (including `ignored_dirs`) need not be cloned.
    let (exec, interceptors, output_resolution, trace_scripts) = {
        let snapshot = settings.get_ref();
        let interceptors =
            httpc_core::intercept::InterceptorMode::from_enabled(snapshot.interceptors_enabled);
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
        httpc_core::run_all_str(&content, &file_path, &options).await
    } else {
        httpc_core::run_str(&content, &file_path, name.as_deref(), index, &options).await
    };
    let httpc_core::RunReport {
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

/// Payload returned by [`resolve_request`]: the request whose request
/// line is exactly `line`, resolved the way a real run would resolve it
/// (environment file vars + session values + directory header rules), or
/// kept raw with `{{placeholders}}` verbatim when substitution could not
/// complete.
#[derive(Debug, serde::Serialize)]
pub struct ResolvedRequest {
    /// `None` is defensive — the frontend only opens the intention menu
    /// when the cursor sits on a known request line.
    pub request: Option<parser::HttpRequest>,
    /// `false` when variable substitution failed: `request` is the raw
    /// parsed request. An undefined variable mid-edit is expected, not
    /// an error — IDEA copies the placeholders verbatim.
    pub resolved: bool,
    /// Non-fatal degradation (unreadable/ambiguous environment, header
    /// rule failure): the copy still proceeds; the frontend surfaces a
    /// warning after it succeeds.
    pub warning: Option<String>,
}

/// Resolve the request whose request line is exactly `line` (1-based)
/// for the Alt+Enter intention menu's "convert to cURL" action.
///
/// The editor buffer is parsed in-memory (unsaved edits visible);
/// environment files, session values and directory header rules load
/// from disk — the same sources `diagnostics` reads. Resolution order
/// mirrors the run path in `httpc_core::chain`: substitute variables,
/// then apply header rules against the resolved method/URL. Interceptor
/// hooks are skipped — no network call happens here.
#[tauri::command]
pub async fn resolve_request(
    path: String,
    content: String,
    line: usize,
    environment: Option<String>,
    roots: Vec<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<ResolvedRequest, String> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    resolve_request_inner(path, content, line, environment, roots).await
}

/// Validation-free core of [`resolve_request`] (unit tests call this).
async fn resolve_request_inner(
    path: String,
    content: String,
    line: usize,
    environment: Option<String>,
    roots: Vec<String>,
) -> Result<ResolvedRequest, String> {
    tokio::task::spawn_blocking(move || {
        let file_path = PathBuf::from(&path);
        let roots = output_paths::parse_roots(&roots);
        let file_access = file_access_for(&file_path, &roots);
        // The one failure with nothing to copy: the buffer does not
        // parse (the menu may have been built from the last good
        // request list before the edit that broke it).
        let file = parser::parse_str_with(&content, &file_path, Some(&file_access))
            .map_err(to_string)?;
        let raw = file
            .requests
            .iter()
            .find(|request| request.line == line)
            .ok_or_else(|| format!("no request on line {line}"))?
            .clone();

        // A broken environment file must not block the copy: degrade to
        // no variables (placeholders survive) plus a warning.
        let (vars, mut warning) =
            match httpc_core::context_vars(&file_path, environment.as_deref()) {
                Ok((_, vars)) => (vars, None),
                Err(error) => (httpc_core::vars::VarMap::new(), Some(context_warning(error))),
            };

        // Same order as the run path: substitution first, then header
        // rules matched against the final method/URL.
        let (mut request, resolved) =
            match httpc_core::vars::substitute_request(&raw, &vars) {
                Ok(substituted) => (substituted, true),
                // Undefined variable / invalid dynamic value: keep the
                // raw request with its placeholders, silently.
                Err(_) => (raw, false),
            };
        match httpc_core::header_rules::load(&file_path) {
            Ok(rules) => match rules.apply(request.clone(), &vars) {
                Ok(applied) => request = applied,
                Err(error) => warning = warning.or(Some(to_string(error))),
            },
            Err(error) => warning = warning.or(Some(to_string(error))),
        }
        Ok(ResolvedRequest {
            request: Some(request),
            resolved,
            warning,
        })
    })
    .await
    .map_err(|e| e.to_string())?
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
) -> Result<httpc_core::intercept::ScriptPreviewReport, String> {
    ensure_allowed(&request.script_path, "read", &settings, &policy)?;
    if let Some(http_path) = request.http_path.as_deref() {
        ensure_allowed(http_path, "read", &settings, &policy)?;
    }
    // Nested `runRequest` targets resolve like a normal run: the
    // workspace roots plus the context file's own directory. Without
    // this the preview would read files a run refuses.
    let roots = output_paths::parse_roots(&request.roots);
    let context_path = request
        .http_path
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(&request.script_path));
    let file_access = file_access_for(&context_path, &roots);
    let options = {
        let snapshot = settings.get_ref();
        httpc_core::intercept::ScriptPreviewOptions {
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
    Ok(
        httpc_core::intercept::run_script_preview(&PathBuf::from(&request.script_path), &options)
            .await,
    )
}

/// Index the `<>` references of an editor buffer against the configured
/// output directories: bare filename → first existing absolute path.
/// The frontend caches this for the active `.http` tab and clears it on
/// a tab switch. Independent of the output toggle (old refs stay
/// clickable).
#[tauri::command]
pub async fn index_response_refs(
    path: String,
    content: String,
    roots: Vec<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    let output = settings.get_ref().response_output.clone();
    let roots = output_paths::parse_roots(&roots);
    tokio::task::spawn_blocking(move || {
        let http_path = PathBuf::from(&path);
        let dirs = output_paths::configured_dirs(&output, &http_path, &roots);
        let mut index = std::collections::BTreeMap::new();
        for reference in parser::response_reference_paths(&content) {
            // Only literal bare names can be matched by directory; the
            // regular jump resolver handles templated/path references.
            if reference.contains("{{") || !output_paths::is_bare_filename(&reference) {
                continue;
            }
            if let Some(found) = output_paths::find_output_file(&reference, &dirs) {
                index.insert(reference, found.to_string_lossy().into_owned());
            }
        }
        Ok(index)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Result of a version-checked write. `Conflict` carries the current
/// disk content (`None` when the file was deleted) so the frontend can
/// open its reload/merge flow without a second read.
#[derive(Debug, serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SaveOutcome {
    Saved,
    Conflict { disk_content: Option<String> },
}

/// Read a text file for external-change detection. `None` means the file
/// is gone (deleted or renamed); other IO errors stay errors.
#[tauri::command]
pub async fn read_file(
    path: String,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Option<String>, String> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    read_file_inner(path).await
}

/// Validation-free core of [`read_file`] (unit tests call this).
async fn read_file_inner(path: String) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || {
        match httpc_core::fs_io::read_to_string_capped(
            Path::new(&path),
            MAX_EXTERNAL_CHECK_BYTES,
        ) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.is_not_found() => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Write the editor buffer back to disk, but only if the file still has
/// the content the caller last observed (`expected_content`). A mismatch
/// returns the current content instead of clobbering an external write;
/// `None` means "the file must not exist" (a tab whose file was deleted
/// is recreated by the next save).
///
/// The read→compare→write window is small and is not a lock: an external
/// writer can still slip in between the two operations (TOCTOU). The
/// frontend serializes our own writes per path, which is enough to keep
/// autosave/focus-loss saves ordered.
#[tauri::command]
pub async fn save_file(
    path: String,
    content: String,
    expected_content: Option<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<SaveOutcome, String> {
    ensure_allowed(&path, "write", &settings, &policy)?;
    save_file_inner(path, content, expected_content).await
}

/// Validation-free core of [`save_file`] (unit tests call this).
async fn save_file_inner(
    path: String,
    content: String,
    expected_content: Option<String>,
) -> Result<SaveOutcome, String> {
    tokio::task::spawn_blocking(move || {
        save_file_blocking(&path, &content, expected_content.as_deref())
    })
    .await
    .map_err(|error| error.to_string())?
}

fn save_file_blocking(
    path: &str,
    content: &str,
    expected_content: Option<&str>,
) -> Result<SaveOutcome, String> {
    if content.len() as u64 > MAX_EDITOR_FILE_BYTES {
        return Err(format!(
            "editor buffer is too large ({} bytes; limit {} bytes)",
            content.len(),
            MAX_EDITOR_FILE_BYTES
        ));
    }
    let disk_content = match httpc_core::fs_io::read_to_string_capped(
        Path::new(path),
        MAX_EXTERNAL_CHECK_BYTES,
    ) {
        Ok(text) => Some(text),
        Err(error) if error.is_not_found() => None,
        Err(error) => return Err(error.to_string()),
    };
    if disk_content.as_deref() != expected_content {
        return Ok(SaveOutcome::Conflict { disk_content });
    }
    httpc_core::fs_io::write_atomic(Path::new(path), content.as_bytes()).map_err(to_string)?;
    Ok(SaveOutcome::Saved)
}

/// Wipe the interceptor script cache (downloaded online modules and
/// stripped TS output) — the "clear cache" button in settings. The
/// daily marker is reset too, so the next run starts a fresh day.
#[tauri::command]
pub fn clear_script_cache(app: tauri::AppHandle) -> Result<(), String> {
    let dir = script_cache_dir(&app)?;
    httpc_core::intercept::loader::clear_script_cache(&dir).map_err(to_string)
}

/// `<app_config_dir>/history.json` — the request-history panel's store,
/// as a raw JSON string. The schema is owned by the frontend (`RunResult`
/// has no `Deserialize`), so Rust only moves bytes; a missing file is an
/// empty history, not an error.
#[tauri::command]
pub async fn load_history(app: tauri::AppHandle) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let path = app_config_dir(&app)?.join("history.json");
        match httpc_core::fs_io::read_to_string_capped(&path, MAX_HISTORY_BYTES) {
            Ok(text) => Ok(text),
            Err(error) if error.is_not_found() => Ok("[]".to_string()),
            Err(error) => Err(error.to_string()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Persist the whole history via temp-file + rename: a crash mid-write
/// leaves the previous `history.json` intact instead of a torn file.
#[tauri::command]
pub async fn save_history(app: tauri::AppHandle, contents: String) -> Result<(), String> {
    if contents.len() as u64 > MAX_HISTORY_BYTES {
        return Err(format!(
            "history is too large ({} bytes; limit {} bytes)",
            contents.len(),
            MAX_HISTORY_BYTES
        ));
    }
    tokio::task::spawn_blocking(move || {
        let dir = app_config_dir(&app)?;
        std::fs::create_dir_all(&dir).map_err(to_string)?;
        httpc_core::fs_io::write_atomic(&dir.join("history.json"), contents.as_bytes())
            .map_err(to_string)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Where a Ctrl+click on `{{name}}` should navigate: the defining file
/// plus a 0-based cursor position (UTF-16 columns, Monaco-style).
#[derive(serde::Serialize)]
pub struct VariableDefinition {
    pub file: String,
    pub line: usize,
    pub column: usize,
}

/// Resolve the definition of `{{name}}` for the buffer at `path`:
/// in-file `> name =` rule, then an environment file key, then the
/// session file. `null` for dynamic (`$…`) or unknown names.
#[tauri::command]
pub fn jump_variable(
    path: String,
    content: String,
    name: String,
    environment: Option<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Option<VariableDefinition> {
    ensure_allowed(&path, "read", &settings, &policy).ok()?;
    let target = httpc_core::navigate::variable_definition(
        Path::new(&path),
        &content,
        &name,
        environment.as_deref(),
    )?;
    Some(VariableDefinition {
        file: target.file.to_string_lossy().into_owned(),
        line: target.line,
        column: target.column,
    })
}

/// Resolve a file reference (`< ./body.json`, `>> out.json`,
/// `<> 2026-….json`) for Ctrl+Click. `.http`-relative resolution is
/// unchanged. For response references (`response_ref`), a bare
/// filename is first searched in the configured output directories —
/// the activation-time index cache is only a fast path and may be
/// cold after a run or an edit.
#[tauri::command]
pub fn jump_file_reference(
    path: String,
    reference: String,
    environment: Option<String>,
    roots: Vec<String>,
    response_ref: bool,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Option<String> {
    ensure_allowed(&path, "read", &settings, &policy).ok()?;
    let http_path = Path::new(&path);
    let vars = httpc_core::context_vars_union(http_path, environment.as_deref());
    if response_ref {
        let expanded = httpc_core::vars::substitute(&reference, &vars)
            .unwrap_or_else(|_| reference.clone());
        let name = expanded.trim();
        if output_paths::is_bare_filename(name) {
            let output = settings.get_ref().response_output.clone();
            let roots = output_paths::parse_roots(&roots);
            let dirs = output_paths::configured_dirs(&output, http_path, &roots);
            if let Some(found) = output_paths::find_output_file(name, &dirs) {
                return Some(found.to_string_lossy().into_owned());
            }
        }
    }
    httpc_core::navigate::resolve_file_reference(http_path, &reference, &vars)
        .map(|file| file.to_string_lossy().into_owned())
}

/// Current settings snapshot (settings dialog initial values + the
/// frontend's live UI effects: font, editor, shortcuts, auto-save).
#[tauri::command]
pub fn get_settings(settings: tauri::State<'_, SettingsStore>) -> AppSettings {
    settings.get()
}

/// OS locale as a BCP-47 tag (e.g. `zh-CN`); the frontend uses it when
/// the persisted UI language is `auto`. `None` when the platform cannot
/// report one — the frontend then falls back to the webview language.
#[tauri::command]
pub fn system_locale() -> Option<String> {
    sys_locale::get_locale()
}

/// The proxy URL the saved settings actually resolve to (status bar
/// readout); `None` when traffic goes out directly or follows the
/// shell environment.
#[tauri::command]
pub fn effective_proxy(settings: tauri::State<'_, SettingsStore>) -> Option<String> {
    let options = settings.get_ref().exec_options();
    httpc_core::exec::effective_proxy_url(&options.proxy)
}

/// Persist the full settings tree to `settings.toml`.
#[tauri::command]
pub async fn save_settings(
    settings: AppSettings,
    store: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<(), String> {
    validate_output_changes(&store.get(), &settings, &store, &policy)?;
    let store = store.inner().clone();
    tokio::task::spawn_blocking(move || store.save_from_frontend(settings))
        .await
        .map_err(|error| error.to_string())?
}

/// Probe `test_url` through the DRAFT settings from the dialog (so a
/// test runs before/without saving), then persist only the test URL —
/// it must echo back on the next open regardless of probe outcome or
/// whether the user goes on to save.
#[tauri::command]
pub async fn test_connection(
    test_url: String,
    draft: AppSettings,
    store: tauri::State<'_, SettingsStore>,
) -> Result<httpc_core::exec::ProbeResult, String> {
    let url = test_url.trim().to_string();
    if url.is_empty() {
        return Err("test URL is empty".to_string());
    }
    let options = draft.exec_options();
    let result = httpc_core::exec::probe_connection(&url, &options).await;
    let store = store.inner().clone();
    tokio::task::spawn_blocking(move || store.set_last_test_url(&url))
        .await
        .map_err(|error| error.to_string())??;
    Ok(result)
}

/// Create a new file with the given content. Fails when the path
/// already exists — creation must never clobber an existing file
/// (overwriting is `save_file`'s job, after an explicit save).
#[tauri::command]
pub async fn create_file(
    path: String,
    content: String,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<(), String> {
    ensure_allowed(&path, "write", &settings, &policy)?;
    create_file_inner(path, content).await
}

/// Validation-free core of [`create_file`] (unit tests call this).
async fn create_file_inner(path: String, content: String) -> Result<(), String> {
    if content.len() as u64 > MAX_EDITOR_FILE_BYTES {
        return Err(format!(
            "new file is too large ({} bytes; limit {} bytes)",
            content.len(),
            MAX_EDITOR_FILE_BYTES
        ));
    }
    tokio::task::spawn_blocking(move || {
        use std::fs::OpenOptions;
        use std::io::Write;

        // The New File dialog accepts `a/b/name` — create missing parents
        // so nested names land; `create_new` below still refuses to clobber.
        if let Some(parent) = Path::new(&path).parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(to_string)?;
        }

        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|err| {
                if err.kind() == std::io::ErrorKind::AlreadyExists {
                    format!("file already exists: {path}")
                } else {
                    err.to_string()
                }
            })?;
        file.write_all(content.as_bytes()).map_err(to_string)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Recursively scan mounted workspace folders and return a tree of
/// relevant files. The scan policy (file filtering, pruning, budget,
/// hidden-directory skip) lives in [`httpc_core::workspace`]; this command
/// only forwards the ignored directories from settings and runs the walk
/// off the main thread.
#[tauri::command]
pub async fn scan_workspace(
    folders: Vec<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<httpc_core::workspace::ScanNode>, String> {
    for folder in &folders {
        ensure_allowed(folder, "scan", &settings, &policy)?;
    }
    let ignored_dirs = settings.get_ref().ignored_dirs.clone();
    tokio::task::spawn_blocking(move || {
        let roots: Vec<PathBuf> = folders.iter().map(PathBuf::from).collect();
        Ok(httpc_core::workspace::scan_workspace(&roots, &ignored_dirs))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Every directory under the mounted folders (roots included, empty
/// folders kept) for directory-scoped response-output settings. Hidden
/// and settings-ignored directories are skipped.
#[tauri::command]
pub async fn list_workspace_dirs(
    folders: Vec<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<httpc_core::workspace::ScanNode>, String> {
    for folder in &folders {
        ensure_allowed(folder, "scan", &settings, &policy)?;
    }
    let ignored_dirs = settings.get_ref().ignored_dirs.clone();
    tokio::task::spawn_blocking(move || {
        let roots: Vec<PathBuf> = folders.iter().map(PathBuf::from).collect();
        Ok(httpc_core::workspace::list_directories(
            &roots,
            &ignored_dirs,
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_workspace(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "httpc-scan-test-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn create_file_writes_new_and_refuses_overwrite() {
        let root = temp_workspace("create");
        let target = root.join("new.http");

        create_file_inner(
            target.to_string_lossy().into_owned(),
            "GET http://a/\n".to_string(),
        )
        .await
        .expect("first create succeeds");
        assert_eq!(fs::read_to_string(&target).unwrap(), "GET http://a/\n");

        let err = create_file_inner(
            target.to_string_lossy().into_owned(),
            "GET http://b/\n".to_string(),
        )
        .await
        .expect_err("existing file must not be clobbered");
        assert!(err.contains("already exists"), "clear message: {err}");
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "GET http://a/\n",
            "original content untouched"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn create_file_creates_missing_parent_dirs() {
        let root = temp_workspace("create-nested");
        let target = root.join("a/b/c.http");

        create_file_inner(
            target.to_string_lossy().into_owned(),
            "GET http://a/\n".to_string(),
        )
        .await
        .expect("nested create succeeds");
        assert_eq!(fs::read_to_string(&target).unwrap(), "GET http://a/\n");

        let err = create_file_inner(
            target.to_string_lossy().into_owned(),
            "GET http://b/\n".to_string(),
        )
        .await
        .expect_err("existing nested file must not be clobbered");
        assert!(err.contains("already exists"), "clear message: {err}");
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "GET http://a/\n",
            "original content untouched"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn save_file_only_writes_when_disk_matches_expected() {
        let root = temp_workspace("save-verified");
        let target = root.join("a.http");
        let target_text = target.to_string_lossy().into_owned();
        fs::write(&target, "base\n").unwrap();

        // Matching snapshot → write.
        let outcome = save_file_inner(
            target_text.clone(),
            "mine\n".to_string(),
            Some("base\n".to_string()),
        )
        .await
        .expect("save succeeds");
        assert!(matches!(outcome, SaveOutcome::Saved));
        assert_eq!(fs::read_to_string(&target).unwrap(), "mine\n");

        // Stale snapshot → conflict, disk untouched, current content returned.
        let outcome = save_file_inner(
            target_text,
            "other\n".to_string(),
            Some("base\n".to_string()),
        )
        .await
        .expect("conflict is not an error");
        match outcome {
            SaveOutcome::Conflict { disk_content } => {
                assert_eq!(disk_content.as_deref(), Some("mine\n"));
            }
            SaveOutcome::Saved => panic!("stale snapshot must not write"),
        }
        assert_eq!(fs::read_to_string(&target).unwrap(), "mine\n");

        // Expected None + missing → create.
        let created = root.join("new.http");
        let created_text = created.to_string_lossy().into_owned();
        let outcome = save_file_inner(created_text.clone(), "new\n".to_string(), None)
            .await
            .expect("create succeeds");
        assert!(matches!(outcome, SaveOutcome::Saved));
        assert_eq!(fs::read_to_string(&created).unwrap(), "new\n");

        // Expected None + existing → conflict.
        let outcome = save_file_inner(created_text, "clobber\n".to_string(), None)
            .await
            .expect("conflict is not an error");
        match outcome {
            SaveOutcome::Conflict { disk_content } => {
                assert_eq!(disk_content.as_deref(), Some("new\n"));
            }
            SaveOutcome::Saved => panic!("existing file must not be overwritten"),
        }
        assert_eq!(fs::read_to_string(&created).unwrap(), "new\n");

        // Expected Some + missing → conflict with None.
        let outcome = save_file_inner(
            root.join("gone.http").to_string_lossy().into_owned(),
            "x\n".to_string(),
            Some("old\n".to_string()),
        )
        .await
        .expect("conflict is not an error");
        match outcome {
            SaveOutcome::Conflict { disk_content } => assert!(disk_content.is_none()),
            SaveOutcome::Saved => {
                panic!("missing file must not be recreated from a stale snapshot")
            }
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn save_file_writes_atomically_without_temp_files() {
        let root = temp_workspace("save-atomic");
        let target = root.join("a.http");
        let target_text = target.to_string_lossy().into_owned();
        fs::write(&target, "base\n").unwrap();

        let outcome = save_file_inner(
            target_text,
            "next\n".to_string(),
            Some("base\n".to_string()),
        )
        .await
        .expect("save succeeds");
        assert!(matches!(outcome, SaveOutcome::Saved));
        assert_eq!(fs::read_to_string(&target).unwrap(), "next\n");
        let leftovers: Vec<String> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn save_file_rejects_oversized_buffer() {
        let root = temp_workspace("save-oversized");
        let target = root.join("big.http");
        let target_text = target.to_string_lossy().into_owned();
        fs::write(&target, "base\n").unwrap();

        let content = "x".repeat(MAX_EDITOR_FILE_BYTES as usize + 1);
        let error = save_file_inner(target_text, content, Some("base\n".to_string()))
            .await
            .expect_err("oversized buffer must be rejected");
        assert!(error.contains("too large"), "{error}");
        assert_eq!(fs::read_to_string(&target).unwrap(), "base\n");

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn read_file_distinguishes_missing_from_io_errors() {
        let root = temp_workspace("read-file");
        let target = root.join("a.http");
        fs::write(&target, "hello\n").unwrap();

        assert_eq!(
            read_file_inner(target.to_string_lossy().into_owned())
                .await
                .expect("read succeeds"),
            Some("hello\n".to_string())
        );
        assert_eq!(
            read_file_inner(root.join("missing.http").to_string_lossy().into_owned())
                .await
                .expect("missing is not an error"),
            None
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_substitutes_environment_variables() {
        let root = temp_workspace("resolve-env");
        fs::write(
            root.join(env::SHARED_ENV_FILE),
            r#"{"dev": {"host": "example.com", "token": "t1"}}"#,
        )
        .unwrap();
        let content =
            "### a\nGET https://{{host}}/api\nX-Token: {{token}}\n\n{\"k\":\"{{token}}\"}\n";
        let http = root.join("req.http");
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            2, // request line (`### a` is line 1)
            Some("dev".to_string()),
            Vec::new(),
        )
        .await
        .expect("resolve succeeds");
        let request = outcome.request.expect("request present");
        assert!(outcome.resolved);
        assert_eq!(request.url, "https://example.com/api");
        assert_eq!(
            request.headers,
            vec![("X-Token".to_string(), "t1".to_string())]
        );
        assert_eq!(request.body.as_deref(), Some("{\"k\":\"t1\"}"));
        assert!(outcome.warning.is_none());

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_keeps_placeholders_for_undefined_variables() {
        let root = temp_workspace("resolve-undefined");
        let http = root.join("req.http");
        let content = "GET https://{{host}}/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect("resolve succeeds");
        let request = outcome.request.expect("request present");
        assert!(!outcome.resolved, "substitution failed → raw request");
        assert_eq!(request.url, "https://{{host}}/api");
        assert!(
            outcome.warning.is_none(),
            "an undefined variable mid-edit is expected, not a warning"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_rejects_body_refs_outside_the_roots() {
        let root = temp_workspace("resolve-policy-root");
        let outside = temp_workspace("resolve-policy-outside");
        let secret = outside.join("secret.txt");
        fs::write(&secret, "top-secret").unwrap();
        let content = format!("POST http://a/\n\n< {}\n", secret.display());
        let http = root.join("req.http");
        fs::write(&http, &content).unwrap();

        let error = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content,
            3,
            None,
            vec![root.to_string_lossy().into_owned()],
        )
        .await
        .expect_err("an outside body reference is rejected");
        assert!(
            error.contains("outside the workspace"),
            "clear policy error: {error}"
        );

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[tokio::test]
    async fn resolve_request_applies_directory_header_rules() {
        let root = temp_workspace("resolve-rules");
        fs::write(
            root.join(".headers.json"),
            r#"{"headers": {"X-From-Rules": "fill"}, "rules": [{"url": "api", "override": true, "headers": {"X-Override": "yes"}}]}"#,
        )
        .unwrap();
        let http = root.join("req.http");
        let content = "### a\nGET http://localhost/api\nX-Override: mine\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            2,
            None,
            Vec::new(),
        )
        .await
        .expect("resolve succeeds");
        let request = outcome.request.expect("request present");
        assert!(outcome.resolved);
        // Top-level headers fill gaps the request leaves open.
        assert!(request
            .headers
            .iter()
            .any(|(name, value)| name == "X-From-Rules" && value == "fill"));
        // `override: true` replaces the request's own same-named header.
        let overridden: Vec<&str> = request
            .headers
            .iter()
            .filter(|(name, _)| name == "X-Override")
            .map(|(_, value)| value.as_str())
            .collect();
        assert_eq!(overridden, vec!["yes"]);

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_matches_only_the_request_line() {
        let root = temp_workspace("resolve-line");
        let http = root.join("req.http");
        // 1 `### a` · 2 request · 3 blank · 4 body · 5 blank ·
        // 6 `### b` · 7 request
        let content = "### a\nGET http://one/\n\nbody line\n\n### b\nGET http://two/\n";
        fs::write(&http, content).unwrap();
        let path = http.to_string_lossy().into_owned();

        let second = resolve_request_inner(path.clone(), content.to_string(), 7, None, Vec::new())
            .await
            .expect("request 2's line resolves to request 2");
        assert_eq!(second.request.expect("present").url, "http://two/");

        let body_err = resolve_request_inner(path.clone(), content.to_string(), 4, None, Vec::new())
            .await
            .expect_err("a body line is not a request line — no walk-back");
        assert!(body_err.contains("no request on line 4"), "{body_err}");

        let separator_err = resolve_request_inner(path, content.to_string(), 6, None, Vec::new())
            .await
            .expect_err("a separator line is not a request line");
        assert!(separator_err.contains("no request on line 6"), "{separator_err}");

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_reports_unparsable_buffer() {
        let root = temp_workspace("resolve-parse");
        let http = root.join("req.http");
        fs::write(&http, "GET http://ok/\n").unwrap();
        let path = http.to_string_lossy().into_owned();

        // A buffer without any request has nothing to resolve.
        let empty =
            resolve_request_inner(path.clone(), "# just a comment\n".to_string(), 1, None, Vec::new())
                .await
                .expect_err("no request → nothing to copy");
        assert!(!empty.is_empty(), "{empty}");

        // Mid-edit: a header line still missing its colon fails the parse
        // even though the request line itself is intact. The frontend keeps
        // the last good request list, so the menu can still be open here.
        let broken =
            resolve_request_inner(path, "GET http://ok/\nX-Token\n".to_string(), 1, None, Vec::new())
                .await
                .expect_err("malformed header → nothing to copy");
        assert!(
            broken.contains("X-Token"),
            "names the offending line: {broken}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_degrades_when_environment_is_ambiguous() {
        let root = temp_workspace("resolve-ambiguous");
        fs::write(
            root.join(env::SHARED_ENV_FILE),
            r#"{"dev": {"host": "dev.example.com"}, "prod": {"host": "prod.example.com"}}"#,
        )
        .unwrap();
        let http = root.join("req.http");
        let content = "GET https://{{host}}/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect("the copy still proceeds");
        assert!(!outcome.resolved, "no environment → placeholders kept");
        assert!(outcome.request.expect("present").url.contains("{{host}}"));
        let warning = outcome.warning.expect("ambiguity is surfaced as a warning");
        assert!(
            warning.contains("dev") && warning.contains("prod"),
            "names the environments: {warning}"
        );
        // The core error's Display names the CLI flag `--env`; the GUI
        // has no such flag, so the warning must point at the selector.
        assert!(
            !warning.contains("--env"),
            "GUI warning must not mention the CLI flag: {warning}"
        );
        assert!(
            warning.contains("Run with"),
            "points at the environment selector: {warning}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_warns_on_malformed_header_rules() {
        let root = temp_workspace("resolve-bad-rules");
        fs::write(root.join(".headers.json"), "{not json").unwrap();
        let http = root.join("req.http");
        let content = "GET http://localhost/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect("the copy still proceeds");
        let request = outcome.request.expect("request present");
        assert_eq!(request.url, "http://localhost/api");
        assert!(outcome.resolved);
        let warning = outcome.warning.expect("rule load failure is surfaced");
        assert!(
            warning.contains("invalid headers file") && warning.contains(".headers.json"),
            "names the offending file: {warning}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_warns_when_a_rule_header_cannot_be_substituted() {
        let root = temp_workspace("resolve-rule-vars");
        fs::write(
            root.join(".headers.json"),
            r#"{"headers": {"X-Rule": "{{missing}}"}}"#,
        )
        .unwrap();
        let http = root.join("req.http");
        let content = "GET http://localhost/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect("the copy still proceeds");
        let request = outcome.request.expect("request present");
        // The rule failed to apply, so the request keeps its own headers.
        assert!(request.headers.is_empty());
        assert!(outcome.resolved);
        let warning = outcome.warning.expect("rule apply failure is surfaced");
        assert!(
            warning.contains("undefined variable") && warning.contains("missing"),
            "names the undefined variable: {warning}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_warns_on_unknown_environment() {
        let root = temp_workspace("resolve-unknown-env");
        fs::write(
            root.join(env::SHARED_ENV_FILE),
            r#"{"dev": {"host": "example.com"}}"#,
        )
        .unwrap();
        let http = root.join("req.http");
        let content = "GET https://{{host}}/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            Some("nope".to_string()),
            Vec::new(),
        )
        .await
        .expect("the copy still proceeds");
        let request = outcome.request.expect("request present");
        assert!(!outcome.resolved, "no variables → placeholders kept");
        assert!(request.url.contains("{{host}}"));
        let warning = outcome.warning.expect("unknown environment is surfaced");
        assert!(
            warning.contains("environment not found") && warning.contains("nope"),
            "names the missing environment: {warning}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_warns_on_corrupt_environment_file() {
        let root = temp_workspace("resolve-corrupt-env");
        fs::write(root.join(env::SHARED_ENV_FILE), "{broken").unwrap();
        let http = root.join("req.http");
        let content = "GET https://{{host}}/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect("the copy still proceeds");
        let request = outcome.request.expect("request present");
        assert!(!outcome.resolved, "no variables → placeholders kept");
        assert!(request.url.contains("{{host}}"));
        let warning = outcome.warning.expect("env parse failure is surfaced");
        assert!(
            warning.contains("invalid environment file"),
            "names the failure: {warning}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_keeps_the_environment_warning_when_rules_also_fail() {
        let root = temp_workspace("resolve-warning-order");
        fs::write(
            root.join(env::SHARED_ENV_FILE),
            r#"{"dev": {"host": "dev.example.com"}, "prod": {"host": "prod.example.com"}}"#,
        )
        .unwrap();
        fs::write(root.join(".headers.json"), "{not json").unwrap();
        let http = root.join("req.http");
        let content = "GET https://{{host}}/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect("the copy still proceeds");
        let warning = outcome.warning.expect("the env failure is surfaced first");
        assert!(
            warning.contains("Run with"),
            "the environment warning wins: {warning}"
        );
        assert!(
            !warning.contains("invalid headers file"),
            "the later rule warning must not replace it: {warning}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_prefers_session_values_over_environment() {
        let root = temp_workspace("resolve-session");
        fs::write(
            root.join(env::SHARED_ENV_FILE),
            r#"{"dev": {"host": "env.example.com"}}"#,
        )
        .unwrap();
        fs::write(
            root.join(httpc_core::session::SESSION_FILE),
            r#"{"dev": {"host": "session.example.com"}}"#,
        )
        .unwrap();
        let http = root.join("req.http");
        let content = "GET https://{{host}}/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            Some("dev".to_string()),
            Vec::new(),
        )
        .await
        .expect("resolve succeeds");
        let request = outcome.request.expect("request present");
        assert!(outcome.resolved);
        assert!(outcome.warning.is_none());
        assert_eq!(request.url, "https://session.example.com/api");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn path_policy_rejects_outside_paths_and_accepts_roots_and_grants() {
        let root = temp_workspace("policy");
        let ws = root.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let settings = SettingsStore::open(root.join("settings.toml"));
        settings
            .add_workspace_root(ws.to_string_lossy().as_ref())
            .unwrap();
        let policy = PathPolicy::default();

        assert!(
            ensure_allowed(
                ws.join("a.http").to_string_lossy().as_ref(),
                "read",
                &settings,
                &policy
            )
            .is_ok()
        );
        assert!(
            ensure_allowed(
                root.join("outside.http").to_string_lossy().as_ref(),
                "read",
                &settings,
                &policy
            )
            .is_err()
        );

        let picked = root.join("picked.http");
        fs::write(&picked, "GET https://example.com/\n").unwrap();
        policy.grant(&picked);
        assert!(
            ensure_allowed(
                picked.to_string_lossy().as_ref(),
                "read",
                &settings,
                &policy
            )
            .is_ok()
        );
        assert!(
            ensure_allowed(
                root.join("sibling.http").to_string_lossy().as_ref(),
                "read",
                &settings,
                &policy
            )
            .is_err()
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn changed_absolute_output_dirs_need_a_trusted_root() {
        let root = temp_workspace("output-policy");
        let ws = root.join("ws");
        let outside = root.join("out");
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let settings = SettingsStore::open(root.join("settings.toml"));
        settings
            .add_workspace_root(ws.to_string_lossy().as_ref())
            .unwrap();
        let policy = PathPolicy::default();

        let current = settings.get();
        let mut draft = current.clone();
        draft.response_output.dir = outside.to_string_lossy().into_owned();
        assert!(validate_output_changes(&current, &draft, &settings, &policy).is_err());

        // A picker grant (or a path inside a root) is accepted.
        policy.grant(&outside);
        assert!(validate_output_changes(&current, &draft, &settings, &policy).is_ok());

        draft.response_output.dir = ws.join("out").to_string_lossy().into_owned();
        assert!(validate_output_changes(&current, &draft, &settings, &policy).is_ok());

        // Relative output dirs resolve under a root.
        draft.response_output.dir = "out".into();
        assert!(validate_output_changes(&current, &draft, &settings, &policy).is_ok());

        // Unchanged absolute values stay trusted across restarts.
        let mut trusted = current.clone();
        trusted.response_output.dir = outside.to_string_lossy().into_owned();
        assert!(validate_output_changes(&trusted, &trusted, &settings, &policy).is_ok());

        let _ = fs::remove_dir_all(&root);
    }
}
