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
/// `ignored_dirs` is supplied by the caller — the backend carries no
/// policy. Today the frontend passes a placeholder default; the future
/// GUI settings page owns this configuration.
#[tauri::command]
pub async fn scan_workspace(
    folders: Vec<String>,
    ignored_dirs: Vec<String>,
) -> Result<Vec<WorkspaceNode>, String> {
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

/// Files the workspace shows: request files and environment configs.
fn is_relevant_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".http") || lower.ends_with(".rest") {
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
        fs::create_dir_all(root.join("nested/deep")).unwrap();
        fs::write(root.join("nested/deep/inner.http"), "GET http://b/\n").unwrap();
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
        assert!(names.contains(&"nested"));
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
}
