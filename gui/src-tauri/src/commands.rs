//! Tauri IPC surface for the GUI.
//!
//! Commands are thin wrappers over `httpc-core`: they map errors to
//! strings, assemble editor context (environment + session variables),
//! and pass in-memory buffers so unsaved edits can be analyzed and run.
//! Positions crossing this boundary are 0-based (Monaco positions are
//! converted in the frontend).

use std::path::{Path, PathBuf};

use httpc_core::analyze::{self, CompletionItem, Diagnostic};
use httpc_core::vars::VarMap;
use httpc_core::{RunOptions, RunResult, env, parser};

use crate::settings::{AppSettings, SettingsStore};

/// Render an error together with its full cause chain (TLS, DNS, IO
/// roots …) — the GUI banner shows this verbatim, so a bare
/// `Display` ("error sending request for url") would hide the cause.
fn to_string<E: std::error::Error + 'static>(error: E) -> String {
    httpc_core::display_chain(&error)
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

/// Variable set for analysis. Uses the selected environment when it
/// resolves; otherwise falls back to the union of every environment so
/// that unfinished environment selection does not produce a storm of
/// false "undefined variable" warnings.
fn analysis_vars(path: &Path, environment: Option<&str>) -> VarMap {
    if let Ok((_, vars)) = httpc_core::context_vars(path, environment) {
        return vars;
    }
    let mut vars = VarMap::new();
    if let Ok(environments) = env::load_environments(path) {
        for env_vars in environments.environments.values() {
            vars.extend(env_vars.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
    }
    vars.insert(
        "$historyFolder".to_string(),
        ".httpc-history".to_string(),
    );
    vars
}

/// Open a `.http` file: content plus enough context to populate the UI.
///
/// Parse failures do not fail the open (the file may be mid-edit);
/// `requests` is then empty and diagnostics explain what is wrong.
#[tauri::command]
pub fn open_file(path: String) -> Result<OpenedFile, String> {
    let file_path = PathBuf::from(&path);
    let content = std::fs::read_to_string(&file_path).map_err(to_string)?;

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
}

/// Re-parse the editor buffer to refresh the request list. Returns an
/// error when the buffer does not parse; the frontend keeps the last
/// good list in that case.
#[tauri::command]
pub fn list_requests(path: String, content: String) -> Result<Vec<RequestSummary>, String> {
    let file = parser::parse_str(&content, Path::new(&path)).map_err(to_string)?;
    Ok(summarize(&file))
}

/// Requests of a `.http` file **on disk** — powers `runRequest("…")`
/// name completions inside interceptor scripts, where the target file
/// is usually not open in a tab (no buffer to re-parse).
#[tauri::command]
pub fn requests_in_file(path: String) -> Result<Vec<RequestSummary>, String> {
    let file = parser::parse_file(Path::new(&path)).map_err(to_string)?;
    Ok(summarize(&file))
}

/// Diagnostics for the editor buffer (0-based positions).
#[tauri::command]
pub fn diagnostics(
    path: String,
    content: String,
    environment: Option<String>,
) -> Result<Vec<Diagnostic>, String> {
    let vars = analysis_vars(Path::new(&path), environment.as_deref());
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
) -> Result<Vec<CompletionItem>, String> {
    let vars = analysis_vars(Path::new(&path), environment.as_deref());
    let ignore_case = settings.get().completion_ignore_case;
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
}

/// Run one request (or every request when `all` is true) from the
/// editor buffer. Selection: `name` wins over `index`; both `None` picks
/// the first request. Returns one result per executed request.
#[tauri::command]
pub async fn run(
    request: RunRequest,
    settings: tauri::State<'_, SettingsStore>,
    app: tauri::AppHandle,
) -> Result<Vec<RunResult>, String> {
    let RunRequest {
        path,
        content,
        name,
        index,
        all,
        environment,
        vars,
    } = request;
    let cli_vars = env::parse_var_assignments(&vars).map_err(to_string)?;
    let settings_snapshot = settings.get();
    let interceptors = if settings_snapshot.interceptors_enabled {
        httpc_core::intercept::InterceptorMode::Enabled
    } else {
        httpc_core::intercept::InterceptorMode::Disabled
    };
    let options = RunOptions {
        env_name: environment,
        cli_vars,
        // Timeout, TLS policy and proxy come from settings — a
        // snapshot taken before any await, so later saves don't race.
        exec: settings_snapshot.exec_options(),
        interceptors,
        script_cache_dir: Some(script_cache_dir(&app)?),
        // Auto-save every response body beside the .http file; the
        // frontend inserts the matching `<>` reference into the buffer.
        auto_save: true,
    };
    let file_path = PathBuf::from(&path);

    if all {
        return httpc_core::run_all_str(&content, &file_path, &options)
            .await
            .map_err(to_string);
    }

    let result =
        httpc_core::run_str(&content, &file_path, name.as_deref(), index, &options)
            .await
            .map_err(to_string)?;
    Ok(vec![result])
}

/// Write the editor buffer back to disk.
#[tauri::command]
pub fn save_file(path: String, content: String) -> Result<(), String> {
    std::fs::write(&path, content).map_err(to_string)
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
pub fn load_history(app: tauri::AppHandle) -> Result<String, String> {
    use tauri::Manager;
    let path = app
        .path()
        .app_config_dir()
        .map_err(to_string)?
        .join("history.json");
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Ok("[]".to_string())
        }
        Err(err) => Err(to_string(err)),
    }
}

/// Persist the whole history via temp-file + rename: a crash mid-write
/// leaves the previous `history.json` intact instead of a torn file.
#[tauri::command]
pub fn save_history(app: tauri::AppHandle, contents: String) -> Result<(), String> {
    use tauri::Manager;
    let dir = app.path().app_config_dir().map_err(to_string)?;
    std::fs::create_dir_all(&dir).map_err(to_string)?;
    let tmp = dir.join("history.json.tmp");
    std::fs::write(&tmp, &contents).map_err(to_string)?;
    std::fs::rename(&tmp, dir.join("history.json")).map_err(to_string)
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
) -> Option<VariableDefinition> {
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

/// Resolve a file reference (`< ./body.json`, `>> out.json`) against
/// the `.http` file's directory, substituting `{{…}}` variables.
/// `null` when substitution fails or the file does not exist.
#[tauri::command]
pub fn jump_file_reference(
    path: String,
    reference: String,
    environment: Option<String>,
) -> Option<String> {
    let vars = analysis_vars(Path::new(&path), environment.as_deref());
    httpc_core::navigate::resolve_file_reference(Path::new(&path), &reference, &vars)
        .map(|file| file.to_string_lossy().into_owned())
}

/// Current settings snapshot (settings dialog initial values + the
/// frontend's live UI effects: font, editor, shortcuts, auto-save).
#[tauri::command]
pub fn get_settings(settings: tauri::State<'_, SettingsStore>) -> AppSettings {
    settings.get()
}

/// The proxy URL the saved settings actually resolve to (status bar
/// readout); `None` when traffic goes out directly or follows the
/// shell environment.
#[tauri::command]
pub fn effective_proxy(settings: tauri::State<'_, SettingsStore>) -> Option<String> {
    let options = settings.get().exec_options();
    httpc_core::exec::effective_proxy_url(&options.proxy)
}

/// Persist the full settings tree to `settings.toml`.
#[tauri::command]
pub fn save_settings(settings: AppSettings, store: tauri::State<'_, SettingsStore>) -> Result<(), String> {
    store.save(settings)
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
    store.set_last_test_url(&url)?;
    Ok(result)
}

/// Create a new file with the given content. Fails when the path
/// already exists — creation must never clobber an existing file
/// (overwriting is `save_file`'s job, after an explicit save).
#[tauri::command]
pub fn create_file(path: String, content: String) -> Result<(), String> {
    use std::fs::OpenOptions;
    use std::io::Write;

    // The New File dialog accepts `a/b/name` — create missing parents so
    // nested names land; `create_new` below still refuses to clobber.
    if let Some(parent) = Path::new(&path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(to_string)?;
        }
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
}

/// One node of the workspace tree returned by [`scan_workspace`].
#[derive(serde::Serialize)]
pub struct WorkspaceNode {
    /// Absolute path (files and directories alike).
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    /// Present on directories only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<WorkspaceNode>>,
}

const MAX_DEPTH: usize = 12;
const MAX_NODES: usize = 5_000;

/// Recursively scan mounted workspace folders and return a tree of
/// relevant files: `.http` / `.rest` request files plus environment
/// configuration JSON. Directories without any relevant descendant are
/// pruned; hidden directories are skipped.
///
/// Skipped directory names come from the settings store — the backend
/// carries no hardcoded policy.
#[tauri::command]
pub async fn scan_workspace(
    folders: Vec<String>,
    settings: tauri::State<'_, SettingsStore>,
) -> Result<Vec<WorkspaceNode>, String> {
    let ignored_dirs = settings.get().ignored_dirs;
    tokio::task::spawn_blocking(move || {
        let mut budget = MAX_NODES;
        let mut trees = Vec::with_capacity(folders.len());
        for folder in folders {
            let root = PathBuf::from(&folder);
            if !root.is_dir() {
                continue;
            }
            let name = root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| folder.clone());
            if let Some(children) = scan_dir(&root, 1, &mut budget, &ignored_dirs) {
                trees.push(WorkspaceNode {
                    path: folder,
                    name,
                    is_dir: true,
                    children: Some(children),
                });
            }
        }
        Ok(trees)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn scan_dir(
    dir: &Path,
    depth: usize,
    budget: &mut usize,
    ignored_dirs: &[String],
) -> Option<Vec<WorkspaceNode>> {
    if depth > MAX_DEPTH || *budget == 0 {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    let mut children: Vec<WorkspaceNode> = Vec::new();
    for entry in entries.flatten() {
        if *budget == 0 {
            break;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if name.starts_with('.') || ignored_dirs.contains(&name) {
                continue;
            }
            if let Some(sub) = scan_dir(&path, depth + 1, budget, ignored_dirs) {
                // Prune directories with no relevant files beneath them.
                if !sub.is_empty() {
                    children.push(WorkspaceNode {
                        path: path.to_string_lossy().into_owned(),
                        name,
                        is_dir: true,
                        children: Some(sub),
                    });
                }
            }
        } else if file_type.is_file() && is_relevant_file(&name) {
            *budget -= 1;
            children.push(WorkspaceNode {
                path: path.to_string_lossy().into_owned(),
                name,
                is_dir: false,
                children: None,
            });
        }
    }
    children.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Some(children)
}

/// Files the workspace shows: request files, environment configs, and
/// directory interceptors.
fn is_relevant_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".http") || lower.ends_with(".rest") {
        return true;
    }
    // Directory interceptors (`auth.interceptor.js|ts`).
    if lower.ends_with(".interceptor.js") || lower.ends_with(".interceptor.ts") {
        return true;
    }
    // Environment / session configuration JSON only (not every JSON blob).
    lower == "http-client.env.json"
        || lower == "http-client.private.env.json"
        || lower == ".httpc-session.json"
        || lower.ends_with(".env.json")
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

    #[test]
    fn scan_filters_prunes_and_ignores() {
        let root = temp_workspace("scan");
        // Relevant files at several depths.
        fs::write(root.join("api.http"), "GET http://a/\n").unwrap();
        fs::write(root.join("http-client.env.json"), "{}").unwrap();
        fs::write(root.join("readme.txt"), "irrelevant").unwrap();
        // Interceptor files show up; a non-matching name does not.
        fs::write(root.join("auth.interceptor.js"), "export {};").unwrap();
        fs::write(root.join("interceptor.js"), "// bare name, not a match").unwrap();
        fs::create_dir_all(root.join("nested/deep")).unwrap();
        fs::write(root.join("nested/deep/inner.http"), "GET http://b/\n").unwrap();
        // Directory holding ONLY an interceptor must not be pruned.
        fs::create_dir_all(root.join("only-interceptor")).unwrap();
        fs::write(root.join("only-interceptor/log.ts"), "").unwrap();
        fs::write(
            root.join("only-interceptor/trace.interceptor.ts"),
            "export {};",
        )
        .unwrap();
        // Empty directory: must be pruned.
        fs::create_dir_all(root.join("empty-dir")).unwrap();
        // Ignored directory: never traversed even with relevant files.
        fs::create_dir_all(root.join("node_modules")).unwrap();
        fs::write(root.join("node_modules/leak.http"), "GET http://c/\n").unwrap();

        let mut budget = MAX_NODES;
        let children = scan_dir(&root, 1, &mut budget, &["node_modules".to_string()])
            .expect("root should scan");

        let names: Vec<&str> = children.iter().map(|n| n.name.as_str()).collect();
        assert!(names.contains(&"api.http"));
        assert!(names.contains(&"http-client.env.json"));
        assert!(names.contains(&"auth.interceptor.js"));
        assert!(names.contains(&"only-interceptor"));
        assert!(!names.contains(&"interceptor.js"), "bare name is not a match");
        assert!(!names.contains(&"readme.txt"), "irrelevant files hidden");
        assert!(!names.contains(&"empty-dir"), "empty dirs pruned");
        assert!(!names.contains(&"node_modules"), "ignored dirs skipped");

        // Directories sort before files.
        let first_dir_pos = children.iter().position(|n| n.is_dir).unwrap();
        let last_file_pos = children.iter().position(|n| !n.is_dir).unwrap();
        assert!(first_dir_pos < last_file_pos);

        // The nested dir carries its descendant.
        let nested = children
            .iter()
            .find(|n| n.name == "nested")
            .expect("nested present");
        let nested_children = nested.children.as_ref().expect("dir has children");
        assert!(nested_children.iter().any(|n| n.name == "deep"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_budget_stops_early() {
        let root = temp_workspace("budget");
        for i in 0..10 {
            fs::write(root.join(format!("req-{i}.http")), "GET http://a/\n").unwrap();
        }
        let mut budget = 3;
        let children = scan_dir(&root, 1, &mut budget, &[]).unwrap();
        assert!(children.len() <= 3, "budget caps nodes");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn create_file_writes_new_and_refuses_overwrite() {
        let root = temp_workspace("create");
        let target = root.join("new.http");

        create_file(
            target.to_string_lossy().into_owned(),
            "GET http://a/\n".to_string(),
        )
        .expect("first create succeeds");
        assert_eq!(fs::read_to_string(&target).unwrap(), "GET http://a/\n");

        let err = create_file(
            target.to_string_lossy().into_owned(),
            "GET http://b/\n".to_string(),
        )
        .expect_err("existing file must not be clobbered");
        assert!(err.contains("already exists"), "clear message: {err}");
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "GET http://a/\n",
            "original content untouched"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn create_file_creates_missing_parent_dirs() {
        let root = temp_workspace("create-nested");
        let target = root.join("a/b/c.http");

        create_file(
            target.to_string_lossy().into_owned(),
            "GET http://a/\n".to_string(),
        )
        .expect("nested create succeeds");
        assert_eq!(fs::read_to_string(&target).unwrap(), "GET http://a/\n");

        let err = create_file(
            target.to_string_lossy().into_owned(),
            "GET http://b/\n".to_string(),
        )
        .expect_err("existing nested file must not be clobbered");
        assert!(err.contains("already exists"), "clear message: {err}");
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "GET http://a/\n",
            "original content untouched"
        );

        let _ = fs::remove_dir_all(&root);
    }
}
