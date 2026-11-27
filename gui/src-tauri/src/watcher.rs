//! Debounced filesystem watcher for the mounted workspace folders.
//!
//! Watches every root recursively (300 ms debounce) and emits a single
//! `workspace-changed` event when an event could alter the tree shape.
//! Content writes (editor autosave, `>>>` response files being rewritten)
//! are `Modify(Data)` and are deliberately ignored — otherwise a full
//! rescan would run on every keystroke pause.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use notify_debouncer_full::{
    DebounceEventResult, Debouncer, RecommendedCache, new_debouncer,
    notify::{
        RecommendedWatcher, RecursiveMode,
        event::{CreateKind, EventKind, ModifyKind},
    },
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::path_util::{path_key, strip_root};
use crate::settings::SettingsStore;

/// Event the frontend listens to; payload is `()` (the frontend does a
/// full silent rescan, so per-path information would be unused).
pub(crate) const WORKSPACE_CHANGED_EVENT: &str = "workspace-changed";
const DEBOUNCE_MS: u64 = 300;

type FullDebouncer = Debouncer<RecommendedWatcher, RecommendedCache>;

/// Managed state: the live debouncer must stay alive or watching stops.
#[derive(Default)]
pub struct WorkspaceWatchState {
    inner: Mutex<Option<FullDebouncer>>,
}

#[derive(Debug, Serialize)]
pub struct WatchFailure {
    pub path: String,
    pub error: String,
}

#[derive(Debug, Serialize)]
pub struct WatchReport {
    pub watched: Vec<String>,
    pub failed: Vec<WatchFailure>,
}

/// Rebuild the watcher for `folders` (called whenever `workspaceRoots`
/// changes). Missing/non-directory roots are reported, not fatal.
#[tauri::command]
pub async fn watch_workspace(app: AppHandle, folders: Vec<String>) -> Result<WatchReport, String> {
    tokio::task::spawn_blocking(move || watch_blocking(&app, folders))
        .await
        .map_err(|error| error.to_string())?
}

fn watch_blocking(app: &AppHandle, folders: Vec<String>) -> Result<WatchReport, String> {
    // (display, path handed to notify, canonical dedupe key). Watch the
    // raw absolute path: notify reports events with the same prefix, so
    // `strip_root` keeps matching even on Windows where canonicalize
    // would introduce a `\\?\` prefix.
    let mut roots: Vec<(String, PathBuf, PathBuf)> = Vec::new();
    let mut failed = Vec::new();
    for folder in folders {
        let watch_path = PathBuf::from(&folder);
        if !watch_path.is_absolute() {
            failed.push(WatchFailure {
                path: folder,
                error: "not an absolute path".to_string(),
            });
            continue;
        }
        if !watch_path.is_dir() {
            failed.push(WatchFailure {
                path: folder,
                error: "not a directory".to_string(),
            });
            continue;
        }
        let key = std::fs::canonicalize(&watch_path).unwrap_or_else(|_| watch_path.clone());
        if !roots
            .iter()
            .any(|(_, _, existing)| path_key(existing) == path_key(&key))
        {
            roots.push((folder, watch_path, key));
        }
    }

    if roots.is_empty() {
        // Everything unmounted: stop watching and leave nothing behind.
        drop(take_debouncer(app));
        return Ok(WatchReport {
            watched: Vec::new(),
            failed,
        });
    }

    let handler_roots: Vec<PathBuf> = roots
        .iter()
        .map(|(_, watch_path, _)| watch_path.clone())
        .collect();
    let handler_app = app.clone();
    let mut debouncer = new_debouncer(
        Duration::from_millis(DEBOUNCE_MS),
        None,
        move |result: DebounceEventResult| {
            on_events(&handler_app, &handler_roots, result);
        },
    )
    .map_err(|error| format!("cannot start the workspace watcher: {error}"))?;

    let mut watched = Vec::new();
    for (display, watch_path, _) in &roots {
        match debouncer.watch(watch_path, RecursiveMode::Recursive) {
            Ok(()) => watched.push(display.clone()),
            Err(error) => failed.push(WatchFailure {
                path: display.clone(),
                error: error.to_string(),
            }),
        }
    }

    if watched.is_empty() {
        // No root could be watched (permissions, network): keep the
        // previous watcher instead of replacing it with a dead one.
        return Ok(WatchReport { watched, failed });
    }

    let old = {
        let state = app.state::<WorkspaceWatchState>();
        let mut guard = state
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.replace(debouncer)
    };
    // Dropping a debouncer joins its thread; never do that under the lock.
    drop(old);
    Ok(WatchReport { watched, failed })
}

fn take_debouncer(app: &AppHandle) -> Option<FullDebouncer> {
    let state = app.state::<WorkspaceWatchState>();
    let mut guard = state
        .inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.take()
}

fn on_events(app: &AppHandle, roots: &[PathBuf], result: DebounceEventResult) {
    match result {
        Ok(events) => {
            let ignored_dirs = app
                .try_state::<SettingsStore>()
                .map(|settings| settings.get_ref().ignored_dirs.clone())
                .unwrap_or_default();
            let changed = events.iter().any(|event| {
                kind_requests_rescan(&event.kind)
                    && event
                        .paths
                        .iter()
                        .any(|path| path_requests_rescan(path, &event.kind, roots, &ignored_dirs))
            });
            if changed {
                let _ = app.emit(WORKSPACE_CHANGED_EVENT, ());
            }
        }
        Err(errors) => {
            // Overflow / backend failure means the tree may be stale;
            // still ask the frontend to rescan.
            for error in &errors {
                eprintln!("workspace watcher error: {error}");
            }
            let _ = app.emit(WORKSPACE_CHANGED_EVENT, ());
        }
    }
}

/// Only tree-shape changes trigger a rescan. In particular
/// `Modify(Data)` (every autosave write) and `EventKind::Any` stay silent.
pub(crate) fn kind_requests_rescan(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
    )
}

/// Does an event on `path` possibly change what the tree shows?
pub(crate) fn path_requests_rescan(
    path: &Path,
    kind: &EventKind,
    roots: &[PathBuf],
    ignored_dirs: &[String],
) -> bool {
    // The deepest watched root owns the event: an explicitly mounted
    // `node_modules` keeps reporting even if its parent ignores that name.
    let mut best: Option<(usize, PathBuf)> = None;
    for root in roots {
        if let Some(relative) = strip_root(path, root) {
            let depth = root.components().count();
            if best
                .as_ref()
                .map(|(current, _)| depth > *current)
                .unwrap_or(true)
            {
                best = Some((depth, relative));
            }
        }
    }
    let Some((_, relative)) = best else {
        return false;
    };

    let components: Vec<String> = relative
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if components.is_empty() {
        // The watched root itself changed.
        return true;
    }

    let is_directory = match kind {
        EventKind::Create(CreateKind::Folder) => true,
        _ => path.is_dir(),
    };
    let last = components
        .last()
        .expect("components is non-empty after the check");
    // Hidden files are visible to the scanner when their extension is
    // relevant (e.g. `.hidden.http`), so only directory-like final
    // components get the hidden/ignored test.
    let file_like = httpc_core::workspace::is_relevant_file(last);
    let check_last = is_directory || !file_like;

    for name in &components[..components.len() - 1] {
        if is_ignored_dir(name, ignored_dirs) {
            return false;
        }
    }
    if check_last && is_ignored_dir(last, ignored_dirs) {
        return false;
    }
    true
}

fn is_ignored_dir(name: &str, ignored_dirs: &[String]) -> bool {
    name.starts_with('.') || ignored_dirs.iter().any(|ignored| ignored == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify_debouncer_full::notify::event::{DataChange, RemoveKind, RenameMode};

    fn path(text: &str) -> PathBuf {
        PathBuf::from(text)
    }

    #[test]
    fn only_shape_changing_kinds_request_a_rescan() {
        assert!(kind_requests_rescan(&EventKind::Create(CreateKind::File)));
        assert!(kind_requests_rescan(&EventKind::Create(CreateKind::Folder)));
        assert!(kind_requests_rescan(&EventKind::Remove(RemoveKind::File)));
        assert!(kind_requests_rescan(&EventKind::Remove(RemoveKind::Folder)));
        assert!(kind_requests_rescan(&EventKind::Modify(ModifyKind::Name(
            RenameMode::Both
        ))));
        assert!(!kind_requests_rescan(&EventKind::Modify(ModifyKind::Data(
            DataChange::Any
        ))));
        assert!(!kind_requests_rescan(&EventKind::Access(
            notify_debouncer_full::notify::event::AccessKind::Any
        )));
        assert!(!kind_requests_rescan(&EventKind::Any));
        assert!(!kind_requests_rescan(&EventKind::Other));
    }

    #[test]
    fn relevant_create_requests_a_rescan() {
        let roots = vec![path("ws")];
        assert!(path_requests_rescan(
            &path("ws/a.http"),
            &EventKind::Create(CreateKind::File),
            &roots,
            &[],
        ));
        assert!(path_requests_rescan(
            &path("ws/.hidden.http"),
            &EventKind::Create(CreateKind::File),
            &roots,
            &[],
        ));
    }

    #[test]
    fn ignored_and_hidden_directories_are_filtered() {
        let roots = vec![path("ws")];
        assert!(!path_requests_rescan(
            &path("ws/node_modules/pkg/a.http"),
            &EventKind::Create(CreateKind::File),
            &roots,
            &["node_modules".to_string()],
        ));
        assert!(!path_requests_rescan(
            &path("ws/.git/a.http"),
            &EventKind::Create(CreateKind::File),
            &roots,
            &[],
        ));
        // A dot in a *directory* name is not a hidden marker.
        assert!(path_requests_rescan(
            &path("ws/v1.2"),
            &EventKind::Remove(RemoveKind::Folder),
            &roots,
            &[],
        ));
    }

    #[test]
    fn a_root_named_like_an_ignored_dir_still_works() {
        let roots = vec![path("ws/build")];
        assert!(path_requests_rescan(
            &path("ws/build/a.http"),
            &EventKind::Create(CreateKind::File),
            &roots,
            &["build".to_string()],
        ));
    }

    #[test]
    fn nested_roots_use_the_deepest_owner() {
        let roots = vec![path("ws"), path("ws/node_modules")];
        assert!(path_requests_rescan(
            &path("ws/node_modules/pkg/index.js"),
            &EventKind::Create(CreateKind::File),
            &roots,
            &["node_modules".to_string()],
        ));
        assert!(!path_requests_rescan(
            &path("ws/node_modules/pkg/index.js"),
            &EventKind::Create(CreateKind::File),
            &[path("ws")],
            &["node_modules".to_string()],
        ));
    }

    #[test]
    fn removing_the_root_itself_requests_a_rescan() {
        let roots = vec![path("ws")];
        assert!(path_requests_rescan(
            &path("ws"),
            &EventKind::Remove(RemoveKind::Folder),
            &roots,
            &[],
        ));
    }
}
