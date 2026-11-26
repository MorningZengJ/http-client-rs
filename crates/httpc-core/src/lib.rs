//! httpc-core: parse and execute IDEA-style `.http` request files.
//!
//! The crate is organized as small, independently usable pieces so a CLI,
//! GUI, or editor integration can share the same pipeline:
//!
//! 1. [`parser`] — turn `.http` text into [`parser::HttpRequest`]s.
//! 2. [`env`] — load `http-client.env.json` / `http-client.private.env.json`
//!    with directory-scoped private isolation.
//! 3. [`session`] — persist variables extracted by `> name = source`
//!    rules across runs (request chaining).
//! 4. [`vars`] — resolve `{{variable}}` placeholders.
//! 5. [`exec`] — send the request with reqwest.
//!
//! [`run_file`] executes one request; [`run_all`] executes every request
//! in a file sequentially, letting extracted variables flow forward.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use crate::env::Environments;
use crate::error::Result;
use crate::exec::{ExecOptions, ExecResponse};
use crate::parser::{HttpFile, HttpRequest};
use crate::session::Session;
use crate::vars::VarMap;

pub mod analyze;
pub mod env;
pub mod error;
pub mod exec;
pub mod faker;
pub mod intercept;
pub mod navigate;
pub mod parser;
pub mod session;
pub mod vars;

pub use error::{HttpcError, display_chain};

/// High-level options for [`run_file`] / [`run_all`].
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    /// Environment name; auto-selected when the file set has exactly one.
    pub env_name: Option<String>,
    /// CLI-level variable overrides (highest precedence).
    pub cli_vars: VarMap,
    /// Transport options.
    pub exec: ExecOptions,
    /// Whether directory interceptors (`*.interceptor.js|ts`) run.
    /// Defaults to [`intercept::InterceptorMode::Enabled`].
    pub interceptors: intercept::InterceptorMode,
    /// Disk cache root for interceptor online modules and TS output;
    /// `None` keeps any caching in-memory only (CLI one-shots).
    pub script_cache_dir: Option<PathBuf>,
    /// Auto-save every response body beside the `.http` file as
    /// `YYYY-MM-DDTHHMMSS.<status>.<ext>` (local wall clock) after a
    /// successful run. GUI-only; the CLI keeps `>>` as its only save
    /// channel (default `false`).
    pub auto_save: bool,
}

/// A file written by a `>>` directive.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SavedFile {
    pub path: PathBuf,
    /// `false` when an existing file was kept because `>>` was used
    /// without `!`.
    pub written: bool,
}

/// Result of running one request.
#[derive(Debug, serde::Serialize)]
pub struct RunResult {
    /// Environment that was selected, if any.
    pub selected_environment: Option<String>,
    /// The request after variable substitution.
    pub request: HttpRequest,
    /// The HTTP response.
    pub response: ExecResponse,
    /// Files written by `>>` / `>>!` directives.
    pub saved: Vec<SavedFile>,
    /// Body written by [`RunOptions::auto_save`] this run; `None` when
    /// auto-save is off (CLI) or the option is disabled.
    pub auto_saved: Option<SavedFile>,
    /// `console.*` lines emitted by interceptors for this request
    /// (the prepare/`order` phase lands on the first result).
    pub logs: Vec<intercept::ScriptLog>,
}

/// Parse `path`, select a request, resolve variables, execute it, store
/// extracted variables, and write `>>` save targets.
///
/// Selection: `name` wins over `index`; both `None` picks the first
/// request in the file.
///
/// Variable precedence (lowest → highest): shared env files, private env
/// files, session values from earlier runs, `options.cli_vars`.
pub async fn run_file(
    path: impl AsRef<Path>,
    name: Option<&str>,
    index: Option<usize>,
    options: &RunOptions,
) -> Result<RunResult> {
    let path = path.as_ref();
    let content = std::fs::read_to_string(path).map_err(|source| HttpcError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    run_str(&content, path, name, index, options).await
}

/// Like [`run_file`], but executes an in-memory buffer — the path is
/// still used for `.http`-relative context (file references, environment
/// and session discovery). This is what editors call for unsaved
/// changes.
pub async fn run_str(
    content: &str,
    path: &Path,
    name: Option<&str>,
    index: Option<usize>,
    options: &RunOptions,
) -> Result<RunResult> {
    let file = parser::parse_str(content, path)?;
    let request = file.select(name, index)?.clone();
    let chain = Arc::new(RwLock::new(ChainState::load(&file.path, options)?));
    let interceptors =
        intercept::InterceptorSet::prepare(&file.path, options, vars_provider(&chain, options))
            .await?;
    let mut result = run_one(&file, &request, &chain, options, interceptors.as_ref()).await?;
    if let Some(interceptors) = interceptors {
        result.logs = interceptors.take_logs();
    }
    if !request.extract.is_empty() {
        let mut guard = chain.write().unwrap_or_else(|poison| poison.into_inner());
        guard.apply_extracts(&request, &result.response)?;
        guard.session.save(&file.path)?;
    }
    Ok(result)
}

/// Execute every request in the file in order. Variables extracted by
/// `> name = source` rules become available to subsequent requests (both
/// in this run and in later invocations via the session file).
pub async fn run_all(path: impl AsRef<Path>, options: &RunOptions) -> Result<Vec<RunResult>> {
    let path = path.as_ref();
    let content = std::fs::read_to_string(path).map_err(|source| HttpcError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    run_all_str(&content, path, options).await
}

/// Buffer variant of [`run_all`] (see [`run_str`]).
pub async fn run_all_str(content: &str, path: &Path, options: &RunOptions) -> Result<Vec<RunResult>> {
    let file = parser::parse_str(content, path)?;
    let chain = Arc::new(RwLock::new(ChainState::load(&file.path, options)?));
    // One interceptor set (one QuickJS runtime) for the whole chain.
    let interceptors =
        intercept::InterceptorSet::prepare(&file.path, options, vars_provider(&chain, options))
            .await?;
    let mut results = Vec::with_capacity(file.requests.len());
    for request in &file.requests {
        let mut result = run_one(&file, request, &chain, options, interceptors.as_ref()).await?;
        if let Some(interceptors) = &interceptors {
            result.logs = interceptors.take_logs();
        }
        if !request.extract.is_empty() {
            let mut guard = chain.write().unwrap_or_else(|poison| poison.into_inner());
            guard.apply_extracts(request, &result.response)?;
            guard.session.save(&file.path)?;
        }
        results.push(result);
    }
    Ok(results)
}

/// Variables visible to editors and other non-CLI consumers: environment
/// files + session values + `$historyFolder`, **without** CLI overrides.
/// Used by [`analyze`] callers (GUI diagnostics/completions); the CLI
/// layer adds `--var` on top via [`RunOptions::cli_vars`].
pub fn context_vars(http_path: &Path, env_name: Option<&str>) -> Result<(Option<String>, VarMap)> {
    let environments: Environments = env::load_environments(http_path)?;
    let (environment, env_vars) = env::resolve_environment(&environments, env_name)?;
    let session = Session::load(http_path)?;
    let merged = merge_context_vars(env_vars, &session.values(&session::env_key(environment)));
    Ok((environment.map(str::to_string), merged))
}

/// Shared merge order: environment < session < `$historyFolder`.
fn merge_context_vars(env_vars: &VarMap, session_vars: &VarMap) -> VarMap {
    let mut vars = env_vars.clone();
    vars.extend(session_vars.iter().map(|(k, v)| (k.clone(), v.clone())));
    vars.insert(
        "$historyFolder".to_string(),
        ".httpc-history".to_string(),
    );
    vars
}

/// Environment + session state shared across the requests of one
/// invocation.
struct ChainState {
    environment: Option<String>,
    env_vars: VarMap,
    session: Session,
}

impl ChainState {
    fn load(http_path: &Path, options: &RunOptions) -> Result<Self> {
        let environments: Environments = env::load_environments(http_path)?;
        let (environment, env_vars) =
            env::resolve_environment(&environments, options.env_name.as_deref())?;
        let session = Session::load(http_path)?;
        Ok(Self {
            environment: environment.map(str::to_string),
            env_vars: env_vars.clone(),
            session,
        })
    }

    fn session_key(&self) -> String {
        session::env_key(self.environment.as_deref())
    }

    /// Variables for one request: env files < session < CLI, plus the
    /// `$historyFolder` built-in (relative to the `.http` file).
    fn vars_for(&self, options: &RunOptions) -> VarMap {
        let mut vars = merge_context_vars(&self.env_vars, &self.session.values(&self.session_key()));
        vars.extend(options.cli_vars.iter().map(|(k, v)| (k.clone(), v.clone())));
        vars
    }

    fn apply_extracts(&mut self, request: &HttpRequest, response: &ExecResponse) -> Result<()> {
        let mut updates = VarMap::new();
        for rule in &request.extract {
            let value = evaluate_source(&rule.source, response).map_err(|reason| {
                HttpcError::Extract {
                    var: rule.name.clone(),
                    from: rule.source.clone(),
                    reason,
                }
            })?;
            updates.insert(rule.name.clone(), value);
        }
        self.session.update(&self.session_key(), &updates);
        Ok(())
    }
}

/// Live variable view handed to the interceptor engine. Invoked on
/// every `runRequest` call, so variables extracted mid-`run_all` are
/// visible to later hooks. The read guard is taken and released
/// inside the closure — never held across an `.await` (std `RwLock`
/// read locks are not recursively acquirable on Windows).
fn vars_provider(
    chain: &Arc<RwLock<ChainState>>,
    options: &RunOptions,
) -> intercept::VarsProvider {
    let chain = Arc::clone(chain);
    let options = options.clone();
    Arc::new(move || {
        chain
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .vars_for(&options)
    })
}

async fn run_one(
    file: &HttpFile,
    request: &HttpRequest,
    chain: &RwLock<ChainState>,
    options: &RunOptions,
    interceptors: Option<&intercept::InterceptorSet>,
) -> Result<RunResult> {
    // Statement-local read guard: dropped before any `.await` below.
    let vars = chain
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .vars_for(options);
    let mut resolved = vars::substitute_request(request, &vars)?;
    // Interception: after variable substitution (hooks see the exact
    // request that would go out) …
    if let Some(interceptors) = interceptors {
        resolved = interceptors.on_request(resolved).await?;
    }
    let mut response = exec::execute(&resolved, &options.exec).await?;
    // … and after the response arrives, BEFORE `>>` saves and `>`
    // extraction — script-shaped data feeds both.
    if let Some(interceptors) = interceptors {
        response = interceptors.on_response(&resolved, response).await?;
    }
    let saved = save_targets(&resolved, &file.path, &response)?;
    let auto_saved = if options.auto_save {
        Some(auto_save_body(&file.path, &response)?)
    } else {
        None
    };
    // Statement-local read guard again (see above).
    let selected_environment = chain
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .environment
        .clone();
    Ok(RunResult {
        selected_environment,
        request: resolved,
        response,
        saved,
        auto_saved,
        logs: Vec::new(),
    })
}

/// Write `>>` / `>>!` save targets. Relative paths resolve against the
/// `.http` file's directory; `>>` keeps an existing file unless `!` is
/// given.
fn save_targets(request: &HttpRequest, http_path: &Path, response: &ExecResponse) -> Result<Vec<SavedFile>> {
    if request.save_targets.is_empty() {
        return Ok(Vec::new());
    }
    let base = http_path.parent().unwrap_or_else(|| Path::new("."));
    let mut saved = Vec::with_capacity(request.save_targets.len());
    for target in &request.save_targets {
        let mut path = PathBuf::from(&target.path);
        if path.is_relative() {
            path = base.join(path);
        }
        if path.exists() && !target.force {
            saved.push(SavedFile { path, written: false });
            continue;
        }
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|source| HttpcError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        std::fs::write(&path, &response.body).map_err(|source| HttpcError::Io {
            path: path.clone(),
            source,
        })?;
        saved.push(SavedFile { path, written: true });
    }
    Ok(saved)
}

/// Write the response body beside `http_path` as
/// `YYYY-MM-DDTHHMMSS.<status>.<ext>` using the local wall clock. The
/// extension comes from [`extension_for`]; a same-named file (same-second
/// re-runs) is overwritten.
fn auto_save_body(http_path: &Path, response: &ExecResponse) -> Result<SavedFile> {
    let base = http_path.parent().unwrap_or_else(|| Path::new("."));
    let stamp = chrono::Local::now().format("%Y-%m-%dT%H%M%S");
    let ext = extension_for(response.header("Content-Type"));
    let path = base.join(format!("{stamp}.{}.{}", response.status, ext));
    std::fs::write(&path, &response.body).map_err(|source| HttpcError::Io {
        path: path.clone(),
        source,
    })?;
    Ok(SavedFile { path, written: true })
}

/// Extension for an auto-saved body from a `Content-Type` value:
/// json / html / xml / txt. Parameters and case are ignored.
fn extension_for(content_type: Option<&str>) -> &'static str {
    let Some(raw) = content_type else {
        return "txt";
    };
    let mime = raw.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if mime == "application/json" || mime.ends_with("+json") {
        "json"
    } else if mime == "text/html" || mime == "application/xhtml+xml" {
        "html"
    } else if mime == "application/xml" || mime == "text/xml" || mime.ends_with("+xml") {
        "xml"
    } else {
        "txt"
    }
}

/// Evaluate an extraction source against a response. The error string is
/// shown to the user as the failure reason.
fn evaluate_source(source: &str, response: &ExecResponse) -> std::result::Result<String, String> {
    if source == "body" {
        return Ok(response.body_text());
    }
    if let Some(header_name) = source.strip_prefix("header.") {
        return response
            .header(header_name)
            .map(str::to_string)
            .ok_or_else(|| format!("response has no header {header_name:?}"));
    }
    if let Some(json_path) = source.strip_prefix("json.") {
        let root: serde_json::Value = serde_json::from_slice(&response.body)
            .map_err(|err| format!("response body is not JSON: {err}"))?;
        let mut current = &root;
        for segment in json_path.split('.') {
            current = if let Some(object) = current.as_object() {
                object
                    .get(segment)
                    .ok_or_else(|| format!("JSON has no field {segment:?}"))?
            } else if let Some(array) = current.as_array() {
                let index: usize = segment
                    .parse()
                    .map_err(|_| format!("{segment:?} is not an array index"))?;
                array
                    .get(index)
                    .ok_or_else(|| format!("array index {index} out of bounds"))?
            } else {
                return Err(format!("cannot descend into {segment:?} of a JSON scalar"));
            };
        }
        return Ok(json_scalar_to_string(current));
    }
    Err("source must be `body`, `header.<name>`, or `json.<path>`".to_string())
}

/// Stringify an extracted JSON value: strings as-is, null as an empty
/// string, everything else as compact JSON.
fn json_scalar_to_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{ExtractRule, SaveTarget};

    fn response_with(body: &str, headers: &[(&str, &str)]) -> ExecResponse {
        ExecResponse {
            status: 200,
            reason: "OK".into(),
            url: "http://a/".into(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            body: body.as_bytes().to_vec(),
            elapsed: std::time::Duration::from_millis(1),
        }
    }

    #[test]
    fn evaluate_json_header_and_body_sources() {
        let response = response_with(
            r#"{"data":{"token":"abc","items":[{"id":7}]}}"#,
            &[("X-Request-Id", "r-1")],
        );
        assert_eq!(
            evaluate_source("json.data.token", &response).unwrap(),
            "abc"
        );
        assert_eq!(
            evaluate_source("json.data.items.0.id", &response).unwrap(),
            "7"
        );
        assert_eq!(
            evaluate_source("header.X-Request-Id", &response).unwrap(),
            "r-1"
        );
        assert!(evaluate_source("body", &response).unwrap().contains("token"));
    }

    #[test]
    fn evaluate_source_errors_are_specific() {
        let response = response_with("not-json", &[]);
        assert!(evaluate_source("json.a", &response)
            .unwrap_err()
            .contains("not JSON"));
        let json = response_with("{}", &[]);
        assert!(evaluate_source("json.missing", &json)
            .unwrap_err()
            .contains("no field"));
        assert!(evaluate_source("header.X-Nope", &json)
            .unwrap_err()
            .contains("no header"));
        assert!(evaluate_source("cookie.x", &json)
            .unwrap_err()
            .contains("must be"));
    }

    #[test]
    fn json_scalars_stringify_predictably() {
        assert_eq!(json_scalar_to_string(&serde_json::json!("x")), "x");
        assert_eq!(json_scalar_to_string(&serde_json::json!(5)), "5");
        assert_eq!(json_scalar_to_string(&serde_json::json!(true)), "true");
        assert_eq!(json_scalar_to_string(&serde_json::json!(null)), "");
        assert_eq!(
            json_scalar_to_string(&serde_json::json!({"a":1})),
            r#"{"a":1}"#
        );
    }

    #[test]
    fn vars_provider_reads_live_chain_state() {
        let chain = Arc::new(RwLock::new(ChainState {
            environment: None,
            env_vars: VarMap::from([("a".to_string(), "1".to_string())]),
            session: Session::default(),
        }));
        let options = RunOptions::default();
        let provider = vars_provider(&chain, &options);
        assert_eq!(provider().get("a").map(String::as_str), Some("1"));

        // Writes between hook calls (e.g. `run_all` extracts) are
        // visible to the next provider invocation — no stale snapshot.
        chain
            .write()
            .unwrap()
            .env_vars
            .insert("b".to_string(), "2".to_string());
        let vars = provider();
        assert_eq!(vars.get("b").map(String::as_str), Some("2"));
        assert_eq!(vars.get("a").map(String::as_str), Some("1"));
    }

    #[test]
    fn chain_variable_precedence() {
        let mut session = Session::default();
        session.update(
            "",
            &VarMap::from([
                ("from-session".to_string(), "s".to_string()),
                ("shadowed".to_string(), "session".to_string()),
            ]),
        );
        let chain = ChainState {
            environment: None,
            env_vars: VarMap::from([
                ("from-env".to_string(), "e".to_string()),
                ("shadowed".to_string(), "env".to_string()),
            ]),
            session,
        };
        let options = RunOptions {
            cli_vars: VarMap::from([("shadowed".to_string(), "cli".to_string())]),
            ..Default::default()
        };
        let vars = chain.vars_for(&options);
        assert_eq!(vars.get("from-env").map(String::as_str), Some("e"));
        assert_eq!(vars.get("from-session").map(String::as_str), Some("s"));
        assert_eq!(vars.get("shadowed").map(String::as_str), Some("cli"));
        assert_eq!(
            vars.get("$historyFolder").map(String::as_str),
            Some(".httpc-history")
        );
        // CLI can override even $historyFolder.
        let options = RunOptions {
            cli_vars: VarMap::from([("$historyFolder".to_string(), "h".to_string())]),
            ..Default::default()
        };
        assert_eq!(
            chain.vars_for(&options)
                .get("$historyFolder")
                .map(String::as_str),
            Some("h")
        );
    }

    #[test]
    fn save_targets_write_and_skip() {
        let dir = std::env::temp_dir().join(format!(
            "httpc-save-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let http_path = dir.join("t.http");
        let response = response_with("saved-body", &[]);

        let request = HttpRequest {
            name: None,
            method: "GET".into(),
            url: "http://a/".into(),
            headers: vec![],
            body: None,
            line: 1,
            flags: Default::default(),
            save_targets: vec![
                SaveTarget { path: "out/a.json".into(), force: false },
                SaveTarget { path: "out/a.json".into(), force: false }, // exists now
                SaveTarget { path: "out/a.json".into(), force: true },  // overwrite
            ],
            extract: vec![],
        };

        let saved = save_targets(&request, &http_path, &response).unwrap();
        assert!(saved[0].written);
        assert!(!saved[1].written, ">> must not overwrite");
        assert!(saved[2].written, ">>! must overwrite");
        let content = std::fs::read_to_string(dir.join("out/a.json")).unwrap();
        assert_eq!(content, "saved-body");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `YYYY-MM-DDTHHMMSS.<status>.<ext>` with digits only before the
    /// status segment (local wall clock, e.g. `2026-11-25T170253.200.json`).
    fn assert_auto_name(name: &str, status: &str, ext: &str) {
        let stem = name.strip_suffix(ext).unwrap_or_else(|| panic!("ext: {name}"));
        let (stamp, got_status) = stem
            .rsplit_once('.')
            .unwrap_or_else(|| panic!("status dot: {name}"));
        assert_eq!(got_status, status, "status in {name}");
        assert_eq!(stamp.len(), 17, "timestamp shape: {name}");
        let bytes = stamp.as_bytes();
        assert!(
            bytes[..4].iter().all(u8::is_ascii_digit)
                && bytes[4] == b'-'
                && bytes[5..7].iter().all(u8::is_ascii_digit)
                && bytes[7] == b'-'
                && bytes[8..10].iter().all(u8::is_ascii_digit)
                && bytes[10] == b'T'
                && bytes[11..].iter().all(u8::is_ascii_digit),
            "timestamp shape: {name}"
        );
    }

    #[test]
    fn auto_save_body_writes_local_timestamped_file() {
        let dir = std::env::temp_dir().join(format!(
            "httpc-auto-save-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let http_path = dir.join("t.http");
        let response = response_with(
            r#"{"ok":true}"#,
            &[("Content-Type", "application/json; charset=utf-8")],
        );

        let saved = auto_save_body(&http_path, &response).unwrap();
        assert!(saved.written);
        assert_eq!(saved.path.parent(), Some(dir.as_path()));
        assert_auto_name(
            &saved.path.file_name().unwrap().to_string_lossy(),
            "200",
            ".json",
        );
        assert_eq!(std::fs::read(&saved.path).unwrap(), response.body);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extension_for_maps_content_types() {
        for (value, want) in [
            (Some("application/json"), "json"),
            (Some("Application/JSON"), "json"),
            (Some("application/json; charset=utf-8"), "json"),
            (Some("application/problem+json"), "json"),
            (Some("text/html; charset=utf-8"), "html"),
            (Some("application/xhtml+xml"), "html"),
            (Some("application/xml"), "xml"),
            (Some("text/xml"), "xml"),
            (Some("application/atom+xml"), "xml"),
            (Some("image/png"), "txt"),
            (Some("text/plain"), "txt"),
            (None, "txt"),
        ] {
            assert_eq!(extension_for(value), want, "{value:?}");
        }
    }

    #[test]
    fn auto_save_body_overwrites_same_second() {
        let dir = std::env::temp_dir().join(format!(
            "httpc-auto-overwrite-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let http_path = dir.join("t.http");
        let first = response_with("first", &[("Content-Type", "application/json")]);
        let second = response_with("second", &[("Content-Type", "application/json")]);

        let a = auto_save_body(&http_path, &first).unwrap();
        let b = auto_save_body(&http_path, &second).unwrap();
        // Same-second runs collide on one path and overwrite; only a wall
        // clock tick between the calls yields two files.
        assert_eq!(std::fs::read_to_string(&b.path).unwrap(), "second");
        if a.path == b.path {
            assert_eq!(std::fs::read_to_string(&a.path).unwrap(), "second");
        } else {
            assert_eq!(std::fs::read_to_string(&a.path).unwrap(), "first");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_rules_flow_into_session() {
        let dir = std::env::temp_dir().join(format!(
            "httpc-chain-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let http_path = dir.join("t.http");

        let mut chain = ChainState {
            environment: Some("dev".into()),
            env_vars: VarMap::new(),
            session: Session::default(),
        };
        let request = HttpRequest {
            name: None,
            method: "GET".into(),
            url: "http://a/".into(),
            headers: vec![],
            body: None,
            line: 1,
            flags: Default::default(),
            save_targets: vec![],
            extract: vec![ExtractRule {
                name: "token".into(),
                source: "json.data.token".into(),
            }],
        };
        let response = response_with(r#"{"data":{"token":"t-123"}}"#, &[]);
        chain.apply_extracts(&request, &response).unwrap();
        chain.session.save(&http_path).unwrap();

        let reloaded = Session::load(&http_path).unwrap();
        assert_eq!(
            reloaded.values("dev").get("token").map(String::as_str),
            Some("t-123")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
