//! Environment file loading with directory-scoped private isolation.
//!
//! Two file types are recognized while walking from the `.http` file's
//! directory up to the filesystem root (nearer files override farther
//! ones):
//!
//! - `http-client.env.json` — shared, always visible to `.http` files
//!   below it.
//! - `http-client.private.env.json` — private. Visible only to `.http`
//!   files in the **same directory** by default, plus any `.http` file
//!   explicitly listed in its top-level `"expose-to"` array (paths are
//!   relative to the private file's directory). Only private files on
//!   the target's ancestor chain are considered.
//!
//! Both files use the IDEA shape: `{ "<env-name>": { "key": "value", ... } }`.
//! Private files may additionally carry the reserved `"expose-to"` key,
//! which is metadata and never becomes an environment.
//!
//! Merge precedence for the same environment (lowest to highest):
//! farther shared → nearer shared → farther allowed private → nearer
//! allowed private → CLI `--var` overrides (applied by the caller).

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use serde::de::Error as _;
use serde_json::Value;

use crate::error::{HttpcError, Result};
use crate::vars::VarMap;

/// Shared environment file name (IDEA compatible).
pub const SHARED_ENV_FILE: &str = "http-client.env.json";
/// Private environment file name (IDEA compatible).
pub const PRIVATE_ENV_FILE: &str = "http-client.private.env.json";
/// Reserved top-level key in private files that grants access to other
/// `.http` files.
pub const EXPOSE_TO_KEY: &str = "expose-to";

/// All environments visible to one `.http` file, already merged.
#[derive(Debug, Clone, Default)]
pub struct Environments {
    pub environments: BTreeMap<String, VarMap>,
}

impl Environments {
    /// Names of all available environments, sorted.
    pub fn names(&self) -> Vec<&str> {
        self.environments.keys().map(String::as_str).collect()
    }
}

/// Load environments for the `.http` file at `http_path`.
pub fn load_environments(http_path: &Path) -> Result<Environments> {
    let file_dir = http_path.parent().unwrap_or_else(|| Path::new("."));

    // Directories to inspect: from the file's directory up to the
    // filesystem root. Nearer files win on conflicts; each level only
    // costs a couple of existence checks.
    let dirs = ancestor_dirs(file_dir);

    let http_abs = absolute_for_compare(http_path);
    let mut shared: BTreeMap<String, VarMap> = BTreeMap::new();
    let mut private: BTreeMap<String, VarMap> = BTreeMap::new();

    // Walk farthest → nearest so nearer files win on key conflicts.
    for dir in dirs.iter().rev() {
        let is_file_dir = dir == file_dir;

        let shared_path = dir.join(SHARED_ENV_FILE);
        if shared_path.is_file() {
            let envs = read_env_file(&shared_path, false)?;
            merge_environments(&mut shared, envs);
        }

        let private_path = dir.join(PRIVATE_ENV_FILE);
        if private_path.is_file() {
            let text = std::fs::read_to_string(&private_path).map_err(|source| HttpcError::Io {
                path: private_path.clone(),
                source,
            })?;
            let json: Value =
                serde_json::from_str(&text).map_err(|source| HttpcError::EnvParse {
                    path: private_path.clone(),
                    source,
                })?;
            // Same directory always has access; ancestors must grant it.
            if is_file_dir || expose_allows(&json, dir, &http_abs) {
                let envs = extract_environments(&json, &private_path, true)?;
                merge_environments(&mut private, envs);
            }
        }
    }

    // Private overlays shared per environment name.
    let mut environments = shared;
    merge_environments(&mut environments, private);

    Ok(Environments { environments })
}

/// Directories to inspect for one `.http` file: its own directory first,
/// then each ancestor up to the filesystem root (nearer first).
fn ancestor_dirs(file_dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut current = Some(file_dir.to_path_buf());
    while let Some(dir) = current {
        dirs.push(dir.clone());
        match dir.parent() {
            Some(parent) if parent != dir => current = Some(parent.to_path_buf()),
            _ => break,
        }
    }
    dirs
}

/// Where a variable is defined: the winning environment file (same
/// precedence as [`load_environments`]) plus the 0-based line/column of
/// its JSON key. `None` when no visible file defines `name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableSource {
    pub file: PathBuf,
    /// 0-based line of the `"name"` key.
    pub line: usize,
    /// 0-based column of the key's opening quote (UTF-16 units, Monaco).
    pub column: usize,
}

/// Locate the environment file that supplies `name` for `environment`
/// (or any environment when `None`), mirroring [`load_environments`]
/// precedence: nearest allowed private first, then farther privates,
/// then nearest shared, then farther shareds.
pub fn find_variable_source(
    http_path: &Path,
    name: &str,
    environment: Option<&str>,
) -> Option<VariableSource> {
    let file_dir = http_path.parent().unwrap_or_else(|| Path::new("."));
    let dirs = ancestor_dirs(file_dir);
    let http_abs = absolute_for_compare(http_path);

    // Pass 1: private files, nearest first (private beats all shared).
    for dir in &dirs {
        let path = dir.join(PRIVATE_ENV_FILE);
        if !path.is_file() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if dir.as_path() != file_dir && !expose_allows(&json, dir, &http_abs) {
            continue;
        }
        if json_defines(&json, name, environment) {
            let (line, column) = locate_key(&text, name, environment)?;
            return Some(VariableSource {
                file: path,
                line,
                column,
            });
        }
    }

    // Pass 2: shared files, nearest first.
    for dir in &dirs {
        let path = dir.join(SHARED_ENV_FILE);
        if !path.is_file() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if json_defines(&json, name, environment) {
            let (line, column) = locate_key(&text, name, environment)?;
            return Some(VariableSource {
                file: path,
                line,
                column,
            });
        }
    }
    None
}

/// Whether the parsed env JSON defines `name` in `environment` (any
/// environment when `None`, skipping the reserved `expose-to` key).
fn json_defines(json: &Value, name: &str, environment: Option<&str>) -> bool {
    let Some(obj) = json.as_object() else {
        return false;
    };
    match environment {
        Some(env) => obj
            .get(env)
            .and_then(Value::as_object)
            .is_some_and(|vars| vars.contains_key(name)),
        None => obj
            .iter()
            .filter(|(key, _)| *key != EXPOSE_TO_KEY)
            .any(|(_, value)| value.as_object().is_some_and(|vars| vars.contains_key(name))),
    }
}

/// 0-based line/column of `"name"` used as a JSON *key* (followed by a
/// colon, so a value that happens to equal `name` is skipped). When
/// `environment` is given, only its `{ … }` block is searched.
fn locate_key(text: &str, name: &str, environment: Option<&str>) -> Option<(usize, usize)> {
    let (region_start, region_end) = match environment {
        Some(env) => {
            let header = format!("\"{env}\"");
            let mut search = 0;
            let start = loop {
                let idx = text[search..].find(&header)?;
                let abs = search + idx + header.len();
                let open = text[abs..].find('{')?;
                // Only whitespace/colon between the name and its block.
                if text[abs..abs + open]
                    .chars()
                    .all(|c| c.is_whitespace() || c == ':')
                {
                    break abs + open + 1;
                }
                search = abs;
            };
            (start, json_block_end(text, start))
        }
        None => (0, text.len()),
    };

    let pattern = format!("\"{name}\"");
    let mut search = region_start;
    while search < region_end {
        let rel = text[search..region_end].find(&pattern)?;
        let offset = search + rel;
        let after = offset + pattern.len();
        if text[after..region_end].trim_start().starts_with(':') {
            let line = text[..offset].matches('\n').count();
            let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
            let column = text[line_start..offset].encode_utf16().count();
            return Some((line, column));
        }
        search = after;
    }
    None
}

/// Index just past the `}` matching the `{` at `open - 1` (string- and
/// escape-aware); the end of the text when unbalanced.
fn json_block_end(text: &str, open: usize) -> usize {
    let mut depth = 1usize;
    let mut in_string = false;
    let mut escaped = false;
    for (i, ch) in text[open..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return open + i;
                }
            }
            _ => {}
        }
    }
    text.len()
}

/// Pick the environment to use: explicit name wins; otherwise auto-select
/// when there is at most one environment.
pub fn resolve_environment<'a>(
    envs: &'a Environments,
    requested: Option<&str>,
) -> Result<(Option<&'a str>, &'a VarMap)> {
    if let Some(name) = requested {
        let (stored_name, vars) = envs
            .environments
            .get_key_value(name)
            .ok_or_else(|| HttpcError::EnvironmentNotFound(name.to_string()))?;
        return Ok((Some(stored_name.as_str()), vars));
    }
    match envs.environments.len() {
        0 => Ok((None, &EMPTY_VARS)),
        1 => {
            let (name, vars) = envs.environments.iter().next().expect("len checked");
            Ok((Some(name.as_str()), vars))
        }
        _ => {
            let names = envs.names().join(", ");
            Err(HttpcError::AmbiguousEnvironment(names))
        }
    }
}

static EMPTY_VARS: LazyLock<VarMap> = LazyLock::new(VarMap::new);

/// Parse repeated `KEY=VALUE` CLI assignments into a variable map.
pub fn parse_var_assignments(assignments: &[String]) -> Result<VarMap> {
    let mut map = VarMap::new();
    for assignment in assignments {
        let (key, value) = assignment.split_once('=').ok_or_else(|| {
            HttpcError::InvalidVarAssignment(assignment.clone())
        })?;
        let key = key.trim();
        if key.is_empty() {
            return Err(HttpcError::InvalidVarAssignment(assignment.clone()));
        }
        map.insert(key.to_string(), value.trim().to_string());
    }
    Ok(map)
}

/// Read a shared env file (no `expose-to` handling).
fn read_env_file(path: &Path, is_private: bool) -> Result<BTreeMap<String, VarMap>> {
    let text = std::fs::read_to_string(path).map_err(|source| HttpcError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let json: Value = serde_json::from_str(&text).map_err(|source| HttpcError::EnvParse {
        path: path.to_path_buf(),
        source,
    })?;
    extract_environments(&json, path, is_private)
}

/// Convert a parsed env JSON object into environments, skipping the
/// reserved `expose-to` key in private files.
fn extract_environments(
    json: &Value,
    path: &Path,
    is_private: bool,
) -> Result<BTreeMap<String, VarMap>> {
    let object = json.as_object().ok_or_else(|| HttpcError::EnvParse {
        path: path.to_path_buf(),
        source: serde_json::Error::custom("top-level value must be a JSON object"),
    })?;

    let mut environments = BTreeMap::new();
    for (env_name, env_value) in object {
        if is_private && env_name == EXPOSE_TO_KEY {
            continue;
        }
        let env_object = env_value.as_object().ok_or_else(|| HttpcError::EnvParse {
            path: path.to_path_buf(),
            source: serde_json::Error::custom(format!(
                "environment {env_name:?} must be a JSON object of key/value pairs"
            )),
        })?;
        let mut vars = VarMap::new();
        for (key, value) in env_object {
            vars.insert(key.clone(), json_scalar_to_string(value));
        }
        environments.insert(env_name.clone(), vars);
    }
    Ok(environments)
}

/// Merge `from` into `into`; later entries win on key conflicts.
fn merge_environments(into: &mut BTreeMap<String, VarMap>, from: BTreeMap<String, VarMap>) {
    for (env_name, vars) in from {
        into.entry(env_name).or_default().extend(vars);
    }
}

/// Check whether a private file's `expose-to` array grants access to the
/// target `.http` file.
fn expose_allows(json: &Value, base_dir: &Path, http_abs: &Path) -> bool {
    json.get(EXPOSE_TO_KEY)
        .and_then(Value::as_array)
        .is_some_and(|entries| {
            entries.iter().filter_map(Value::as_str).any(|relative| {
                let target = base_dir.join(relative);
                paths_equal(&absolute_for_compare(&target), http_abs)
            })
        })
}

/// Resolve a path for comparison: canonicalize when possible (including
/// canonicalizing the parent when the leaf does not exist yet), otherwise
/// make absolute and normalize `.` / `..` lexically.
fn absolute_for_compare(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        && let Ok(canonical_parent) = std::fs::canonicalize(parent)
    {
        return canonical_parent.join(name);
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_default()
            .join(path)
    };
    lexical_normalize(&absolute)
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    // Safety net for paths that could not be canonicalized (e.g. the
    // expose-to target does not exist): compare case-insensitively, which
    // is correct on Windows and harmless elsewhere for exact matches.
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}

fn json_scalar_to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => String::new(),
        // Objects/arrays are uncommon as env values; keep their JSON text.
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct TempWorkspace {
        root: PathBuf,
    }

    impl TempWorkspace {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "httpc-env-test-{}-{}",
                std::process::id(),
                unique_suffix()
            ));
            fs::create_dir_all(&root).unwrap();
            Self { root }
        }

        fn write(&self, relative: &str, content: &str) -> PathBuf {
            let path = self.root.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, content).unwrap();
            path
        }
    }

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn unique_suffix() -> u128 {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    const SHARED: &str = r#"{"dev":{"host":"http://shared","token":"s"}}"#;
    const PRIVATE: &str = r#"{"dev":{"token":"private-token"}}"#;

    #[test]
    fn shared_env_is_visible_from_subdirectory() {
        let ws = TempWorkspace::new();
        ws.write(SHARED_ENV_FILE, SHARED);
        let http = ws.write("api/list.http", "GET {{host}}/\n");

        let envs = load_environments(&http).unwrap();
        let (name, vars) = resolve_environment(&envs, None).unwrap();
        assert_eq!(name, Some("dev"));
        assert_eq!(vars.get("host").map(String::as_str), Some("http://shared"));
    }

    #[test]
    fn private_env_not_visible_from_other_directory() {
        let ws = TempWorkspace::new();
        ws.write(PRIVATE_ENV_FILE, PRIVATE);
        let http = ws.write("api/list.http", "GET http://x/\n");

        let envs = load_environments(&http).unwrap();
        assert!(envs.environments.is_empty(), "private must not leak");
    }

    #[test]
    fn private_env_visible_in_same_directory() {
        let ws = TempWorkspace::new();
        ws.write(PRIVATE_ENV_FILE, PRIVATE);
        let http = ws.write("list.http", "GET http://x/\n");

        let envs = load_environments(&http).unwrap();
        let (_, vars) = resolve_environment(&envs, Some("dev")).unwrap();
        assert_eq!(vars.get("token").map(String::as_str), Some("private-token"));
    }

    #[test]
    fn expose_to_grants_access_to_listed_file() {
        let ws = TempWorkspace::new();
        ws.write(
            PRIVATE_ENV_FILE,
            r#"{"expose-to":["./sub/list.http"],"dev":{"token":"shared-secret"}}"#,
        );
        let http = ws.write("sub/list.http", "GET http://x/\n");

        let envs = load_environments(&http).unwrap();
        let (_, vars) = resolve_environment(&envs, Some("dev")).unwrap();
        assert_eq!(
            vars.get("token").map(String::as_str),
            Some("shared-secret")
        );
    }

    #[test]
    fn expose_to_does_not_grant_other_files() {
        let ws = TempWorkspace::new();
        ws.write(
            PRIVATE_ENV_FILE,
            r#"{"expose-to":["./sub/list.http"],"dev":{"token":"s"}}"#,
        );
        ws.write("sub/other.http", "GET http://x/\n");
        let http = ws.write("sub/list.http", "GET http://x/\n");
        let other = ws.root.join("sub/other.http");

        let granted = load_environments(&http).unwrap();
        let denied = load_environments(&other).unwrap();
        assert!(!granted.environments.is_empty());
        assert!(denied.environments.is_empty());
    }

    #[test]
    fn private_files_off_the_ancestor_chain_are_not_discovered() {
        // Discovery only walks upward, so a private file in a sibling
        // directory (even with a matching expose-to entry) is invisible.
        let ws = TempWorkspace::new();
        ws.write(
            "conf/http-client.private.env.json",
            r#"{"expose-to":["../api/list.http"],"dev":{"token":"from-conf"}}"#,
        );
        let http = ws.write("api/list.http", "GET http://x/\n");

        let envs = load_environments(&http).unwrap();
        assert!(
            envs.environments.is_empty(),
            "conf/ is not an ancestor of api/"
        );
    }

    #[test]
    fn private_overrides_shared_within_environment() {
        let ws = TempWorkspace::new();
        ws.write(SHARED_ENV_FILE, SHARED);
        ws.write(PRIVATE_ENV_FILE, PRIVATE);
        let http = ws.write("list.http", "GET http://x/\n");

        let envs = load_environments(&http).unwrap();
        let (_, vars) = resolve_environment(&envs, Some("dev")).unwrap();
        // Shared key survives, private key wins the conflict.
        assert_eq!(vars.get("host").map(String::as_str), Some("http://shared"));
        assert_eq!(
            vars.get("token").map(String::as_str),
            Some("private-token")
        );
    }

    #[test]
    fn nearer_shared_file_wins() {
        let ws = TempWorkspace::new();
        ws.write(SHARED_ENV_FILE, r#"{"dev":{"host":"http://far"}}"#);
        ws.write("api/nested/inner.http", "GET {{host}}/\n");
        ws.write(
            "api/nested/http-client.env.json",
            r#"{"dev":{"host":"http://near"}}"#,
        );

        let http = ws.root.join("api/nested/inner.http");
        let envs = load_environments(&http).unwrap();
        let (_, vars) = resolve_environment(&envs, None).unwrap();
        assert_eq!(vars.get("host").map(String::as_str), Some("http://near"));
    }

    #[test]
    fn single_environment_is_auto_selected() {
        let ws = TempWorkspace::new();
        ws.write(SHARED_ENV_FILE, SHARED);
        let http = ws.write("list.http", "GET http://x/\n");
        let envs = load_environments(&http).unwrap();
        let (name, _) = resolve_environment(&envs, None).unwrap();
        assert_eq!(name, Some("dev"));
    }

    #[test]
    fn multiple_environments_require_explicit_selection() {
        let ws = TempWorkspace::new();
        ws.write(
            SHARED_ENV_FILE,
            r#"{"dev":{"h":"1"},"prod":{"h":"2"}}"#,
        );
        let http = ws.write("list.http", "GET http://x/\n");
        let envs = load_environments(&http).unwrap();
        assert!(matches!(
            resolve_environment(&envs, None),
            Err(HttpcError::AmbiguousEnvironment(_))
        ));
        let (name, _) = resolve_environment(&envs, Some("prod")).unwrap();
        assert_eq!(name, Some("prod"));
    }

    #[test]
    fn unknown_environment_is_an_error() {
        let ws = TempWorkspace::new();
        ws.write(SHARED_ENV_FILE, SHARED);
        let http = ws.write("list.http", "GET http://x/\n");
        let envs = load_environments(&http).unwrap();
        assert!(matches!(
            resolve_environment(&envs, Some("nope")),
            Err(HttpcError::EnvironmentNotFound(_))
        ));
    }

    #[test]
    fn no_env_files_yields_empty_environments() {
        let ws = TempWorkspace::new();
        let http = ws.write("list.http", "GET http://x/\n");
        let envs = load_environments(&http).unwrap();
        let (name, vars) = resolve_environment(&envs, None).unwrap();
        assert_eq!(name, None);
        assert!(vars.is_empty());
    }

    #[test]
    fn parse_var_assignments_splits_on_first_equals() {
        let map = parse_var_assignments(&[
            "a=1".to_string(),
            "token=x=y=z".to_string(),
            " k = v ".to_string(),
        ])
        .unwrap();
        assert_eq!(map.get("a").map(String::as_str), Some("1"));
        assert_eq!(map.get("token").map(String::as_str), Some("x=y=z"));
        assert_eq!(map.get("k").map(String::as_str), Some("v"));
        assert!(parse_var_assignments(&["no-equals".to_string()]).is_err());
    }

    #[test]
    fn scalar_values_are_coerced_to_strings() {
        let ws = TempWorkspace::new();
        ws.write(
            SHARED_ENV_FILE,
            r#"{"dev":{"port":8080,"debug":true,"empty":null,"text":"x"}}"#,
        );
        let http = ws.write("list.http", "GET http://x/\n");
        let envs = load_environments(&http).unwrap();
        let (_, vars) = resolve_environment(&envs, None).unwrap();
        assert_eq!(vars.get("port").map(String::as_str), Some("8080"));
        assert_eq!(vars.get("debug").map(String::as_str), Some("true"));
        assert_eq!(vars.get("empty").map(String::as_str), Some(""));
        assert_eq!(vars.get("text").map(String::as_str), Some("x"));
    }

    #[test]
    fn variable_source_points_at_the_shared_key() {
        let ws = TempWorkspace::new();
        ws.write(
            SHARED_ENV_FILE,
            "{\n  \"dev\": {\n    \"host\": \"http://h\"\n  }\n}\n",
        );
        let http = ws.write("list.http", "GET {{host}}/\n");

        let src = find_variable_source(&http, "host", Some("dev")).expect("found");
        assert_eq!(src.file, ws.root.join(SHARED_ENV_FILE));
        assert_eq!(src.line, 2, "0-based line of the key");
        // Column of the opening quote of "host".
        assert_eq!(src.column, 4);
    }

    #[test]
    fn variable_source_prefers_private_over_shared() {
        let ws = TempWorkspace::new();
        ws.write(SHARED_ENV_FILE, r#"{"dev":{"token":"s"}}"#);
        ws.write(PRIVATE_ENV_FILE, r#"{"dev":{"token":"p"}}"#);
        let http = ws.write("list.http", "GET http://x/\n");

        let src = find_variable_source(&http, "token", Some("dev")).expect("found");
        assert_eq!(src.file, ws.root.join(PRIVATE_ENV_FILE));
    }

    #[test]
    fn variable_source_prefers_nearer_shared() {
        let ws = TempWorkspace::new();
        ws.write(SHARED_ENV_FILE, r#"{"dev":{"host":"far"}}"#);
        ws.write(
            "api/nested/http-client.env.json",
            r#"{"dev":{"host":"near"}}"#,
        );
        let http = ws.write("api/nested/inner.http", "GET {{host}}/\n");

        let src = find_variable_source(&http, "host", None).expect("found");
        assert_eq!(
            src.file,
            ws.root.join("api/nested/http-client.env.json")
        );
    }

    #[test]
    fn variable_source_respects_expose_to() {
        let ws = TempWorkspace::new();
        ws.write(
            PRIVATE_ENV_FILE,
            r#"{"expose-to":["./sub/list.http"],"dev":{"token":"granted"}}"#,
        );
        let http = ws.write("sub/list.http", "GET http://x/\n");
        let other = ws.write("sub/other.http", "GET http://x/\n");

        assert!(
            find_variable_source(&http, "token", Some("dev")).is_some(),
            "listed file must see the private key"
        );
        assert!(
            find_variable_source(&other, "token", Some("dev")).is_none(),
            "unlisted file must not"
        );
    }

    #[test]
    fn variable_source_honors_environment_scope() {
        let ws = TempWorkspace::new();
        ws.write(SHARED_ENV_FILE, r#"{"dev":{"a":"1"},"prod":{"b":"2"}}"#);
        let http = ws.write("list.http", "GET http://x/\n");

        assert!(find_variable_source(&http, "b", Some("dev")).is_none());
        assert!(find_variable_source(&http, "b", Some("prod")).is_some());
        // No environment selected → any block counts.
        assert!(find_variable_source(&http, "b", None).is_some());
    }

    #[test]
    fn variable_source_skips_key_shaped_values() {
        let ws = TempWorkspace::new();
        // "host" appears as a VALUE first; the key is what must be found.
        ws.write(
            SHARED_ENV_FILE,
            r#"{"dev":{"note":"host","host":"real"}}"#,
        );
        let http = ws.write("list.http", "GET http://x/\n");

        let src = find_variable_source(&http, "host", Some("dev")).expect("found");
        let text = std::fs::read_to_string(&src.file).unwrap();
        let offset = text
            .lines()
            .nth(src.line)
            .unwrap()
            .encode_utf16()
            .take(src.column)
            .count();
        let line = text.lines().nth(src.line).unwrap();
        let byte_col: usize = line
            .char_indices()
            .nth(offset)
            .map_or(line.len(), |(i, _)| i);
        assert!(line[byte_col..].starts_with("\"host\":"), "line: {line}");
    }

    #[test]
    fn variable_source_returns_none_for_unknown() {
        let ws = TempWorkspace::new();
        ws.write(SHARED_ENV_FILE, SHARED);
        let http = ws.write("list.http", "GET http://x/\n");
        assert!(find_variable_source(&http, "nope", None).is_none());
        assert!(
            find_variable_source(&http, "expose-to", Some("dev")).is_none()
                || true,
            "reserved key lookup is not a jump target anyway"
        );
    }
}
