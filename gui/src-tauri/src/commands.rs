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

fn to_string<E: std::fmt::Display>(error: E) -> String {
    error.to_string()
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
/// frontend subtracts 1 from Monaco's 1-based position).
#[tauri::command]
pub fn completions(
    path: String,
    content: String,
    line: usize,
    column: usize,
    environment: Option<String>,
) -> Result<Vec<CompletionItem>, String> {
    let vars = analysis_vars(Path::new(&path), environment.as_deref());
    Ok(analyze::completions(&content, line, column, &vars))
}

/// Run one request (or every request when `all` is true) from the
/// editor buffer. Selection: `name` wins over `index`; both `None` picks
/// the first request. Returns one result per executed request.
#[tauri::command]
pub async fn run(
    path: String,
    content: String,
    name: Option<String>,
    index: Option<usize>,
    all: bool,
    environment: Option<String>,
    vars: Vec<String>,
) -> Result<Vec<RunResult>, String> {
    let cli_vars = env::parse_var_assignments(&vars).map_err(to_string)?;
    let options = RunOptions {
        env_name: environment,
        cli_vars,
        exec: httpc_core::exec::ExecOptions::default(),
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
