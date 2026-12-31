//! Cached directory header rules for the editor.
//!
//! `analyze_buffer`, `resolve_request` and the inherited-header preview
//! all need the same `.headers.*` cascade for one `.http` file. Loading
//! it walks every ancestor directory and parses each rules file, which
//! is wasteful on a refresh that fires per edit.
//!
//! Each entry stores the snapshot's file stamps; a lookup revalidates
//! them with metadata only (no reads) and recomputes when any candidate
//! file changed, appeared, or disappeared. A short TTL covers
//! filesystems with coarse timestamps, and [`HeaderRulesCache::clear`]
//! is called on watcher events and after saves/trash operations that can
//! rewrite or remove a rules file.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use httpc_core::facade::editor::{HeaderRules, SourceStamp, header_rules_snapshot};
use httpc_core::facade::error::HttpcError;
use httpc_core::facade::workspace::path_key;

/// Upper bound on cached `.http` files. Only files open in the editor
/// populate the cache, so this is generous.
const MAX_ENTRIES: usize = 64;
/// Re-read even when every stamp matches, bounding staleness on
/// filesystems whose metadata lags (network shares) and covering edits
/// that preserve length within one timestamp tick.
const TTL: Duration = Duration::from_secs(2);

struct Entry {
    rules: Arc<HeaderRules>,
    sources: Vec<SourceStamp>,
    created: Instant,
}

#[derive(Default)]
struct Inner {
    entries: HashMap<String, Entry>,
}

/// Thread-safe cache shared through Tauri managed state.
#[derive(Clone, Default)]
pub struct HeaderRulesCache {
    inner: Arc<Mutex<Inner>>,
}

impl HeaderRulesCache {
    /// Rules for `http_path`, reusing a validated entry when possible.
    ///
    /// Load and parse failures are returned to the caller and never
    /// cached: the next call may succeed after the user fixes the file.
    /// The error is boxed because the success value is a single `Arc`
    /// and `HttpcError` is deliberately rich (structured chain).
    pub fn rules(&self, http_path: &Path) -> Result<Arc<HeaderRules>, Box<HttpcError>> {
        let key = path_key(http_path);

        // Take the entry out while validating so metadata I/O does not
        // hold the lock. A concurrent caller may compute the same value
        // and win the insert; the results are identical.
        let cached = self.lock().entries.remove(&key);
        if let Some(entry) = cached
            && entry.created.elapsed() < TTL
            && entry.sources.iter().all(SourceStamp::is_current)
        {
            return Ok(entry.rules);
        }

        let snapshot = header_rules_snapshot(http_path).map_err(Box::new)?;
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
                    rules: Arc::clone(&snapshot.rules),
                    sources: snapshot.sources,
                    created: Instant::now(),
                },
            );
        }
        Ok(snapshot.rules)
    }

    /// Drop every entry. Called when files may have changed outside the
    /// stamp model (watcher events, editor saves, trash operations).
    pub fn clear(&self) {
        self.lock().entries.clear();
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
    use httpc_core::facade::http::HttpRequest;
    use std::fs;
    use std::path::PathBuf;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "httpc-header-cache-test-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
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

    fn http_file(dir: &Path) -> PathBuf {
        let path = dir.join("api.http");
        fs::write(&path, "GET https://example.com/\n").unwrap();
        path
    }

    fn request() -> HttpRequest {
        HttpRequest {
            name: None,
            method: "GET".into(),
            url: "https://example.com/".into(),
            headers: Vec::new(),
            body: None,
            line: 1,
            flags: Default::default(),
            save_targets: Vec::new(),
            extract: Vec::new(),
            version: None,
            timeout: None,
            connection_timeout: None,
            proxy: None,
            pre_scripts: Vec::new(),
            response_scripts: Vec::new(),
        }
    }

    fn header_value(rules: &HeaderRules, name: &str) -> Option<String> {
        let applied = rules.apply(request(), &Default::default()).unwrap();
        applied
            .headers
            .into_iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    }

    #[test]
    fn repeated_calls_reuse_the_snapshot() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);
        fs::write(dir.0.join(".headers.yml"), "headers:\n  X-Client: httpc\n").unwrap();

        let cache = HeaderRulesCache::default();
        let first = cache.rules(&http).unwrap();
        let second = cache.rules(&http).unwrap();
        assert!(Arc::ptr_eq(&first, &second), "a warm entry is reused");
        assert_eq!(header_value(&first, "X-Client").as_deref(), Some("httpc"));
    }

    #[test]
    fn editing_the_winning_file_invalidates_the_entry() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);
        fs::write(dir.0.join(".headers.yml"), "headers:\n  X-Client: one\n").unwrap();

        let cache = HeaderRulesCache::default();
        let first = cache.rules(&http).unwrap();
        assert_eq!(header_value(&first, "X-Client").as_deref(), Some("one"));

        fs::write(dir.0.join(".headers.yml"), "headers:\n  X-Client: two\n").unwrap();
        // Same length as "one" (both three characters): on filesystems
        // with coarse timestamps the metadata stamp can stay identical
        // within one tick, so exercise the explicit invalidation path the
        // watcher/save handlers use instead of relying on the clock.
        cache.clear();
        let second = cache.rules(&http).unwrap();
        assert!(!Arc::ptr_eq(&first, &second), "clear invalidates the entry");
        assert_eq!(header_value(&second, "X-Client").as_deref(), Some("two"));
    }

    #[test]
    fn changing_the_file_length_invalidates_the_entry() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);
        fs::write(dir.0.join(".headers.yml"), "headers:\n  X-Client: one\n").unwrap();

        let cache = HeaderRulesCache::default();
        let first = cache.rules(&http).unwrap();
        assert_eq!(header_value(&first, "X-Client").as_deref(), Some("one"));

        fs::write(
            dir.0.join(".headers.yml"),
            "headers:\n  X-Client: longer-name\n",
        )
        .unwrap();
        let second = cache.rules(&http).unwrap();
        assert!(!Arc::ptr_eq(&first, &second), "changed length invalidates");
        assert_eq!(
            header_value(&second, "X-Client").as_deref(),
            Some("longer-name")
        );
    }

    #[test]
    fn creating_a_higher_priority_file_invalidates_the_entry() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);
        fs::write(
            dir.0.join(".headers.json"),
            r#"{"headers":{"X-Client":"json"}}"#,
        )
        .unwrap();

        let cache = HeaderRulesCache::default();
        let first = cache.rules(&http).unwrap();
        assert_eq!(header_value(&first, "X-Client").as_deref(), Some("json"));

        fs::write(dir.0.join(".headers.yml"), "headers:\n  X-Client: yml\n").unwrap();
        let second = cache.rules(&http).unwrap();
        assert!(
            !Arc::ptr_eq(&first, &second),
            "a newly created candidate must invalidate"
        );
        assert_eq!(header_value(&second, "X-Client").as_deref(), Some("yml"));
    }

    #[test]
    fn clear_drops_entries_and_errors_are_not_cached() {
        let dir = TempDir::new();
        let http = http_file(&dir.0);
        let cache = HeaderRulesCache::default();

        let first = cache.rules(&http).unwrap();
        cache.clear();
        let second = cache.rules(&http).unwrap();
        assert!(!Arc::ptr_eq(&first, &second), "clear forces a reload");

        // A broken file is an error on every call; once fixed, the next
        // call succeeds (nothing cached the failure).
        fs::write(dir.0.join(".headers.json"), "{not json").unwrap();
        assert!(cache.rules(&http).is_err());
        fs::write(dir.0.join(".headers.json"), r#"{"headers":{"X-Ok":"1"}}"#).unwrap();
        let fixed = cache.rules(&http).unwrap();
        assert_eq!(header_value(&fixed, "X-Ok").as_deref(), Some("1"));
    }
}
