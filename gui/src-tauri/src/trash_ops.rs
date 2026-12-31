//! Recycle-bin deletion plus session-scoped undo/redo.
//!
//! Deletion is only allowed for paths inside one of the caller-provided
//! workspace roots (canonicalized). The undo stack stores the recycle-bin
//! `TrashItem`s for the last 50 operations; restore support is limited to
//! platforms where `trash::os_limited` exists (Windows and Freedesktop
//! Unix).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Manager};

use httpc_core::facade::workspace::{path_key, path_within};

use crate::commands::ipc::IpcError;
use crate::context_cache::ContextCache;
use crate::header_rules_cache::HeaderRulesCache;
use crate::path_policy::PathPolicy;
use crate::roots::{canonical_entry, canonical_roots, dedupe_topmost, removed_roots};
use crate::settings::SettingsStore;

const STACK_CAP: usize = 50;
const RESTORE_SUPPORTED: bool = cfg!(any(
    target_os = "windows",
    all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android"
        ))
    )
));

#[derive(Default)]
pub struct DeleteStacks {
    inner: Mutex<Stacks>,
}

#[derive(Default)]
struct Stacks {
    undo: Vec<DeleteOp>,
    redo: Vec<RedoOp>,
}

struct DeleteOp {
    removed_roots: Vec<String>,
    items: Vec<(String, trash::TrashItem)>,
}

struct RedoOp {
    paths: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct DeletedEntry {
    pub path: String,
    pub is_dir: bool,
    pub undo_available: bool,
}

#[derive(Debug, Serialize)]
pub struct DeleteFailure {
    pub path: String,
    pub error: String,
}

#[derive(Debug, Serialize)]
pub struct DeleteOutcome {
    pub deleted: Vec<DeletedEntry>,
    pub failed: Vec<DeleteFailure>,
    pub removed_roots: Vec<String>,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Debug, Serialize)]
pub struct UndoOutcome {
    pub restored: Vec<String>,
    pub failed: Vec<DeleteFailure>,
    pub restored_roots: Vec<String>,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Debug, Serialize)]
pub struct RedoOutcome {
    pub deleted: Vec<DeletedEntry>,
    pub failed: Vec<DeleteFailure>,
    pub removed_roots: Vec<String>,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[tauri::command]
pub async fn delete_paths(
    app: AppHandle,
    paths: Vec<String>,
    roots: Vec<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<DeleteOutcome, IpcError> {
    let configured: Vec<PathBuf> = settings
        .workspace_roots()
        .into_iter()
        .map(PathBuf::from)
        .collect();
    for root in &roots {
        policy
            .ensure(Path::new(root), &configured, "delete")
            .map_err(|message| IpcError::new("file_access_denied", message).with_path(root))?;
    }
    let cache = app.state::<ContextCache>().inner().clone();
    let rules_cache = app.state::<HeaderRulesCache>().inner().clone();
    let outcome = tokio::task::spawn_blocking(move || delete_blocking(&app, paths, roots))
        .await
        .map_err(|error| IpcError::new("trash", error.to_string()))?
        .map_err(|message| IpcError::new("trash", message))?;
    // Deleted files may include environment or session files.
    cache.clear();
    rules_cache.clear();
    Ok(outcome)
}

#[tauri::command]
pub async fn undo_delete(app: AppHandle) -> Result<Option<UndoOutcome>, IpcError> {
    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(any(target_os = "macos", target_os = "ios", target_os = "android"))
        )
    ))]
    {
        let cache = app.state::<ContextCache>().inner().clone();
        let rules_cache = app.state::<HeaderRulesCache>().inner().clone();
        let outcome = tokio::task::spawn_blocking(move || undo_blocking(&app))
            .await
            .map_err(|error| IpcError::new("trash", error.to_string()))?
            .map_err(|message| IpcError::new("trash", message))?;
        cache.clear();
        rules_cache.clear();
        Ok(outcome)
    }
    #[cfg(not(any(
        target_os = "windows",
        all(
            unix,
            not(any(target_os = "macos", target_os = "ios", target_os = "android"))
        )
    )))]
    {
        let _ = app;
        Ok(None)
    }
}

#[tauri::command]
pub async fn redo_delete(
    app: AppHandle,
    roots: Vec<String>,
) -> Result<Option<RedoOutcome>, IpcError> {
    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(any(target_os = "macos", target_os = "ios", target_os = "android"))
        )
    ))]
    {
        let cache = app.state::<ContextCache>().inner().clone();
        let rules_cache = app.state::<HeaderRulesCache>().inner().clone();
        let outcome = tokio::task::spawn_blocking(move || redo_blocking(&app, roots))
            .await
            .map_err(|error| IpcError::new("trash", error.to_string()))?
            .map_err(|message| IpcError::new("trash", message))?;
        cache.clear();
        rules_cache.clear();
        Ok(outcome)
    }
    #[cfg(not(any(
        target_os = "windows",
        all(
            unix,
            not(any(target_os = "macos", target_os = "ios", target_os = "android"))
        )
    )))]
    {
        let _ = (app, roots);
        Ok(None)
    }
}

/// Keep backend-owned workspace roots in step with deletions and
/// restores: a deleted mount disappears, undo/redo re-adds or removes it.
fn sync_workspace_roots(app: &AppHandle, add: &[String], remove: &[String]) {
    let store = app.state::<SettingsStore>().inner().clone();
    for root in remove {
        if let Err(error) = store.remove_workspace_root(root) {
            log::warn!("failed to remove workspace root {root}: {error}");
        }
    }
    for root in add {
        if let Err(error) = store.add_workspace_root(root) {
            log::warn!("failed to restore workspace root {root}: {error}");
        }
    }
}

fn delete_blocking(
    app: &AppHandle,
    paths: Vec<String>,
    roots: Vec<String>,
) -> Result<DeleteOutcome, String> {
    let deletion = run_deletion(&paths, &roots)?;
    let Deletion {
        deleted,
        failed,
        removed_roots,
        items,
    } = deletion;
    // A deleted mount disappears from the backend-owned root list; undo
    // puts it back.
    sync_workspace_roots(app, &[], &removed_roots);

    let state = app.state::<DeleteStacks>();
    let mut stacks = state
        .inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !deleted.is_empty() {
        // Any effective deletion invalidates the redo branch.
        stacks.redo.clear();
    }
    if !items.is_empty() {
        stacks.undo.push(DeleteOp {
            removed_roots: removed_roots.clone(),
            items,
        });
        trim(&mut stacks.undo);
    }
    let can_undo = !stacks.undo.is_empty();
    let can_redo = !stacks.redo.is_empty();
    drop(stacks);

    Ok(DeleteOutcome {
        deleted,
        failed,
        removed_roots,
        can_undo,
        can_redo,
    })
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(any(target_os = "macos", target_os = "ios", target_os = "android"))
    )
))]
fn undo_blocking(app: &AppHandle) -> Result<Option<UndoOutcome>, String> {
    let state = app.state::<DeleteStacks>();
    // Take the operation under the lock, but never hold it across the
    // recycle-bin restore: slow disk/AV work must not block other stack
    // operations.
    let op = {
        let mut stacks = state
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(op) = stacks.undo.pop() else {
            return Ok(None);
        };
        op
    };

    let mut restored = Vec::new();
    let mut failed = Vec::new();
    let mut leftover_items = Vec::new();
    for (display, item) in &op.items {
        match trash::os_limited::restore_all(std::iter::once(item.clone())) {
            Ok(()) => restored.push(display.clone()),
            Err(error) => {
                failed.push(DeleteFailure {
                    path: display.clone(),
                    error: restore_error_string(&error),
                });
                leftover_items.push((display.clone(), item.clone()));
            }
        }
    }

    let restored_roots: Vec<String> = op
        .removed_roots
        .iter()
        .filter(|root| {
            restored
                .iter()
                .any(|path| path_within(Path::new(root), Path::new(path)))
        })
        .cloned()
        .collect();
    sync_workspace_roots(app, &restored_roots, &[]);

    let (can_undo, can_redo) = {
        let mut stacks = state
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !restored.is_empty() {
            stacks.redo.push(RedoOp {
                paths: restored.clone(),
            });
            trim(&mut stacks.redo);
        }
        if !leftover_items.is_empty() {
            let leftover_paths: Vec<String> = leftover_items
                .iter()
                .map(|(path, _)| path.clone())
                .collect();
            let leftover_roots: Vec<String> = op
                .removed_roots
                .iter()
                .filter(|root| {
                    leftover_paths
                        .iter()
                        .any(|path| path_within(Path::new(root), Path::new(path)))
                })
                .cloned()
                .collect();
            // Keep failures on the undo stack so a later Ctrl+Z can retry
            // once the user resolves the collision.
            stacks.undo.push(DeleteOp {
                removed_roots: leftover_roots,
                items: leftover_items,
            });
            trim(&mut stacks.undo);
        }
        (!stacks.undo.is_empty(), !stacks.redo.is_empty())
    };

    Ok(Some(UndoOutcome {
        restored,
        failed,
        restored_roots,
        can_undo,
        can_redo,
    }))
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(any(target_os = "macos", target_os = "ios", target_os = "android"))
    )
))]
fn redo_blocking(app: &AppHandle, roots: Vec<String>) -> Result<Option<RedoOutcome>, String> {
    let state = app.state::<DeleteStacks>();
    // As in undo: pop under the lock, do the recycle-bin work outside it,
    // then re-lock only to publish the resulting stacks.
    let op = {
        let mut stacks = state
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(op) = stacks.redo.pop() else {
            return Ok(None);
        };
        op
    };

    let deletion = match run_deletion(&op.paths, &roots) {
        Ok(deletion) => deletion,
        Err(error) => {
            // Keep the redo branch alive for a later retry.
            let mut stacks = state
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            stacks.redo.push(op);
            trim(&mut stacks.redo);
            return Err(error);
        }
    };
    let Deletion {
        deleted,
        failed,
        removed_roots,
        items,
    } = deletion;
    sync_workspace_roots(app, &[], &removed_roots);

    let (can_undo, can_redo) = {
        let mut stacks = state
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if deleted.is_empty() {
            // Nothing was re-deleted (paths gone / locked): allow a retry.
            stacks.redo.push(op);
            trim(&mut stacks.redo);
        } else if !items.is_empty() {
            stacks.undo.push(DeleteOp {
                removed_roots: removed_roots.clone(),
                items,
            });
            trim(&mut stacks.undo);
        }
        (!stacks.undo.is_empty(), !stacks.redo.is_empty())
    };

    Ok(Some(RedoOutcome {
        deleted,
        failed,
        removed_roots,
        can_undo,
        can_redo,
    }))
}

#[derive(Debug)]
struct Candidate {
    display: String,
    raw: PathBuf,
    canonical: PathBuf,
}

struct Deletion {
    deleted: Vec<DeletedEntry>,
    failed: Vec<DeleteFailure>,
    removed_roots: Vec<String>,
    items: Vec<(String, trash::TrashItem)>,
}

fn run_deletion(paths: &[String], roots: &[String]) -> Result<Deletion, String> {
    let candidates = prepare(paths, roots)?;

    let mut present = Vec::new();
    let mut failed = Vec::new();
    for candidate in candidates {
        match std::fs::symlink_metadata(&candidate.raw) {
            Ok(metadata) => present.push((candidate, metadata.file_type().is_dir())),
            Err(error) => failed.push(DeleteFailure {
                path: candidate.display,
                error: error.to_string(),
            }),
        }
    }

    let mut successful: Vec<(Candidate, bool)> = Vec::new();
    for (candidate, is_dir) in present {
        match trash::delete(&candidate.raw) {
            Ok(()) => successful.push((candidate, is_dir)),
            Err(error) => failed.push(DeleteFailure {
                path: candidate.display,
                error: trash_error_string(&error),
            }),
        }
    }

    let deleted_canonical: Vec<PathBuf> = successful
        .iter()
        .map(|(candidate, _)| candidate.canonical.clone())
        .collect();
    let removed_roots = removed_roots(roots, &deleted_canonical);
    let items = match_trash_items(&successful);
    let deleted = successful
        .iter()
        .map(|(candidate, is_dir)| DeletedEntry {
            path: candidate.display.clone(),
            is_dir: *is_dir,
            undo_available: items
                .iter()
                .any(|(display, _)| display == &candidate.display),
        })
        .collect();

    Ok(Deletion {
        deleted,
        failed,
        removed_roots,
        items,
    })
}

fn prepare(paths: &[String], roots: &[String]) -> Result<Vec<Candidate>, String> {
    let canonical_roots = canonical_roots(roots)?;
    if paths.is_empty() {
        return Err("nothing to delete".to_string());
    }

    let mut candidates = Vec::new();
    for display in paths {
        if display.trim().is_empty() {
            return Err("empty path".to_string());
        }
        let raw = PathBuf::from(display);
        if !raw.is_absolute() {
            return Err(format!("not an absolute path: {display}"));
        }
        let canonical = canonical_entry(&raw).ok_or_else(|| format!("cannot access {display}"))?;
        if !canonical_roots
            .iter()
            .any(|root| path_within(&canonical, root))
        {
            return Err(format!("path is outside the workspace: {display}"));
        }
        candidates.push(Candidate {
            display: display.clone(),
            raw,
            canonical,
        });
    }

    // Ancestor/descendant selections collapse to the topmost one; drop
    // exact duplicates as well.
    let keep: HashSet<String> = dedupe_topmost(
        candidates
            .iter()
            .map(|candidate| candidate.canonical.clone())
            .collect(),
    )
    .iter()
    .map(|path| path_key(path))
    .collect();
    let mut seen = HashSet::new();
    candidates.retain(|candidate| {
        let key = path_key(&candidate.canonical);
        keep.contains(&key) && seen.insert(key)
    });
    Ok(candidates)
}

fn match_trash_items(successful: &[(Candidate, bool)]) -> Vec<(String, trash::TrashItem)> {
    if !RESTORE_SUPPORTED || successful.is_empty() {
        return Vec::new();
    }
    let started = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0);
    let mut matched: Vec<(String, trash::TrashItem)> = Vec::new();
    let mut pending: Vec<(String, PathBuf)> = successful
        .iter()
        .map(|(candidate, _)| (candidate.display.clone(), candidate.canonical.clone()))
        .collect();

    for attempt in 0..3 {
        if let Ok(items) = list_trash() {
            let known: HashSet<String> = matched
                .iter()
                .map(|(display, _)| path_key(Path::new(display)))
                .collect();
            pending.retain(|(display, canonical)| {
                let key = path_key(canonical);
                if known.contains(&key) {
                    return false;
                }
                let best = items
                    .iter()
                    .filter(|item| {
                        item.time_deleted + 5 >= started && path_key(&item.original_path()) == key
                    })
                    .max_by_key(|item| item.time_deleted);
                if let Some(item) = best {
                    matched.push((display.clone(), item.clone()));
                    false
                } else {
                    true
                }
            });
        }
        if pending.is_empty() || attempt == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    matched
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(any(target_os = "macos", target_os = "ios", target_os = "android"))
    )
))]
fn list_trash() -> Result<Vec<trash::TrashItem>, trash::Error> {
    trash::os_limited::list()
}

#[cfg(not(any(
    target_os = "windows",
    all(
        unix,
        not(any(target_os = "macos", target_os = "ios", target_os = "android"))
    )
)))]
fn list_trash() -> Result<Vec<trash::TrashItem>, trash::Error> {
    Ok(Vec::new())
}

fn trim<T>(stack: &mut Vec<T>) {
    if stack.len() > STACK_CAP {
        stack.remove(0);
    }
}

fn trash_error_string(error: &trash::Error) -> String {
    match error {
        trash::Error::TargetedRoot => "cannot delete a filesystem root".to_string(),
        trash::Error::CouldNotAccess { target } => format!("cannot access {target}"),
        other => other.to_string(),
    }
}

/// Only `undo_blocking` (Windows and Freedesktop Unix) restores trash
/// items, so the restore-specific error text is compiled on those platforms
/// only.
#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(any(target_os = "macos", target_os = "ios", target_os = "android"))
    )
))]
fn restore_error_string(error: &trash::Error) -> String {
    match error {
        trash::Error::RestoreCollision { path, .. } => {
            format!("target already exists: {}", path.display())
        }
        trash::Error::RestoreTwins { path, .. } => {
            format!("duplicate restore target: {}", path.display())
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> PathBuf {
        PathBuf::from(text)
    }

    #[test]
    fn ancestor_dedupe_keeps_the_topmost_paths() {
        let kept = dedupe_topmost(vec![
            path("ws/a/b.http"),
            path("ws/a"),
            path("ws/ab/c.http"),
            path("ws/a"),
        ]);
        assert_eq!(kept, vec![path("ws/a"), path("ws/ab/c.http")]);
    }

    #[test]
    fn removed_roots_are_the_ones_under_a_deleted_path() {
        let roots = vec!["ws".to_string(), "ws/sub".to_string(), "other".to_string()];
        let removed = removed_roots(&roots, &[path("ws")]);
        assert_eq!(removed, vec!["ws".to_string(), "ws/sub".to_string()]);
    }

    #[test]
    fn removed_roots_need_a_real_component_boundary() {
        let roots = vec!["ws2".to_string(), "ws-other/sub".to_string()];
        let removed = removed_roots(&roots, &[path("ws")]);
        assert!(removed.is_empty());
    }

    #[test]
    fn empty_roots_reject_deletion() {
        let error = canonical_roots(&[]).unwrap_err();
        assert!(error.contains("no workspace folder"));
    }

    #[test]
    fn stale_workspace_roots_are_skipped() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let dir = std::env::temp_dir().join(format!(
            "httpc-trash-roots-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let stale = dir.join("missing").to_string_lossy().into_owned();

        let roots = canonical_roots(&[dir.to_string_lossy().into_owned(), stale.clone()])
            .expect("a stale root must not poison valid roots");
        assert!(!roots.is_empty());
        assert!(roots.iter().all(|path| path.is_dir()));

        let error = canonical_roots(&[stale]).unwrap_err();
        assert!(error.contains("no workspace folder"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn temp_ws(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "httpc-trash-{label}-{}-{}",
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
    fn prepare_rejects_empty_relative_and_outside_paths() {
        let dir = temp_ws("prepare-invalid");
        let root = dir.join("ws");
        let outside = dir.join("outside");
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let roots = vec![root.to_string_lossy().into_owned()];

        assert!(
            prepare(&[], &roots)
                .unwrap_err()
                .contains("nothing to delete")
        );
        assert!(
            prepare(&["  ".to_string()], &roots)
                .unwrap_err()
                .contains("empty path")
        );
        assert!(
            prepare(&["relative.http".to_string()], &roots)
                .unwrap_err()
                .contains("absolute")
        );
        assert!(
            prepare(
                &[outside.join("x.http").to_string_lossy().into_owned()],
                &roots
            )
            .unwrap_err()
            .contains("outside")
        );

        let inside = root.join("a/b.http").to_string_lossy().into_owned();
        assert_eq!(prepare(&[inside], &roots).unwrap().len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prepare_collapses_nested_and_duplicate_selections() {
        let dir = temp_ws("prepare-nested");
        let root = dir.join("ws");
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        let roots = vec![root.to_string_lossy().into_owned()];
        let parent = root.join("a").to_string_lossy().into_owned();
        let child = root.join("a/b/c.http").to_string_lossy().into_owned();

        let candidates = prepare(&[child.clone(), parent.clone(), parent.clone()], &roots).unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].display, parent);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
