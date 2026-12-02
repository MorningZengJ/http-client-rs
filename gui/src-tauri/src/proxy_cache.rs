//! Short-lived cache for the status bar's effective-proxy readout.
//!
//! `System` mode reads the Windows `Internet Settings` registry values,
//! and the frontend re-resolves the readout after every settings change
//! (save, skin commit, connection probe). The OS value changes rarely,
//! so a short TTL removes the repeated registry reads without making
//! the readout feel stale. `Direct` / `Env` / `Manual` are pure and
//! bypass the cache.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use httpc_core::facade::run::{ProxySetting, effective_proxy_url};

/// How long a resolved system proxy is reused.
const TTL: Duration = Duration::from_secs(10);

struct Cached {
    key: ProxySetting,
    at: Instant,
    value: Option<String>,
}

/// Thread-safe cache shared through Tauri managed state.
#[derive(Clone, Default)]
pub struct ProxyCache {
    inner: Arc<Mutex<Option<Cached>>>,
}

impl ProxyCache {
    /// Resolve `setting` to the URL the status bar shows.
    pub fn effective(&self, setting: &ProxySetting) -> Option<String> {
        match setting {
            ProxySetting::System => {
                self.get_or_compute(setting, TTL, || effective_proxy_url(setting))
            }
            _ => effective_proxy_url(setting),
        }
    }

    fn get_or_compute<F>(&self, key: &ProxySetting, ttl: Duration, compute: F) -> Option<String>
    where
        F: FnOnce() -> Option<String>,
    {
        if let Some(cached) = self.lock().as_ref()
            && cached.key == *key
            && cached.at.elapsed() < ttl
        {
            return cached.value.clone();
        }
        // The registry read happens outside the lock; two concurrent
        // callers may both compute the same value.
        let value = compute();
        *self.lock() = Some(Cached {
            key: key.clone(),
            at: Instant::now(),
            value: value.clone(),
        });
        value
    }

    fn lock(&self) -> MutexGuard<'_, Option<Cached>> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn system_reads_are_reused_within_the_ttl() {
        let cache = ProxyCache::default();
        let calls = AtomicUsize::new(0);
        let compute = || {
            calls.fetch_add(1, Ordering::Relaxed);
            Some("http://proxy:8080".to_string())
        };

        let first = cache.get_or_compute(&ProxySetting::System, TTL, compute);
        let second = cache.get_or_compute(&ProxySetting::System, TTL, || {
            calls.fetch_add(1, Ordering::Relaxed);
            Some("http://proxy:8080".to_string())
        });
        assert_eq!(first.as_deref(), Some("http://proxy:8080"));
        assert_eq!(second, first);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn key_and_ttl_changes_recompute() {
        let cache = ProxyCache::default();
        let calls = AtomicUsize::new(0);
        let compute = |value: &str| {
            calls.fetch_add(1, Ordering::Relaxed);
            Some(value.to_string())
        };

        cache.get_or_compute(&ProxySetting::System, TTL, || compute("one"));
        cache.get_or_compute(&ProxySetting::System, Duration::ZERO, || compute("two"));
        cache.get_or_compute(&ProxySetting::Manual("http://manual".into()), TTL, || {
            compute("three")
        });
        assert_eq!(calls.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn manual_and_direct_modes_are_resolved_without_the_cache() {
        let cache = ProxyCache::default();
        assert_eq!(
            cache.effective(&ProxySetting::Manual("socks5://127.0.0.1:1080".into())),
            Some("socks5://127.0.0.1:1080".into())
        );
        assert_eq!(cache.effective(&ProxySetting::Direct), None);
        assert_eq!(cache.effective(&ProxySetting::Env), None);
    }
}
