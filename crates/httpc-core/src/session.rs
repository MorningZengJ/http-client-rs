//! Session persistence for request chaining.
//!
//! Values extracted by `> name = source` rules are stored in
//! `.httpc-session.json` next to the `.http` file, keyed by environment
//! name, so later `httpc run` invocations (and later requests in
//! `--all`) can use them as `{{variables}}`.
//!
//! Precedence when building request variables (lowest → highest):
//! environment files → session values → CLI `--var`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::de::Error as _;
use serde_json::{Value, json};

use crate::error::{HttpcError, Result};
use crate::vars::VarMap;

/// File name of the per-`.http` session store.
pub const SESSION_FILE: &str = ".httpc-session.json";

/// Extracted variables for one `.http` file, grouped by environment name.
/// The empty string key is used when no environment is selected.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Session {
    environments: BTreeMap<String, VarMap>,
}

impl Session {
    /// Session path for a `.http` file (sibling file).
    pub fn path_for(http_path: &Path) -> PathBuf {
        let dir = http_path.parent().unwrap_or_else(|| Path::new("."));
        dir.join(SESSION_FILE)
    }

    /// Load the session for `http_path`; a missing file yields an empty
    /// session, a corrupt file is an error.
    pub fn load(http_path: &Path) -> Result<Self> {
        let path = Self::path_for(http_path);
        if !path.is_file() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(&path).map_err(|source| HttpcError::Io {
            path: path.clone(),
            source,
        })?;
        let value: Value =
            serde_json::from_str(&text).map_err(|source| HttpcError::SessionParse {
                path: path.clone(),
                source,
            })?;
        let object = value.as_object().ok_or_else(|| HttpcError::SessionParse {
            path: path.clone(),
            source: serde_json::Error::custom(
                "top-level value must be an object of environments",
            ),
        })?;

        let mut environments = BTreeMap::new();
        for (env_name, env_value) in object {
            let vars = env_value.as_object().ok_or_else(|| HttpcError::SessionParse {
                path: path.clone(),
                source: serde_json::Error::custom(format!(
                    "environment {env_name:?} must be an object of variables"
                )),
            })?;
            let mut map = VarMap::new();
            for (key, value) in vars {
                map.insert(key.clone(), value.as_str().unwrap_or_default().to_string());
            }
            environments.insert(env_name.clone(), map);
        }
        Ok(Self { environments })
    }

    /// Values recorded for `env_key` (see [`env_key`]).
    pub fn values(&self, env_key: &str) -> VarMap {
        self.values_ref(env_key).cloned().unwrap_or_default()
    }

    /// Borrowed view of the values recorded for `env_key`; `None` when
    /// the block is absent. Merge paths use this to avoid cloning the
    /// whole block through [`Session::values`].
    pub fn values_ref(&self, env_key: &str) -> Option<&VarMap> {
        self.environments.get(env_key)
    }

    /// Merge `updates` into the block for `env_key`.
    pub fn update(&mut self, env_key: &str, updates: &VarMap) {
        let entry = self.environments.entry(env_key.to_string()).or_default();
        entry.extend(updates.iter().map(|(k, v)| (k.clone(), v.clone())));
    }

    /// Persist to disk. Writes are atomic (temp file + rename) so a crash
    /// cannot leave a corrupt session behind.
    pub fn save(&self, http_path: &Path) -> Result<()> {
        let path = Self::path_for(http_path);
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
                path: path.clone(),
                source,
            }
        })?;

        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|source| HttpcError::Io {
            path: tmp.clone(),
            source,
        })?;
        std::fs::rename(&tmp, &path).map_err(|source| HttpcError::Io {
            path: path.clone(),
            source,
        })?;
        Ok(())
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
    use std::fs;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "httpc-session-test-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn http_path(&self) -> PathBuf {
            self.0.join("api.http")
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_file_loads_empty_session() {
        let dir = TempDir::new();
        let session = Session::load(&dir.http_path()).unwrap();
        assert!(session.values("dev").is_empty());
    }

    #[test]
    fn save_and_load_roundtrip_per_environment() {
        let dir = TempDir::new();
        let http = dir.http_path();
        let mut session = Session::default();
        session.update("dev", &VarMap::from([("token".to_string(), "abc".to_string())]));
        session.update("prod", &VarMap::from([("token".to_string(), "xyz".to_string())]));
        session.save(&http).unwrap();

        let loaded = Session::load(&http).unwrap();
        assert_eq!(loaded.values("dev").get("token").map(String::as_str), Some("abc"));
        assert_eq!(loaded.values("prod").get("token").map(String::as_str), Some("xyz"));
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
        let dir = TempDir::new();
        let http = dir.http_path();
        fs::write(Session::path_for(&http), "{not json").unwrap();
        assert!(matches!(
            Session::load(&http),
            Err(HttpcError::SessionParse { .. })
        ));
    }
}
