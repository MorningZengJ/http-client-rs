//! Editor context snapshots: environment + session variables together
//! with the file stamps that make them safely cacheable.
//!
//! `context_vars_union` recomputes everything on every call (it walks
//! every ancestor directory and parses each environment/session file),
//! which is fine for the CLI but costly for editor completions that fire
//! per keystroke. [`context_snapshot`] returns the same variables plus a
//! [`SourceStamp`] for every candidate file — including files that do
//! not exist — so a caller can revalidate with metadata alone and skip
//! the reads/parsing entirely.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::env::{self, Environments};
use crate::fs_io::{FileStamp, file_stamp};
use crate::session::{self, Session};
use crate::vars::VarMap;

/// One file whose state the snapshot depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceStamp {
    pub path: PathBuf,
    pub state: StampState,
}

/// State of a candidate source file at snapshot time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StampState {
    /// The file did not exist. Recorded so creating it invalidates the
    /// snapshot.
    Missing,
    /// The file existed with this metadata.
    Present {
        modified: Option<SystemTime>,
        len: u64,
    },
    /// Metadata could not be read (permissions, I/O error). Snapshots
    /// containing this stamp must never be cached.
    Unverifiable,
}

impl SourceStamp {
    /// Probe `path` without reading its contents.
    pub(crate) fn probe(path: &Path) -> Self {
        match file_stamp(path) {
            Ok(Some(FileStamp { modified, len })) => Self {
                path: path.to_path_buf(),
                state: StampState::Present { modified, len },
            },
            Ok(None) => Self {
                path: path.to_path_buf(),
                state: StampState::Missing,
            },
            Err(_) => Self {
                path: path.to_path_buf(),
                state: StampState::Unverifiable,
            },
        }
    }

    /// True when the path was a regular file at snapshot time.
    pub(crate) fn is_present(&self) -> bool {
        matches!(self.state, StampState::Present { .. })
    }

    /// True when the file still matches the stamp.
    ///
    /// `Unverifiable` never matches: a caller that cannot prove the
    /// snapshot is current must recompute.
    pub fn is_current(&self) -> bool {
        match (self.state, file_stamp(&self.path)) {
            (
                StampState::Present { modified, len },
                Ok(Some(FileStamp {
                    modified: now_modified,
                    len: now_len,
                })),
            ) => modified == now_modified && len == now_len,
            (StampState::Missing, Ok(None)) => true,
            _ => false,
        }
    }
}

/// Variables for one `.http` file/environment pair, plus the metadata
/// needed to cache them.
#[derive(Debug, Clone)]
pub struct ContextSnapshot {
    /// Environment that [`context_vars_union`](crate::chain::context_vars_union)
    /// would have selected; `None` in the union fallback.
    pub environment: Option<String>,
    /// The same values `context_vars_union` returns.
    pub vars: VarMap,
    /// Every candidate source file (existing or not).
    pub sources: Vec<SourceStamp>,
    /// False when a source could not be read or parsed. Callers must not
    /// cache the snapshot: the next call may succeed.
    pub cacheable: bool,
}

/// Compute editor variables and their source stamps.
///
/// The variable semantics mirror
/// [`context_vars_union`](crate::chain::context_vars_union) exactly:
/// selected environment + session first, then the union of every
/// environment, then `$historyFolder` alone.
pub fn context_snapshot(http_path: &Path, env_name: Option<&str>) -> ContextSnapshot {
    let mut cacheable = true;
    let mut sources = Vec::new();

    match env::load_environments_with_stamps(http_path) {
        Ok((environments, stamps)) => {
            sources = stamps;
            if let Ok((environment, env_vars)) = env::resolve_environment(&environments, env_name) {
                match Session::load(http_path) {
                    Ok(session) => {
                        let vars = merge_context_vars(
                            env_vars,
                            session.values_ref(&session::env_key(environment)),
                        );
                        sources.push(session_stamp(http_path));
                        return ContextSnapshot {
                            environment: environment.map(str::to_string),
                            vars,
                            sources,
                            cacheable,
                        };
                    }
                    // Mirrors `context_vars_union`: a broken session file
                    // degrades to the environment union.
                    Err(_) => cacheable = false,
                }
            }
            // Ambiguous or unknown environment: union fallback.
            union_fallback(http_path, &environments, sources, cacheable)
        }
        Err(_) => {
            // `context_vars_union` retries the load for the union
            // fallback; a transient error may not repeat.
            let mut vars = VarMap::new();
            if let Ok((environments, stamps)) = env::load_environments_with_stamps(http_path) {
                sources = stamps;
                vars = union_vars(&environments);
            }
            finish_fallback(http_path, vars, sources, false)
        }
    }
}

/// Union fallback after the environment files loaded successfully but
/// the selected environment/session did not resolve.
fn union_fallback(
    http_path: &Path,
    environments: &Environments,
    sources: Vec<SourceStamp>,
    cacheable: bool,
) -> ContextSnapshot {
    let vars = union_vars(environments);
    finish_fallback(http_path, vars, sources, cacheable)
}

fn finish_fallback(
    http_path: &Path,
    mut vars: VarMap,
    mut sources: Vec<SourceStamp>,
    cacheable: bool,
) -> ContextSnapshot {
    vars.insert("$historyFolder".to_string(), ".httpc-history".to_string());
    let session = Session::path_for(http_path);
    if !sources.iter().any(|stamp| stamp.path == session) {
        sources.push(SourceStamp::probe(&session));
    }
    ContextSnapshot {
        environment: None,
        vars,
        sources,
        cacheable,
    }
}

/// Union of every environment's keys (no session values), matching the
/// degraded mode of `context_vars_union`.
fn union_vars(environments: &Environments) -> VarMap {
    let mut vars = VarMap::new();
    for env_vars in environments.environments.values() {
        vars.extend(env_vars.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    vars
}

fn session_stamp(http_path: &Path) -> SourceStamp {
    SourceStamp::probe(&Session::path_for(http_path))
}

/// Shared merge order: environment < session < `$historyFolder`.
pub(crate) fn merge_context_vars(env_vars: &VarMap, session_vars: Option<&VarMap>) -> VarMap {
    let mut vars = env_vars.clone();
    if let Some(session_vars) = session_vars {
        vars.extend(session_vars.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    vars.insert("$historyFolder".to_string(), ".httpc-history".to_string());
    vars
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "httpc-context-test-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    fn http_file(dir: &Path) -> PathBuf {
        let path = dir.join("api.http");
        write(&path, "GET https://example.com/\n");
        path
    }

    #[test]
    fn snapshot_matches_context_vars_and_records_sources() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);
        write(
            &dir.0.join("http-client.env.json"),
            r#"{ "dev": { "host": "http://dev" } }"#,
        );
        write(
            &dir.0.join(".httpc-session.json"),
            r#"{ "dev": { "token": "t0" } }"#,
        );

        let snapshot = context_snapshot(&http, Some("dev"));
        assert!(snapshot.cacheable);
        assert_eq!(snapshot.environment.as_deref(), Some("dev"));
        assert_eq!(
            snapshot.vars.get("host").map(String::as_str),
            Some("http://dev")
        );
        assert_eq!(snapshot.vars.get("token").map(String::as_str), Some("t0"));
        assert_eq!(
            snapshot.vars.get("$historyFolder").map(String::as_str),
            Some(".httpc-history")
        );
        assert_eq!(snapshot.vars, crate::context_vars_union(&http, Some("dev")));

        // Existing env + session files and the missing private sibling
        // are all tracked.
        let paths: Vec<_> = snapshot.sources.iter().map(|s| s.path.clone()).collect();
        assert!(paths.contains(&dir.0.join("http-client.env.json")));
        assert!(paths.contains(&dir.0.join("http-client.private.env.json")));
        assert!(paths.contains(&dir.0.join(".httpc-session.json")));
        assert!(snapshot.sources.iter().all(SourceStamp::is_current));
    }

    #[test]
    fn snapshot_degrades_to_the_environment_union() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);
        write(
            &dir.0.join("http-client.env.json"),
            r#"{ "dev": { "a": "1" }, "prod": { "b": "2" } }"#,
        );

        // Two environments and no selection is ambiguous.
        let snapshot = context_snapshot(&http, None);
        assert!(snapshot.cacheable);
        assert_eq!(snapshot.environment, None);
        assert_eq!(snapshot.vars.get("a").map(String::as_str), Some("1"));
        assert_eq!(snapshot.vars.get("b").map(String::as_str), Some("2"));
        assert_eq!(snapshot.vars, crate::context_vars_union(&http, None));
    }

    #[test]
    fn stamps_track_edits_creation_and_deletion() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);
        let env = dir.0.join("http-client.env.json");

        let snapshot = context_snapshot(&http, None);
        assert!(snapshot.sources.iter().all(SourceStamp::is_current));
        let env_stamp = snapshot
            .sources
            .iter()
            .find(|stamp| stamp.path == env)
            .expect("missing env file is tracked");
        assert_eq!(env_stamp.state, StampState::Missing);
        assert!(env_stamp.is_current());

        // Creating a previously missing candidate invalidates it.
        write(&env, r#"{ "dev": { "host": "http://dev" } }"#);
        assert!(!env_stamp.is_current());

        let after_create = context_snapshot(&http, None);
        let env_stamp = after_create
            .sources
            .iter()
            .find(|stamp| stamp.path == env)
            .expect("created env file is tracked");
        assert!(env_stamp.is_current());
        assert_eq!(
            after_create.vars.get("host").map(String::as_str),
            Some("http://dev")
        );

        // Editing the contents changes the stamp.
        write(&env, r#"{ "dev": { "host": "http://changed" } }"#);
        assert!(!env_stamp.is_current());
        let edited = context_snapshot(&http, None);
        assert_eq!(
            edited.vars.get("host").map(String::as_str),
            Some("http://changed")
        );

        // Deleting it invalidates too.
        fs::remove_file(&env).unwrap();
        assert!(
            !edited
                .sources
                .iter()
                .find(|stamp| stamp.path == env)
                .unwrap()
                .is_current()
        );
    }

    #[test]
    fn private_file_skipped_by_expose_to_is_still_tracked() {
        let dir = TempDir::new();
        let sub = dir.0.join("sub");
        fs::create_dir_all(&sub).unwrap();
        let http = http_file(&sub);
        let private = dir.0.join("http-client.private.env.json");
        write(
            &private,
            r#"{ "expose-to": ["nope.http"], "dev": { "a": "1" } }"#,
        );

        let snapshot = context_snapshot(&http, None);
        let stamp = snapshot
            .sources
            .iter()
            .find(|stamp| stamp.path == private)
            .expect("skipped private file is still tracked");
        assert!(stamp.is_present());
        assert!(!snapshot.vars.contains_key("a"), "expose-to still applies");
    }
}
