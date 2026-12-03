//! Shared helpers for unit tests in this crate.
//!
//! Keeping the temp-directory and canned-fetcher implementations here
//! removes per-module copies that drifted in naming and cleanup behavior.

use std::collections::HashMap;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::intercept::fetcher::{FetchRequest, FetchResponse, HttpFetcher};

/// Self-cleaning temporary directory with a unique, label-prefixed name.
///
/// The atomic counter keeps parallel tests from colliding when the clock
/// returns the same nanosecond.
pub(crate) struct TempDir(pub(crate) PathBuf);

impl TempDir {
    pub(crate) fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "httpc-{label}-test-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// `api.http` inside this directory (not created).
    pub(crate) fn http_path(&self) -> PathBuf {
        self.0.join("api.http")
    }

    /// Write `content` to `name` inside this directory and return the path.
    pub(crate) fn write(&self, name: &str, content: &str) -> PathBuf {
        let path = self.0.join(name);
        write(&path, content);
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

/// Write `text` to `path`, creating parent directories first.
pub(crate) fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

/// `dir/api.http` containing a minimal GET request, for tests that only
/// need a file location.
pub(crate) fn http_path(dir: &Path) -> PathBuf {
    let path = dir.join("api.http");
    write(&path, "GET http://target.test/\n");
    path
}

/// Canned fetcher: records calls and serves configured URLs.
#[derive(Default)]
pub(crate) struct MockFetcher {
    pub(crate) responses: Mutex<HashMap<String, (u16, String)>>,
    pub(crate) calls: Mutex<Vec<FetchRequest>>,
}

impl MockFetcher {
    /// Serve `(url, status, body)` tuples. Returns an `Arc` because the
    /// interceptor loader takes a shared fetcher.
    pub(crate) fn with(responses: &[(&str, u16, &str)]) -> Arc<Self> {
        let mut map = HashMap::new();
        for (url, status, body) in responses {
            map.insert((*url).to_string(), (*status, (*body).to_string()));
        }
        Arc::new(Self {
            responses: Mutex::new(map),
            calls: Mutex::new(Vec::new()),
        })
    }

    /// Serve `(url, body)` tuples with status 200.
    pub(crate) fn with_modules(modules: &[(&str, &str)]) -> Self {
        let mut map = HashMap::new();
        for (url, body) in modules {
            map.insert((*url).to_string(), (200, (*body).to_string()));
        }
        Self {
            responses: Mutex::new(map),
            calls: Mutex::new(Vec::new()),
        }
    }
}

impl HttpFetcher for MockFetcher {
    fn fetch(&self, request: FetchRequest) -> Result<FetchResponse, String> {
        self.calls.lock().unwrap().push(request.clone());
        match self.responses.lock().unwrap().get(&request.url) {
            Some((status, body)) => Ok(FetchResponse {
                status: *status,
                status_text: "OK".into(),
                url: request.url,
                headers: vec![("content-type".into(), "application/json".into())],
                body: body.clone(),
            }),
            None => Err(format!("mock has no {}", request.url)),
        }
    }
}
