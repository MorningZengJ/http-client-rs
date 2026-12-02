//! Debounced filesystem watcher for the mounted workspace folders.
//!
//! Watches every root recursively (300 ms debounce) and emits two events:
//!
//! - `workspace-changed` (`()`) when an event could alter the tree shape
//!   (create / remove / rename) — the frontend then does a silent rescan.
//! - `file-changed` (`Vec<String>`) for paths whose *content* may have
//!   changed, including `Modify(Data)` writes and the create/rename/remove
//!   steps of atomic saves (temp file + rename over the target). The
//!   frontend only reloads tabs whose path matches, so the event is cheap;
//!   a full tree rescan is still not triggered by content writes.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use notify_debouncer_full::{
    DebounceEventResult, DebouncedEvent, Debouncer, RecommendedCache, new_debouncer,
    notify::{
        RecommendedWatcher, RecursiveMode,
        event::{CreateKind, EventKind, ModifyKind, RemoveKind},
    },
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use httpc_core::facade::workspace::{is_ignored_dir_name, path_key, strip_root};

use crate::path_policy::PathPolicy;
use crate::settings::SettingsStore;

/// Event the frontend listens to; payload is `()` (the frontend does a
/// full silent rescan, so per-path information would be unused).
pub(crate) const WORKSPACE_CHANGED_EVENT: &str = "workspace-changed";
/// Paths whose on-disk content may have changed (see module docs).
pub(crate) const FILE_CHANGED_EVENT: &str = "file-changed";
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
pub async fn watch_workspace(
    app: AppHandle,
    folders: Vec<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<WatchReport, String> {
    let roots: Vec<PathBuf> = settings
        .workspace_roots()
        .into_iter()
        .map(PathBuf::from)
        .collect();
    for folder in &folders {
        policy.ensure(Path::new(folder), &roots, "watch")?;
    }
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
        // Stale mounts (folder deleted/moved, or a file path) are
        // normal after a rescan: `scan_workspace` silently skips them
        // too. Never nag on every launch; only real watcher errors are
        // reported.
        if !watch_path.is_absolute() || !watch_path.is_dir() {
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
            // Environment/session files can change without the tree
            // rescanning, so drop cached editor context on every batch.
            if !events.is_empty()
                && let Some(cache) = app.try_state::<crate::context_cache::ContextCache>()
            {
                cache.clear();
            }
            let ignored_dirs = app
                .try_state::<SettingsStore>()
                .map(|settings| settings.snapshot().ignored_dirs.clone())
                .unwrap_or_default();
            let changed_paths = collect_file_change_paths(&events, roots, &ignored_dirs);
            if !changed_paths.is_empty() {
                let _ = app.emit(FILE_CHANGED_EVENT, changed_paths);
            }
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
            // Overflow / backend failure means the tree (and possibly
            // env/session metadata) may be stale.
            if let Some(cache) = app.try_state::<crate::context_cache::ContextCache>() {
                cache.clear();
            }
            for error in &errors {
                eprintln!("workspace watcher error: {error}");
            }
            let _ = app.emit(WORKSPACE_CHANGED_EVENT, ());
        }
    }
}

/// Only tree-shape changes trigger a rescan. In particular
/// `Modify(Data)` (content writes) and `EventKind::Any` stay silent.
pub(crate) fn kind_requests_rescan(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
    )
}

/// Kinds that may make an open editor tab stale. Shape changes are
/// included because many editors save atomically (write a temp file and
/// rename it over the target), which surfaces as create/rename/remove on
/// the target path. Metadata-only and access events are ignored.
pub(crate) fn kind_changes_file_content(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_)
            | EventKind::Remove(_)
            | EventKind::Modify(ModifyKind::Data(_))
            | EventKind::Modify(ModifyKind::Name(_))
            | EventKind::Modify(ModifyKind::Any)
            | EventKind::Modify(ModifyKind::Other)
    )
}

/// The deepest watched root owning `path`, as a path relative to it (the
/// same ownership rule as [`path_requests_rescan`]).
fn deepest_relative(path: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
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
    best.map(|(_, relative)| relative)
}

fn relative_components(relative: &Path) -> Vec<String> {
    relative
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

/// Does an event on `path` possibly change what the tree shows?
pub(crate) fn path_requests_rescan(
    path: &Path,
    kind: &EventKind,
    roots: &[PathBuf],
    ignored_dirs: &[String],
) -> bool {
    let Some(relative) = deepest_relative(path, roots) else {
        return false;
    };
    let components = relative_components(&relative);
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
    let file_like = httpc_core::facade::workspace::is_relevant_file(last);
    let check_last = is_directory || !file_like;

    for name in &components[..components.len() - 1] {
        if is_ignored_dir(name, ignored_dirs) {
            return false;
        }
    }
    !(check_last && is_ignored_dir(last, ignored_dirs))
}

/// Does an event on `path` belong to a watched tree and target a path an
/// editor tab could be showing? Unlike [`path_requests_rescan`] this does
/// not require a workspace-relevant extension: arbitrary external text
/// files (`.md`, `.txt`, …) can be open in a tab. Hidden *files* are
/// allowed; hidden/ignored directories are not. The watched root itself
/// is not a file.
pub(crate) fn path_in_watched_tree(
    path: &Path,
    kind: &EventKind,
    roots: &[PathBuf],
    ignored_dirs: &[String],
) -> bool {
    let Some(relative) = deepest_relative(path, roots) else {
        return false;
    };
    let components = relative_components(&relative);
    if components.is_empty() {
        return false;
    }

    let is_directory = match kind {
        EventKind::Create(CreateKind::Folder) => true,
        EventKind::Remove(RemoveKind::Folder) => true,
        _ => path.is_dir(),
    };
    for name in &components[..components.len() - 1] {
        if is_ignored_dir(name, ignored_dirs) {
            return false;
        }
    }
    let last = components
        .last()
        .expect("components is non-empty after the check");
    // A file may legitimately be hidden (`.env`, `.hidden.txt`); only
    // directory names get the hidden/ignored test.
    !(is_directory && is_ignored_dir(last, ignored_dirs))
}

/// Paths from `events` whose content may have changed, deduplicated by
/// normalized comparison key (notify can report the same path several
/// times for one atomic save).
pub(crate) fn collect_file_change_paths(
    events: &[DebouncedEvent],
    roots: &[PathBuf],
    ignored_dirs: &[String],
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut paths = Vec::new();
    for event in events {
        if !kind_changes_file_content(&event.kind) {
            continue;
        }
        for path in &event.paths {
            if !path_in_watched_tree(path, &event.kind, roots, ignored_dirs) {
                continue;
            }
            if seen.insert(path_key(path)) {
                paths.push(path.to_string_lossy().into_owned());
            }
        }
    }
    paths
}

fn is_ignored_dir(name: &str, ignored_dirs: &[String]) -> bool {
    is_ignored_dir_name(name, ignored_dirs)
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
    fn header_rule_files_request_a_rescan_in_every_format() {
        let roots = vec![path("ws")];
        // Dot-prefixed *file* names are not hidden directories: creating
        // a `.headers.*` file (e.g. from the New File dialog) must show
        // up in the tree without a manual refresh.
        for name in [
            ".headers.yml",
            ".headers.yaml",
            ".headers.json",
            ".headers.toml",
        ] {
            assert!(
                path_requests_rescan(
                    &path(&format!("ws/sub/{name}")),
                    &EventKind::Create(CreateKind::File),
                    &roots,
                    &[],
                ),
                "{name} must request a rescan"
            );
        }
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

    fn debounced_event(kind: EventKind, paths: &[&str]) -> DebouncedEvent {
        DebouncedEvent::new(
            notify_debouncer_full::notify::event::Event {
                kind,
                paths: paths.iter().map(PathBuf::from).collect(),
                attrs: Default::default(),
            },
            std::time::Instant::now(),
        )
    }

    #[test]
    fn content_and_shape_kinds_change_files() {
        use notify_debouncer_full::notify::event::{AccessKind, MetadataKind};

        assert!(kind_changes_file_content(&EventKind::Create(
            CreateKind::File
        )));
        assert!(kind_changes_file_content(&EventKind::Remove(RemoveKind::File)));
        assert!(kind_changes_file_content(&EventKind::Modify(
            ModifyKind::Data(DataChange::Content)
        )));
        assert!(kind_changes_file_content(&EventKind::Modify(
            ModifyKind::Name(RenameMode::Both)
        )));
        assert!(!kind_changes_file_content(&EventKind::Modify(
            ModifyKind::Metadata(MetadataKind::Any)
        )));
        assert!(!kind_changes_file_content(&EventKind::Access(
            AccessKind::Any
        )));
        assert!(!kind_changes_file_content(&EventKind::Any));
        assert!(!kind_changes_file_content(&EventKind::Other));
    }

    #[test]
    fn file_change_filter_allows_arbitrary_and_hidden_files() {
        let roots = vec![path("ws")];
        let modify = EventKind::Modify(ModifyKind::Data(DataChange::Any));

        assert!(path_in_watched_tree(
            &path("ws/notes.txt"),
            &modify,
            &roots,
            &[],
        ));
        assert!(path_in_watched_tree(
            &path("ws/.env"),
            &modify,
            &roots,
            &[],
        ));
        assert!(!path_in_watched_tree(
            &path("ws/.git/config"),
            &modify,
            &roots,
            &[],
        ));
        assert!(!path_in_watched_tree(
            &path("ws/node_modules/pkg/a.http"),
            &modify,
            &roots,
            &["node_modules".to_string()],
        ));
        assert!(!path_in_watched_tree(&path("ws"), &modify, &roots, &[]));
        assert!(!path_in_watched_tree(
            &path("other/a.http"),
            &modify,
            &roots,
            &[],
        ));
        // An explicitly mounted ignored-dir root keeps reporting.
        assert!(path_in_watched_tree(
            &path("ws/node_modules/pkg/a.http"),
            &modify,
            &[path("ws"), path("ws/node_modules")],
            &["node_modules".to_string()],
        ));
        // The directory itself with an ignored name is filtered.
        assert!(!path_in_watched_tree(
            &path("ws/build"),
            &EventKind::Create(CreateKind::Folder),
            &roots,
            &["build".to_string()],
        ));
    }

    #[test]
    fn file_change_paths_dedupe_and_skip_tree_only_kinds() {
        use notify_debouncer_full::notify::event::MetadataKind;

        let roots = vec![path("ws")];
        let events = vec![
            debounced_event(
                EventKind::Modify(ModifyKind::Data(DataChange::Any)),
                &["ws/a.http", "ws/a.http"],
            ),
            debounced_event(
                EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any)),
                &["ws/b.http"],
            ),
            debounced_event(
                EventKind::Modify(ModifyKind::Data(DataChange::Any)),
                &["ws/.git/c.http"],
            ),
        ];
        let paths = collect_file_change_paths(&events, &roots, &[]);
        assert_eq!(paths, vec!["ws/a.http".to_string()]);
    }
}
