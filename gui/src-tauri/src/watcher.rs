//! Debounced filesystem watcher for the mounted workspace folders.
//!
//! Each root is watched **non-recursively**: the watch plan derives the
//! subdirectories to watch with the same hidden/ignored policy and depth
//! budget as `scan_workspace`, so `node_modules`/`target`-like trees are
//! never watched and event volume stays bounded. A `Create(Folder)`
//! event adds the new directory (non-recursively) at runtime; deleted
//! directories lose their watch with the OS. 300 ms debounce, two events:
//!
//! - `workspace-changed` (`()`) when an event could alter the tree shape
//!   (create / remove / rename) — the frontend then does a silent rescan.
//! - `file-changed` (`Vec<String>`) for paths whose *content* may have
//!   changed, including `Modify(Data)` writes and the create/rename/remove
//!   steps of atomic saves (temp file + rename over the target). The
//!   frontend only reloads tabs whose path matches, so the event is cheap;
//!   a full tree rescan is still not triggered by content writes.
//!
//! Known limits: the plan stops at [`MAX_WATCHED_DIRS`] directories. A
//! root deeper than that relies on the `workspace-changed` rescan
//! fallback for new entries; the watched-directory set itself never
//! grows past the budget.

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

use crate::commands::ipc::IpcError;
use crate::path_policy::PathPolicy;
use crate::settings::SettingsStore;

/// Event the frontend listens to; payload is `()` (the frontend does a
/// full silent rescan, so per-path information would be unused).
pub(crate) const WORKSPACE_CHANGED_EVENT: &str = "workspace-changed";
/// Paths whose on-disk content may have changed (see module docs).
pub(crate) const FILE_CHANGED_EVENT: &str = "file-changed";
const DEBOUNCE_MS: u64 = 300;

/// Directories watched per root; the plan stops here. Directories beyond
/// the budget rely on the `workspace-changed` rescan fallback.
pub(crate) const MAX_WATCHED_DIRS: usize = 2000;
/// Matches the scanner's traversal depth limit.
const WATCH_MAX_DEPTH: usize = 12;

type FullDebouncer = Debouncer<RecommendedWatcher, RecommendedCache>;

/// Managed state: the live debouncer must stay alive or watching stops,
/// and the watched-directory set bounds runtime additions.
pub struct WorkspaceWatchState {
    inner: Mutex<WatchState>,
}

struct WatchState {
    debouncer: Option<FullDebouncer>,
    watched: HashSet<String>,
}

impl Default for WorkspaceWatchState {
    fn default() -> Self {
        Self {
            inner: Mutex::new(WatchState {
                debouncer: None,
                watched: HashSet::new(),
            }),
        }
    }
}

/// Directories to watch inside `roots`, derived with the same
/// hidden/ignored policy (and depth budget) as `scan_workspace`. Roots
/// themselves are watched separately and are therefore not included.
pub(crate) fn plan_watch_dirs(roots: &[PathBuf], ignored_dirs: &[String]) -> Vec<PathBuf> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = roots.iter().cloned().map(|root| (root, 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        if out.len() >= MAX_WATCHED_DIRS {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if out.len() >= MAX_WATCHED_DIRS {
                break;
            }
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            // Hidden/ignored names never enter the plan: they are invisible
            // to the scanner too, so events from them are not needed.
            if let Some(name) = path.file_name().and_then(|name| name.to_str())
                && is_ignored_dir_name(name, ignored_dirs)
            {
                continue;
            }
            // The scanner scans directories up to `MAX_DEPTH`; mirror it.
            let child_depth = depth + 1;
            if child_depth > WATCH_MAX_DEPTH {
                continue;
            }
            if seen.insert(path_key(&path)) {
                out.push(path.clone());
                if child_depth < WATCH_MAX_DEPTH {
                    stack.push((path, child_depth));
                }
            }
        }
    }
    out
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
) -> Result<WatchReport, IpcError> {
    let roots: Vec<PathBuf> = settings
        .workspace_roots()
        .into_iter()
        .map(PathBuf::from)
        .collect();
    for folder in &folders {
        policy
            .ensure(Path::new(folder), &roots, "watch")
            .map_err(|message| IpcError::new("file_access_denied", message).with_path(folder))?;
    }
    let ignored_dirs = settings.snapshot().ignored_dirs.clone();
    tokio::task::spawn_blocking(move || watch_blocking(&app, folders, &ignored_dirs))
        .await
        .map_err(|error| IpcError::new("watcher", error.to_string()))?
        .map_err(|message| IpcError::new("watcher", message))
}

/// Resolve requested folders to `(display, watch path, canonical key)`.
/// Stale mounts (deleted/moved folders, file paths, relative entries) are
/// normal after a rescan and are skipped silently; duplicates (including
/// different spellings of the same directory) collapse to the first.
fn watch_roots(folders: Vec<String>) -> Vec<(String, PathBuf, PathBuf)> {
    let mut roots: Vec<(String, PathBuf, PathBuf)> = Vec::new();
    for folder in folders {
        let watch_path = PathBuf::from(&folder);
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
    roots
}

fn watch_blocking(
    app: &AppHandle,
    folders: Vec<String>,
    ignored_dirs: &[String],
) -> Result<WatchReport, String> {
    // (display, path handed to notify, canonical dedupe key). Watch the
    // raw absolute path: notify reports events with the same prefix, so
    // `strip_root` keeps matching even on Windows where canonicalize
    // would introduce a `\\?\` prefix.
    let roots = watch_roots(folders);
    let mut failed = Vec::new();

    if roots.is_empty() {
        // Everything unmounted: stop watching and leave nothing behind.
        take_debouncer(app);
        return Ok(WatchReport {
            watched: Vec::new(),
            failed,
        });
    }

    let watch_roots: Vec<PathBuf> = roots
        .iter()
        .map(|(_, watch_path, _)| watch_path.clone())
        .collect();
    let planned = plan_watch_dirs(&watch_roots, ignored_dirs);

    let handler_roots = watch_roots.clone();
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
        match debouncer.watch(watch_path, RecursiveMode::NonRecursive) {
            Ok(()) => watched.push(display.clone()),
            Err(error) => failed.push(WatchFailure {
                path: display.clone(),
                error: error.to_string(),
            }),
        }
    }
    for dir in &planned {
        if let Err(error) = debouncer.watch(dir, RecursiveMode::NonRecursive) {
            log::error!("cannot watch {}: {error}", dir.display());
            failed.push(WatchFailure {
                path: dir.display().to_string(),
                error: error.to_string(),
            });
        }
    }

    if watched.is_empty() {
        // No root could be watched (permissions, network): keep the
        // previous watcher instead of replacing it with a dead one.
        return Ok(WatchReport { watched, failed });
    }

    {
        let state = app.state::<WorkspaceWatchState>();
        let mut guard = state
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.debouncer = Some(debouncer);
        guard.watched = roots
            .iter()
            .map(|(_, watch_path, _)| path_key(watch_path))
            .chain(planned.iter().map(|path| path_key(path)))
            .collect();
    }
    Ok(WatchReport { watched, failed })
}

fn take_debouncer(app: &AppHandle) {
    let state = app.state::<WorkspaceWatchState>();
    let mut guard = state
        .inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.debouncer = None;
    guard.watched.clear();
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
            if !events.is_empty()
                && let Some(cache) = app.try_state::<crate::header_rules_cache::HeaderRulesCache>()
            {
                cache.clear();
            }
            let ignored_dirs = app
                .try_state::<SettingsStore>()
                .map(|settings| settings.snapshot().ignored_dirs.clone())
                .unwrap_or_default();
            // A folder created after the plan was built needs its own
            // (non-recursive) watch; ignored folders stay out of the set.
            watch_new_dirs(app, roots, &ignored_dirs, &events);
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
            if let Some(cache) = app.try_state::<crate::header_rules_cache::HeaderRulesCache>() {
                cache.clear();
            }
            for error in &errors {
                log::error!("workspace watcher error: {error}");
            }
            let _ = app.emit(WORKSPACE_CHANGED_EVENT, ());
        }
    }
}

/// Add a non-recursive watch for a folder created after the plan was
/// built. The debouncer itself stays alive (its callback is executing on
/// the worker thread here), so this only calls into the watcher; the
/// watched-directory set bounds how often that can happen.
fn watch_new_dirs(
    app: &AppHandle,
    roots: &[PathBuf],
    ignored_dirs: &[String],
    events: &[DebouncedEvent],
) {
    for event in events {
        if !matches!(&event.kind, EventKind::Create(CreateKind::Folder)) {
            continue;
        }
        for path in &event.paths {
            if !path.is_dir() || deepest_relative(path, roots).is_none() {
                continue;
            }
            // An explicitly mounted root may be named like an ignored dir.
            if let Some(name) = path.file_name().and_then(|name| name.to_str())
                && is_ignored_dir_name(name, ignored_dirs)
            {
                continue;
            }
            let key = path_key(path);
            let state = app.state::<WorkspaceWatchState>();
            let mut guard = state
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if guard.watched.contains(&key) {
                continue;
            }
            if guard.watched.len() >= MAX_WATCHED_DIRS {
                log::warn!(
                    "watcher budget reached; new directory {} relies on the rescan fallback",
                    path.display()
                );
                continue;
            }
            let watched_ok = match guard.debouncer.as_mut() {
                Some(debouncer) => debouncer.watch(path, RecursiveMode::NonRecursive).is_ok(),
                None => false,
            };
            if watched_ok {
                guard.watched.insert(key);
            }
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

    fn temp_dir(name: &str) -> PathBuf {
        let base =
            std::env::temp_dir().join(format!("httpc-watch-plan-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&base).expect("create temp dir");
        base
    }

    fn child(parent: &Path, name: &str) -> PathBuf {
        let path = parent.join(name);
        std::fs::create_dir_all(&path).expect("create temp child");
        path
    }

    #[test]
    fn plan_skips_ignored_and_hidden_directories() {
        let root = temp_dir("skip");
        child(&root, "keep");
        child(&root, "node_modules");
        child(&root, ".git");
        let planned = plan_watch_dirs(std::slice::from_ref(&root), &["node_modules".to_string()]);
        assert_eq!(planned, vec![root.join("keep")]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn plan_respects_the_depth_limit() {
        let root = temp_dir("depth");
        let mut dir = root.clone();
        for _ in 0..14 {
            dir = child(&dir, "lvl");
        }
        let planned = plan_watch_dirs(std::slice::from_ref(&root), &[]);
        // Root is not in the plan; levels 1..=WATCH_MAX_DEPTH are.
        assert_eq!(planned.len(), WATCH_MAX_DEPTH);
        assert!(planned.contains(&root.join("lvl").join("lvl").join("lvl")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn plan_stops_at_the_watcher_budget() {
        let root = temp_dir("budget");
        for i in 0..MAX_WATCHED_DIRS + 2 {
            child(&root, &format!("dir{i}"));
        }
        let planned = plan_watch_dirs(std::slice::from_ref(&root), &[]);
        assert_eq!(planned.len(), MAX_WATCHED_DIRS);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn plan_dedupes_overlapping_roots() {
        let root = temp_dir("overlap");
        let a = child(&root, "a");
        let b = child(&a, "b");
        let mut planned = plan_watch_dirs(&[root.clone(), a.clone()], &[]);
        planned.sort();
        assert_eq!(planned, vec![a, b]);
        std::fs::remove_dir_all(&root).unwrap();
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
        assert!(kind_changes_file_content(&EventKind::Remove(
            RemoveKind::File
        )));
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
        assert!(path_in_watched_tree(&path("ws/.env"), &modify, &roots, &[],));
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

    #[test]
    fn watch_roots_skip_stale_entries_and_collapse_duplicates() {
        let root = temp_dir("roots");
        let dir = child(&root, "ws");
        let file = root.join("a.http");
        std::fs::write(&file, "GET http://x/\n").unwrap();
        let duplicate = format!("{}/.", dir.to_string_lossy());

        let roots = watch_roots(vec![
            dir.to_string_lossy().into_owned(),
            duplicate,
            root.join("missing").to_string_lossy().into_owned(),
            file.to_string_lossy().into_owned(),
            "relative/ws".to_string(),
        ]);

        assert_eq!(roots.len(), 1, "only the real directory survives");
        assert_eq!(roots[0].0, dir.to_string_lossy());
        assert_eq!(roots[0].1, dir);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn events_outside_every_root_never_request_a_rescan() {
        assert!(!path_requests_rescan(
            &path("other/a.http"),
            &EventKind::Create(CreateKind::File),
            &[path("ws")],
            &[],
        ));
        assert!(!path_in_watched_tree(
            &path("other/a.http"),
            &EventKind::Create(CreateKind::File),
            &[path("ws")],
            &[],
        ));
    }

    #[test]
    fn created_folders_are_classified_without_touching_the_disk() {
        let roots = vec![path("ws")];
        // The path does not exist, so only the kind can tell it is a folder.
        assert!(path_requests_rescan(
            &path("ws/newdir"),
            &EventKind::Create(CreateKind::Folder),
            &roots,
            &[],
        ));
        assert!(path_in_watched_tree(
            &path("ws/newdir"),
            &EventKind::Create(CreateKind::Folder),
            &roots,
            &[],
        ));
        // An ignored folder name is filtered even for a fresh create.
        assert!(!path_requests_rescan(
            &path("ws/node_modules"),
            &EventKind::Create(CreateKind::Folder),
            &roots,
            &["node_modules".to_string()],
        ));
        assert!(!path_in_watched_tree(
            &path("ws/node_modules"),
            &EventKind::Create(CreateKind::Folder),
            &roots,
            &["node_modules".to_string()],
        ));
    }

    #[test]
    fn relative_components_ignore_non_normal_components() {
        // A root has no name of its own; deeper absolute paths contribute
        // only their normal components.
        assert!(relative_components(Path::new("/")).is_empty());
        assert_eq!(
            relative_components(Path::new("/a/b")),
            vec!["a".to_string(), "b".to_string()]
        );
    }
}
