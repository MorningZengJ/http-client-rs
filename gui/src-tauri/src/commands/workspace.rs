//! Workspace pickers, root management, and directory scans.

use std::path::{Path, PathBuf};

use tauri_plugin_dialog::DialogExt;

use crate::path_policy::PathPolicy;
use crate::settings::SettingsStore;

use super::ipc::{IpcError, ensure_allowed};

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
) -> Result<Option<Vec<String>>, IpcError> {
    let mut dialog = app.dialog().file();
    if let Some(title) = title {
        dialog = dialog.set_title(title);
    }
    let Some(folder) = dialog.blocking_pick_folder() else {
        return Ok(None);
    };
    let path = folder
        .into_path()
        .map_err(|error| IpcError::new("dialog", error.to_string()))?;
    if !path.is_dir() {
        return Err(IpcError::new(
            "invalid_path",
            format!("not a folder: {}", path.display()),
        ));
    }
    let canonical = std::fs::canonicalize(&path)?;
    policy.grant(&canonical);
    let store = store.inner().clone();
    let root = canonical.to_string_lossy().into_owned();
    let roots = tokio::task::spawn_blocking(move || {
        store
            .add_workspace_root(&root)
            .map_err(|message| IpcError::new("settings", message))
    })
    .await??;
    Ok(Some(roots))
}

/// Drop one workspace root (the folder was unmounted, not deleted).
#[tauri::command]
pub async fn remove_workspace_root(
    path: String,
    store: tauri::State<'_, SettingsStore>,
) -> Result<Vec<String>, IpcError> {
    let store = store.inner().clone();
    tokio::task::spawn_blocking(move || {
        store
            .remove_workspace_root(&path)
            .map_err(|message| IpcError::new("settings", message))
    })
    .await?
}

/// One-time adoption of roots older builds kept in localStorage. Only
/// existing directories are accepted, and only while the backend list is
/// still empty (see [`SettingsStore::migrate_workspace_roots`]).
#[tauri::command]
pub async fn migrate_workspace_roots(
    roots: Vec<String>,
    store: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<String>, IpcError> {
    let existing: Vec<String> = roots
        .into_iter()
        .filter(|root| Path::new(root).is_dir())
        .collect();
    for root in &existing {
        policy.grant(Path::new(root));
    }
    let store = store.inner().clone();
    tokio::task::spawn_blocking(move || {
        store
            .migrate_workspace_roots(existing)
            .map_err(|message| IpcError::new("settings", message))
    })
    .await?
}

/// Open-file picker. The selected file is granted for this session so
/// the subsequent `open_file` / `save_file` calls pass the policy.
#[tauri::command]
pub async fn pick_file(
    app: tauri::AppHandle,
    policy: tauri::State<'_, PathPolicy>,
    filters: Vec<FileDialogFilter>,
    title: Option<String>,
) -> Result<Option<String>, IpcError> {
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
    let path = file
        .into_path()
        .map_err(|error| IpcError::new("dialog", error.to_string()))?;
    let canonical = std::fs::canonicalize(&path)?;
    policy.grant(&canonical);
    Ok(Some(canonical.to_string_lossy().into_owned()))
}

/// Folder picker for settings that write files (response output).
#[tauri::command]
pub async fn pick_directory(
    app: tauri::AppHandle,
    policy: tauri::State<'_, PathPolicy>,
    title: Option<String>,
) -> Result<Option<String>, IpcError> {
    let mut dialog = app.dialog().file();
    if let Some(title) = title {
        dialog = dialog.set_title(title);
    }
    let Some(folder) = dialog.blocking_pick_folder() else {
        return Ok(None);
    };
    let path = folder
        .into_path()
        .map_err(|error| IpcError::new("dialog", error.to_string()))?;
    let canonical = std::fs::canonicalize(&path)?;
    policy.grant(&canonical);
    Ok(Some(canonical.to_string_lossy().into_owned()))
}

/// Recursively scan mounted workspace folders and return a tree of
/// relevant files. The scan policy (file filtering, pruning, budget,
/// hidden-directory skip) lives in [`httpc_core::facade::workspace`]; this command
/// only forwards the ignored directories from settings and runs the walk
/// off the main thread.
#[tauri::command]
pub async fn scan_workspace(
    folders: Vec<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<httpc_core::facade::workspace::ScanNode>, IpcError> {
    for folder in &folders {
        ensure_allowed(folder, "scan", &settings, &policy)?;
    }
    let ignored_dirs = settings.snapshot().ignored_dirs.clone();
    let nodes = tokio::task::spawn_blocking(move || {
        let roots: Vec<PathBuf> = folders.iter().map(PathBuf::from).collect();
        httpc_core::facade::workspace::scan_workspace(&roots, &ignored_dirs)
    })
    .await?;
    Ok(nodes)
}

/// Every directory under the mounted folders (roots included, empty
/// folders kept) for directory-scoped response-output settings. Hidden
/// and settings-ignored directories are skipped.
#[tauri::command]
pub async fn list_workspace_dirs(
    folders: Vec<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<httpc_core::facade::workspace::ScanNode>, IpcError> {
    for folder in &folders {
        ensure_allowed(folder, "scan", &settings, &policy)?;
    }
    let ignored_dirs = settings.snapshot().ignored_dirs.clone();
    let nodes = tokio::task::spawn_blocking(move || {
        let roots: Vec<PathBuf> = folders.iter().map(PathBuf::from).collect();
        httpc_core::facade::workspace::list_directories(&roots, &ignored_dirs)
    })
    .await?;
    Ok(nodes)
}
