//! Session persistence for request chaining.
//!
//! Values extracted by `> name = source` rules are stored in
//! `.httpc-session.json` next to the `.http` file, keyed by environment
//! name, so later `httpc run` invocations (and later requests in
//! `--all`) can use them as `{{variables}}`.
//!
//! Precedence when building request variables (lowest → highest):
//! environment files → session values → CLI `--var`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::de::Error as _;
use serde_json::{Value, json};

use crate::error::{HttpcError, Result};
use crate::paths::normalize_lexical;
use crate::text::json_scalar_to_string;
use crate::vars::VarMap;

/// File name of the per-`.http` session store.
pub const SESSION_FILE: &str = ".httpc-session.json";
/// Sessions are small variable maps; a larger file is either corrupt or
/// not ours, and reading it would only waste memory.
const MAX_SESSION_BYTES: u64 = 4 * 1024 * 1024;
/// Bounded wait for another process's advisory lock. The lock is
/// released automatically when that process exits.
const LOCK_WAIT: Duration = Duration::from_secs(2);
const LOCK_RETRY: Duration = Duration::from_millis(50);

/// One in-process mutex per session path. The OS advisory lock
/// serializes processes; this map serializes threads in the same process
/// without making every reader pay for a lock file.
static SESSION_LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Per-session write counter for tests that assert batching (`run_all`
/// must flush once, not once per request). Compiled out of release.
#[cfg(test)]
static SESSION_WRITE_COUNTS: LazyLock<Mutex<HashMap<PathBuf, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Number of `update_and_save` calls for `http_path` so far (tests only).
#[cfg(test)]
pub(crate) fn session_write_count(http_path: &Path) -> usize {
    SESSION_WRITE_COUNTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&Session::path_for(http_path))
        .copied()
        .unwrap_or(0)
}

/// Extracted variables for one `.http` file, grouped by environment name.
/// The empty string key is used when no environment is selected.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Session {
    environments: BTreeMap<String, VarMap>,
}

impl Session {
    /// Absolute session path for a `.http` file (sibling file).
    ///
    /// A relative `api.http` input must address the same file as its
    /// absolute spelling, otherwise the in-process and advisory locks
    /// would not agree.
    pub fn path_for(http_path: &Path) -> PathBuf {
        let absolute = std::path::absolute(http_path)
            .map(|path| normalize_lexical(&path))
            .unwrap_or_else(|_| http_path.to_path_buf());
        absolute
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .join(SESSION_FILE)
    }

    /// Load the session for `http_path`; a missing file yields an empty
    /// session, a corrupt file is an error.
    pub fn load(http_path: &Path) -> Result<Self> {
        Self::load_path(&Self::path_for(http_path))
    }

    fn load_path(path: &Path) -> Result<Self> {
        let text = match crate::fs_io::read_to_string_capped(path, MAX_SESSION_BYTES) {
            Ok(text) => text,
            Err(crate::fs_io::ReadError::Io { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                return Ok(Self::default());
            }
            Err(error) => return Err(error.into()),
        };
        let value: Value =
            serde_json::from_str(&text).map_err(|source| HttpcError::SessionParse {
                path: path.to_path_buf(),
                source,
            })?;
        let object = value.as_object().ok_or_else(|| HttpcError::SessionParse {
            path: path.to_path_buf(),
            source: serde_json::Error::custom("top-level value must be an object of environments"),
        })?;

        let mut environments = BTreeMap::new();
        for (env_name, env_value) in object {
            let vars = env_value
                .as_object()
                .ok_or_else(|| HttpcError::SessionParse {
                    path: path.to_path_buf(),
                    source: serde_json::Error::custom(format!(
                        "environment {env_name:?} must be an object of variables"
                    )),
                })?;
            let mut map = VarMap::new();
            for (key, value) in vars {
                // Scalars keep their natural text and objects/arrays stay
                // lossless compact JSON, matching environment files.
                map.insert(key.clone(), json_scalar_to_string(value));
            }
            environments.insert(env_name.clone(), map);
        }
        Ok(Self { environments })
    }

    /// Owned view of the values recorded for `env_key`; test helper.
    #[cfg(test)]
    pub fn values(&self, env_key: &str) -> VarMap {
        self.values_ref(env_key).cloned().unwrap_or_default()
    }

    /// Borrowed view of the values recorded for `env_key`; `None` when
    /// the block is absent. Merge paths use this to avoid cloning the
    /// whole block.
    pub fn values_ref(&self, env_key: &str) -> Option<&VarMap> {
        self.environments.get(env_key)
    }

    /// Merge `updates` into the block for `env_key`.
    pub fn update(&mut self, env_key: &str, updates: &VarMap) {
        let entry = self.environments.entry(env_key.to_string()).or_default();
        entry.extend(updates.iter().map(|(k, v)| (k.clone(), v.clone())));
    }

    /// Read the current on-disk session, merge `updates`, and write it
    /// back under an in-process mutex plus an OS advisory lock.
    ///
    /// Concurrent runs on the same `.http` file therefore keep each
    /// other's keys: only same-key writes are last-writer-wins.
    pub fn update_and_save(http_path: &Path, env_key: &str, updates: &VarMap) -> Result<Self> {
        let path = Self::path_for(http_path);
        #[cfg(test)]
        {
            let mut counts = SESSION_WRITE_COUNTS
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *counts.entry(path.clone()).or_default() += 1;
        }
        let local = path_lock(&path);
        let _local_guard = local
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _file_lock = acquire_lock_file(&path)?;

        let mut session = Self::load_path(&path)?;
        session.update(env_key, updates);
        session.save_to(&path)?;
        Ok(session)
    }

    fn save_to(&self, path: &Path) -> Result<()> {
        let mut root = serde_json::Map::new();
        for (env_name, vars) in &self.environments {
            let mut env_map = serde_json::Map::new();
            for (key, value) in vars {
                env_map.insert(key.clone(), json!(value));
            }
            root.insert(env_name.clone(), Value::Object(env_map));
        }
        let text = serde_json::to_string_pretty(&Value::Object(root)).map_err(|source| {
            HttpcError::SessionParse {
                path: path.to_path_buf(),
                source,
            }
        })?;

        crate::fs_io::write_atomic(path, text.as_bytes()).map_err(|source| HttpcError::IoWrite {
            path: path.to_path_buf(),
            source,
        })
    }
}

fn path_lock(path: &Path) -> Arc<Mutex<()>> {
    let mut locks = SESSION_LOCKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    locks.entry(path.to_path_buf()).or_default().clone()
}

/// Acquire an exclusive advisory lock on `<session>.lock`, retrying for
/// a bounded time. The returned handle must stay alive until the write
/// completes; closing it releases the lock.
fn acquire_lock_file(path: &Path) -> Result<std::fs::File> {
    let lock_path = path.with_file_name(format!("{SESSION_FILE}.lock"));
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|source| HttpcError::Io {
            path: lock_path.clone(),
            source,
        })?;

    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(HttpcError::SessionLocked {
                        path: path.to_path_buf(),
                    });
                }
                std::thread::sleep(LOCK_RETRY);
            }
            Err(std::fs::TryLockError::Error(source)) => {
                return Err(HttpcError::Io {
                    path: lock_path.clone(),
                    source,
                });
            }
        }
    }
}

/// Session block key for an environment: its name, or `""` when no
/// environment is selected.
pub fn env_key(environment: Option<&str>) -> String {
    environment.unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::fs;

    #[test]
    fn missing_file_loads_empty_session() {
        let dir = TempDir::new("session");
        let session = Session::load(&dir.http_path()).unwrap();
        assert!(session.values("dev").is_empty());
    }

    #[test]
    fn save_and_load_roundtrip_per_environment() {
        let dir = TempDir::new("session");
        let http = dir.http_path();
        let mut session = Session::default();
        session.update(
            "dev",
            &VarMap::from([("token".to_string(), "abc".to_string())]),
        );
        session.update(
            "prod",
            &VarMap::from([("token".to_string(), "xyz".to_string())]),
        );
        session.save_to(&Session::path_for(&http)).unwrap();

        let loaded = Session::load(&http).unwrap();
        assert_eq!(
            loaded.values("dev").get("token").map(String::as_str),
            Some("abc")
        );
        assert_eq!(
            loaded.values("prod").get("token").map(String::as_str),
            Some("xyz")
        );
        assert!(loaded.values("").is_empty());
    }

    #[test]
    fn update_merges_without_dropping_other_keys() {
        let mut session = Session::default();
        session.update("dev", &VarMap::from([("a".to_string(), "1".to_string())]));
        session.update("dev", &VarMap::from([("b".to_string(), "2".to_string())]));
        let values = session.values("dev");
        assert_eq!(values.len(), 2);
        assert_eq!(values.get("a").map(String::as_str), Some("1"));
        assert_eq!(values.get("b").map(String::as_str), Some("2"));
    }

    #[test]
    fn corrupt_session_is_an_error() {
        let dir = TempDir::new("session");
        let http = dir.http_path();
        fs::write(Session::path_for(&http), "{not json").unwrap();
        assert!(matches!(
            Session::load(&http),
            Err(HttpcError::SessionParse { .. })
        ));
    }

    #[test]
    fn non_string_values_are_preserved() {
        let dir = TempDir::new("session");
        let http = dir.http_path();
        fs::write(
            Session::path_for(&http),
            r#"{"dev":{"port":8080,"flag":true,"obj":{"a":1}}}"#,
        )
        .unwrap();

        let session = Session::load(&http).unwrap();
        let values = session.values("dev");
        assert_eq!(values.get("port").map(String::as_str), Some("8080"));
        assert_eq!(values.get("flag").map(String::as_str), Some("true"));
        assert_eq!(values.get("obj").map(String::as_str), Some(r#"{"a":1}"#));
    }

    #[test]
    fn update_and_save_merges_with_the_current_file() {
        let dir = TempDir::new("session");
        let http = dir.http_path();
        fs::write(Session::path_for(&http), r#"{"dev":{"a":"1"}}"#).unwrap();

        let merged = Session::update_and_save(
            &http,
            "dev",
            &VarMap::from([("b".to_string(), "2".to_string())]),
        )
        .unwrap();
        assert_eq!(merged.values("dev").get("a").map(String::as_str), Some("1"));
        assert_eq!(merged.values("dev").get("b").map(String::as_str), Some("2"));

        let reloaded = Session::load(&http).unwrap();
        assert_eq!(
            reloaded.values("dev").get("a").map(String::as_str),
            Some("1")
        );
        assert_eq!(
            reloaded.values("dev").get("b").map(String::as_str),
            Some("2")
        );
    }

    #[test]
    fn concurrent_updates_keep_disjoint_keys() {
        let dir = TempDir::new("session");
        let http = dir.http_path();

        let handles: Vec<_> = (0..8)
            .map(|index| {
                let http = http.clone();
                std::thread::spawn(move || {
                    let mut updates = VarMap::new();
                    updates.insert(format!("k{index}"), index.to_string());
                    Session::update_and_save(&http, "dev", &updates).unwrap();
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }

        let session = Session::load(&http).unwrap();
        let values = session.values("dev");
        for index in 0..8 {
            assert_eq!(
                values.get(&format!("k{index}")).map(String::as_str),
                Some(index.to_string().as_str())
            );
        }
    }

    #[test]
    fn session_path_is_absolute_for_relative_inputs() {
        let path = Session::path_for(Path::new("api.http"));
        assert!(path.is_absolute(), "{path:?}");
        assert_eq!(path.file_name().unwrap(), SESSION_FILE);
    }
}
