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

/// Await a native folder picker without parking a Tokio worker: the
/// dialog runs on the platform UI thread and reports through a channel.
async fn pick_folder_dialog(
    app: &tauri::AppHandle,
    title: Option<String>,
) -> Result<Option<PathBuf>, IpcError> {
    let mut dialog = app.dialog().file();
    if let Some(title) = title {
        dialog = dialog.set_title(title);
    }
    let (sender, receiver) = tokio::sync::oneshot::channel();
    dialog.pick_folder(move |folder| {
        let _ = sender.send(folder);
    });
    let Some(folder) = receiver.await.ok().flatten() else {
        return Ok(None);
    };
    folder
        .into_path()
        .map(Some)
        .map_err(|error| IpcError::new("dialog", error.to_string()))
}

/// File-picker variant of [`pick_folder_dialog`].
async fn pick_file_dialog(
    app: &tauri::AppHandle,
    filters: Vec<FileDialogFilter>,
    title: Option<String>,
) -> Result<Option<PathBuf>, IpcError> {
    let mut dialog = app.dialog().file();
    if let Some(title) = title {
        dialog = dialog.set_title(title);
    }
    for filter in filters {
        let extensions: Vec<&str> = filter.extensions.iter().map(String::as_str).collect();
        dialog = dialog.add_filter(&filter.name, &extensions);
    }
    let (sender, receiver) = tokio::sync::oneshot::channel();
    dialog.pick_file(move |file| {
        let _ = sender.send(file);
    });
    let Some(file) = receiver.await.ok().flatten() else {
        return Ok(None);
    };
    file.into_path()
        .map(Some)
        .map_err(|error| IpcError::new("dialog", error.to_string()))
}

/// Canonicalize a picked directory off the async worker.
async fn canonicalize_dir(path: PathBuf) -> Result<PathBuf, IpcError> {
    tokio::task::spawn_blocking(move || {
        if !path.is_dir() {
            return Err(IpcError::new(
                "invalid_path",
                format!("not a folder: {}", path.display()),
            ));
        }
        std::fs::canonicalize(&path).map_err(IpcError::from)
    })
    .await
    .map_err(|error| IpcError::new("dialog", error.to_string()))?
}

/// Canonicalize a picked file off the async worker.
async fn canonicalize_file(path: PathBuf) -> Result<PathBuf, IpcError> {
    tokio::task::spawn_blocking(move || std::fs::canonicalize(&path).map_err(IpcError::from))
        .await
        .map_err(|error| IpcError::new("dialog", error.to_string()))?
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
    let Some(path) = pick_folder_dialog(&app, title).await? else {
        return Ok(None);
    };
    let canonical = canonicalize_dir(path).await?;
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
///
/// Access is granted **only for roots the store actually adopted**: the
/// renderer-supplied list is never trusted directly, so a replayed or
/// forged migration call cannot widen the path allowlist.
#[tauri::command]
pub async fn migrate_workspace_roots(
    roots: Vec<String>,
    store: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<String>, IpcError> {
    migrate_workspace_roots_inner(roots, store.inner().clone(), policy.inner()).await
}

/// Validation-free core of [`migrate_workspace_roots`] (unit tests call this).
async fn migrate_workspace_roots_inner(
    roots: Vec<String>,
    store: SettingsStore,
    policy: &PathPolicy,
) -> Result<Vec<String>, IpcError> {
    let outcome = tokio::task::spawn_blocking(move || {
        store
            .migrate_workspace_roots(adoptable_roots(roots))
            .map_err(|message| IpcError::new("settings", message))
    })
    .await??;
    for root in &outcome.adopted {
        policy.grant(Path::new(root));
    }
    Ok(outcome.roots)
}

/// Canonicalize renderer-supplied legacy roots and keep only existing
/// directories. Anything else is dropped before the store sees it.
fn adoptable_roots(roots: Vec<String>) -> Vec<String> {
    roots
        .into_iter()
        .filter_map(|root| std::fs::canonicalize(PathBuf::from(root)).ok())
        .filter(|path| path.is_dir())
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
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
    let Some(path) = pick_file_dialog(&app, filters, title).await? else {
        return Ok(None);
    };
    let canonical = canonicalize_file(path).await?;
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
    let Some(path) = pick_folder_dialog(&app, title).await? else {
        return Ok(None);
    };
    let canonical = canonicalize_dir(path).await?;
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
    ensure_folders_allowed(&folders, &settings, &policy)?;
    let ignored_dirs = settings.snapshot().ignored_dirs.clone();
    scan_workspace_inner(folders, ignored_dirs).await
}

/// Every folder handed to a scan command must pass the path policy.
fn ensure_folders_allowed(
    folders: &[String],
    settings: &SettingsStore,
    policy: &PathPolicy,
) -> Result<(), IpcError> {
    for folder in folders {
        ensure_allowed(folder, "scan", settings, policy)?;
    }
    Ok(())
}

async fn scan_workspace_inner(
    folders: Vec<String>,
    ignored_dirs: Vec<String>,
) -> Result<Vec<httpc_core::facade::workspace::ScanNode>, IpcError> {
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
    ensure_folders_allowed(&folders, &settings, &policy)?;
    let ignored_dirs = settings.snapshot().ignored_dirs.clone();
    list_workspace_dirs_inner(folders, ignored_dirs).await
}

async fn list_workspace_dirs_inner(
    folders: Vec<String>,
    ignored_dirs: Vec<String>,
) -> Result<Vec<httpc_core::facade::workspace::ScanNode>, IpcError> {
    let nodes = tokio::task::spawn_blocking(move || {
        let roots: Vec<PathBuf> = folders.iter().map(PathBuf::from).collect();
        httpc_core::facade::workspace::list_directories(&roots, &ignored_dirs)
    })
    .await?;
    Ok(nodes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "httpc-workspace-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn adoptable_roots_keeps_only_existing_directories() {
        let dir = temp_dir("adoptable");
        let missing = dir.join("missing");

        let roots = adoptable_roots(vec![
            dir.to_string_lossy().into_owned(),
            missing.to_string_lossy().into_owned(),
        ]);

        assert_eq!(roots.len(), 1);
        assert_eq!(
            roots[0],
            std::fs::canonicalize(&dir).unwrap().to_string_lossy()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migration_grants_only_roots_the_store_adopted() {
        let dir = temp_dir("migration");
        let candidate = dir.join("candidate");
        std::fs::create_dir_all(&candidate).unwrap();
        let store = SettingsStore::open(dir.join("settings.toml"));
        let policy = PathPolicy::default();
        let roots = vec![candidate.to_string_lossy().into_owned()];

        // A non-empty backend list wins: nothing is adopted and nothing may
        // be granted, even though the renderer supplied an existing dir.
        store.add_workspace_root("C:/already-owned").unwrap();
        let outcome = store
            .migrate_workspace_roots(adoptable_roots(roots.clone()))
            .unwrap();
        for root in &outcome.adopted {
            policy.grant(Path::new(root));
        }
        assert!(outcome.adopted.is_empty());
        assert!(!policy.allows(&candidate, &[]));

        // Fresh store: the same call adopts and grants exactly that root.
        let fresh = SettingsStore::open(dir.join("fresh.toml"));
        let outcome = fresh
            .migrate_workspace_roots(adoptable_roots(roots))
            .unwrap();
        for root in &outcome.adopted {
            policy.grant(Path::new(root));
        }
        assert_eq!(outcome.adopted.len(), 1);
        assert!(policy.allows(&candidate, &[]));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn canonicalize_dir_rejects_files_and_missing_paths_error() {
        let dir = temp_dir("canonicalize");
        let file = dir.join("a.http");
        std::fs::write(&file, "GET http://x/\n").unwrap();

        let canonical = canonicalize_dir(dir.clone()).await.unwrap();
        assert_eq!(canonical, std::fs::canonicalize(&dir).unwrap());

        let error = canonicalize_dir(file).await.unwrap_err();
        assert_eq!(error.code, "invalid_path");

        assert!(canonicalize_file(dir.join("missing.http")).await.is_err());
    }

    #[tokio::test]
    async fn scan_and_list_workspace_inner_prune_ignored_directories() {
        let dir = temp_dir("scan-inner");
        std::fs::write(dir.join("a.http"), "GET http://x/\n").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/b.http"), "GET http://x/\n").unwrap();
        std::fs::create_dir_all(dir.join("node_modules")).unwrap();
        std::fs::write(dir.join("node_modules/c.http"), "GET http://x/\n").unwrap();

        let folders = vec![dir.to_string_lossy().into_owned()];
        let ignored = vec!["node_modules".to_string()];

        let nodes = scan_workspace_inner(folders.clone(), ignored.clone())
            .await
            .unwrap();
        assert_eq!(nodes.len(), 1);
        let root = &nodes[0];
        let names: Vec<&str> = root
            .children
            .as_ref()
            .expect("root children")
            .iter()
            .map(|node| node.name.as_str())
            .collect();
        assert!(names.contains(&"a.http"));
        assert!(names.contains(&"sub"));
        assert!(!names.contains(&"node_modules"));

        let dirs = list_workspace_dirs_inner(folders, ignored).await.unwrap();
        let root_dirs: Vec<&str> = dirs[0]
            .children
            .as_ref()
            .expect("root dirs")
            .iter()
            .map(|node| node.name.as_str())
            .collect();
        assert!(root_dirs.contains(&"sub"));
        assert!(!root_dirs.contains(&"node_modules"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn migrate_workspace_roots_inner_grants_only_adopted_roots() {
        let dir = temp_dir("migrate-inner");
        let first = dir.join("first");
        let second = dir.join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let store = SettingsStore::open(dir.join("settings.toml"));
        let policy = PathPolicy::default();

        let roots = migrate_workspace_roots_inner(
            vec![first.to_string_lossy().into_owned()],
            store.clone(),
            &policy,
        )
        .await
        .expect("migration succeeds");
        assert_eq!(roots.len(), 1);
        assert!(policy.allows(&first, &[]));

        // The backend list is no longer empty: a second migration adopts
        // nothing and must not grant the renderer-supplied directory.
        let roots = migrate_workspace_roots_inner(
            vec![second.to_string_lossy().into_owned()],
            store,
            &policy,
        )
        .await
        .expect("migration succeeds");
        assert_eq!(roots.len(), 1);
        assert!(!policy.allows(&second, &[]));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_folders_must_pass_the_path_policy() {
        let dir = temp_dir("scan-policy");
        let root = dir.join("root");
        let outside = dir.join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let store = SettingsStore::open(dir.join("settings.toml"));
        store.add_workspace_root(&root.to_string_lossy()).unwrap();
        let policy = PathPolicy::default();

        let folders = vec![root.to_string_lossy().into_owned()];
        assert!(ensure_folders_allowed(&folders, &store, &policy).is_ok());

        let folders = vec![outside.to_string_lossy().into_owned()];
        let error = ensure_folders_allowed(&folders, &store, &policy)
            .expect_err("a folder outside the roots is rejected");
        assert_eq!(error.code, "file_access_denied");

        // A session grant (native picker) widens the allowlist.
        policy.grant(&outside);
        assert!(ensure_folders_allowed(&folders, &store, &policy).is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
