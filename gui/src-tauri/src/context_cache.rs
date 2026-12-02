//! Cached editor context variables (environment + session + built-ins).
//!
//! `diagnostics`, `completions` and `jump_file_reference` all need the
//! same variable map. Recomputing it walks every ancestor directory and
//! parses each environment/session file, which is wasteful for
//! completions that fire on every keystroke.
//!
//! Each entry stores the snapshot's file stamps; a lookup revalidates
//! them with metadata only (no reads) and recomputes when any candidate
//! file changed, appeared, or disappeared. A short TTL covers
//! filesystems with coarse timestamps, and [`ContextCache::clear`] is
//! called on watcher events and after saves/runs that can rewrite
//! environment or session files.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use httpc_core::facade::editor::{ContextSnapshot, SourceStamp, VarMap, context_snapshot};
use httpc_core::facade::workspace::path_key;

/// Upper bound on cached `.http` files. Only files open in the editor
/// populate the cache, so this is generous.
const MAX_ENTRIES: usize = 64;
/// Re-read even when every stamp matches, bounding staleness on
/// filesystems whose metadata lags (network shares) and covering edits
/// that preserve length within one timestamp tick.
const TTL: Duration = Duration::from_secs(2);

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    /// Normalized absolute path (`path_key` folds separators and case).
    http: String,
    environment: Option<String>,
}

struct Entry {
    vars: Arc<VarMap>,
    sources: Vec<SourceStamp>,
    created: Instant,
}

#[derive(Default)]
struct Inner {
    entries: HashMap<Key, Entry>,
}

/// Thread-safe cache shared through Tauri managed state.
#[derive(Clone, Default)]
pub struct ContextCache {
    inner: Arc<Mutex<Inner>>,
}

impl ContextCache {
    /// Variables for `http_path` under `environment`, reusing a
    /// validated entry when possible. Never falls back to an error: the
    /// snapshot degrades to the environment union like
    /// `context_vars_union`.
    pub fn vars(&self, http_path: &Path, environment: Option<&str>) -> Arc<VarMap> {
        self.vars_with(http_path, environment, TTL, || {
            context_snapshot(http_path, environment)
        })
    }

    /// Drop every entry. Called when files may have changed outside the
    /// stamp model (watcher events, editor saves, request runs that
    /// write extracted session values, trash operations).
    pub fn clear(&self) {
        self.lock().entries.clear();
    }

    fn vars_with<F>(
        &self,
        http_path: &Path,
        environment: Option<&str>,
        ttl: Duration,
        compute: F,
    ) -> Arc<VarMap>
    where
        F: FnOnce() -> ContextSnapshot,
    {
        let key = Key {
            http: path_key(http_path),
            environment: environment.map(str::to_string),
        };

        // Take the entry out while validating so metadata I/O does not
        // hold the lock. A concurrent caller may compute the same value
        // and win the insert; the results are identical.
        let cached = self.lock().entries.remove(&key);
        if let Some(entry) = cached
            && entry.created.elapsed() < ttl
            && entry.sources.iter().all(SourceStamp::is_current)
        {
            return entry.vars;
        }

        let snapshot = compute();
        let vars = Arc::new(snapshot.vars);
        if snapshot.cacheable {
            let mut inner = self.lock();
            if inner.entries.len() >= MAX_ENTRIES
                && let Some(oldest) = inner
                    .entries
                    .iter()
                    .min_by_key(|(_, entry)| entry.created)
                    .map(|(key, _)| key.clone())
            {
                inner.entries.remove(&oldest);
            }
            inner.entries.insert(
                key,
                Entry {
                    vars: Arc::clone(&vars),
                    sources: snapshot.sources,
                    created: Instant::now(),
                },
            );
        }
        vars
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpc_core::facade::editor::StampState;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "httpc-context-cache-test-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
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

    fn snapshot(vars: &[(&str, &str)], cacheable: bool) -> ContextSnapshot {
        ContextSnapshot {
            environment: None,
            vars: vars
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            sources: Vec::new(),
            cacheable,
        }
    }

    #[test]
    fn repeated_calls_reuse_the_snapshot() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);
        write(
            &dir.0.join("http-client.env.json"),
            r#"{ "dev": { "host": "http://dev" } }"#,
        );

        let cache = ContextCache::default();
        let calls = AtomicUsize::new(0);
        let compute = || {
            calls.fetch_add(1, Ordering::Relaxed);
            context_snapshot(&http, None)
        };

        let first = cache.vars_with(&http, None, TTL, compute);
        let second = cache.vars_with(&http, None, TTL, || {
            calls.fetch_add(1, Ordering::Relaxed);
            context_snapshot(&http, None)
        });
        assert_eq!(calls.load(Ordering::Relaxed), 1, "second lookup must hit");
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.get("host").map(String::as_str), Some("http://dev"));
    }

    #[test]
    fn file_changes_and_clear_force_a_recompute() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);
        let env = dir.0.join("http-client.env.json");
        write(&env, r#"{ "dev": { "host": "http://one" } }"#);

        let cache = ContextCache::default();
        let first = cache.vars(&http, None);
        assert_eq!(first.get("host").map(String::as_str), Some("http://one"));

        // Same-length replacement: only the timestamp distinguishes it.
        std::thread::sleep(Duration::from_millis(10));
        write(&env, r#"{ "dev": { "host": "http://two" } }"#);
        let second = cache.vars(&http, None);
        assert_eq!(second.get("host").map(String::as_str), Some("http://two"));

        // A fresh write followed by `clear` recomputes even without a
        // filesystem-visible change.
        cache.clear();
        let third = cache.vars(&http, None);
        assert!(!Arc::ptr_eq(&second, &third));
    }

    #[test]
    fn creating_a_missing_environment_file_invalidates_the_entry() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);

        let cache = ContextCache::default();
        let before = cache.vars(&http, None);
        assert!(!before.contains_key("host"), "{before:?}");

        write(
            &dir.0.join("http-client.env.json"),
            r#"{ "dev": { "host": "http://dev" } }"#,
        );
        let after = cache.vars(&http, None);
        assert_eq!(after.get("host").map(String::as_str), Some("http://dev"));
    }

    #[test]
    fn ttl_expiry_recomputes_even_when_stamps_match() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);
        let cache = ContextCache::default();
        let calls = AtomicUsize::new(0);

        let compute = || {
            calls.fetch_add(1, Ordering::Relaxed);
            snapshot(&[("host", "http://dev")], true)
        };
        let first = cache.vars_with(&http, None, Duration::ZERO, compute);
        let second = cache.vars_with(&http, None, Duration::ZERO, || {
            calls.fetch_add(1, Ordering::Relaxed);
            snapshot(&[("host", "http://dev")], true)
        });
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert!(!Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn uncacheable_snapshots_are_not_stored() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);
        let cache = ContextCache::default();
        let calls = AtomicUsize::new(0);

        for _ in 0..2 {
            cache.vars_with(&http, None, TTL, || {
                calls.fetch_add(1, Ordering::Relaxed);
                snapshot(&[("host", "http://dev")], false)
            });
        }
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn stamps_mark_missing_candidates() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);
        let snapshot = context_snapshot(&http, None);
        assert!(snapshot.sources.iter().any(|stamp| {
            stamp.path.ends_with("http-client.env.json")
                && matches!(stamp.state, StampState::Missing)
        }));
    }
}
