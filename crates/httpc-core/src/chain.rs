//! Request-chain orchestration: run one or all requests, resolve
//! variables from env/session/CLI, apply interceptor hooks, extract
//! values, and write save targets.
//!
//! The public entry points are re-exported from the crate root; the
//! [`ChainState`] and helpers here are the implementation.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use crate::env::{self, Environments};
use crate::error::Result;
use crate::exec::{self, ExecResponse};
use crate::fs_io;
use crate::header_rules;
use crate::parser::{self, HttpFile, HttpRequest};
use crate::resolve;
use crate::session::{self, Session};
use crate::text::json_scalar_to_string;
use crate::vars::VarMap;
use crate::{
    FileAccessPolicy, HttpcError, RunOptions, RunResult, SavedFile, display_chain, intercept,
};

/// A run that stopped early: the fatal error plus whatever the
/// interceptor buffers still held — drained before the engine is
/// dropped so console lines and traces of the failed phase survive.
/// The error is boxed: `HttpcError` is large, and this value crosses
/// every `Result` boundary of the run pipeline on the hot path.
#[derive(Debug)]
pub(crate) struct RunFailure {
    error: Box<HttpcError>,
    pending_logs: Vec<intercept::ScriptLog>,
    pending_traces: Vec<intercept::ScriptTrace>,
}

impl From<HttpcError> for RunFailure {
    fn from(error: HttpcError) -> Self {
        Self {
            error: Box::new(error),
            pending_logs: Vec::new(),
            pending_traces: Vec::new(),
        }
    }
}

/// Package a fatal error with the live interceptor buffers (or plain
/// error conversion when no engine was built yet).
fn drain_failure(
    interceptors: Option<&intercept::InterceptorSet>,
    error: HttpcError,
) -> RunFailure {
    match interceptors {
        Some(set) => RunFailure {
            error: Box::new(error),
            pending_logs: set.take_logs(),
            pending_traces: set.take_traces(),
        },
        None => error.into(),
    }
}

/// Outcome of a run: every result produced plus the first fatal
/// error, if any. A failed run keeps its results-so-far and carries
/// the failed phase's buffered console lines/traces in `pending_*`
/// (they would otherwise die with the dropped engine).
#[derive(Debug, Default)]
pub struct RunReport {
    /// Results completed before the failure (empty for a single
    /// request that failed).
    pub results: Vec<RunResult>,
    /// First fatal error; `None` means the run fully succeeded.
    pub error: Option<HttpcError>,
    /// Buffered `console.*` lines not attached to any result.
    pub pending_logs: Vec<intercept::ScriptLog>,
    /// Buffered trace records not attached to any result.
    pub pending_traces: Vec<intercept::ScriptTrace>,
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
) -> RunReport {
    let path = path.as_ref();
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(source) => {
            return RunReport {
                error: Some(HttpcError::Io {
                    path: path.to_path_buf(),
                    source,
                }),
                ..RunReport::default()
            };
        }
    };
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
) -> RunReport {
    match run_str_fallible(content, path, name, index, options).await {
        Ok(result) => RunReport {
            results: vec![result],
            ..RunReport::default()
        },
        Err(failure) => RunReport {
            results: Vec::new(),
            error: Some(*failure.error),
            pending_logs: failure.pending_logs,
            pending_traces: failure.pending_traces,
        },
    }
}

async fn run_str_fallible(
    content: &str,
    path: &Path,
    name: Option<&str>,
    index: Option<usize>,
    options: &RunOptions,
) -> std::result::Result<RunResult, RunFailure> {
    let file = parser::parse_str_with(content, path, options.file_access.as_ref())?;
    let request = file.select(name, index)?.clone();
    let prepared = PreparedRun::prepare(file, options).await?;
    prepared.execute(&request).await
}

/// Execute every request in the file in order. Variables extracted by
/// `> name = source` rules become available to subsequent requests (both
/// in this run and in later invocations via the session file).
pub async fn run_all(path: impl AsRef<Path>, options: &RunOptions) -> RunReport {
    let path = path.as_ref();
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(source) => {
            return RunReport {
                error: Some(HttpcError::Io {
                    path: path.to_path_buf(),
                    source,
                }),
                ..RunReport::default()
            };
        }
    };
    run_all_str(&content, path, options).await
}

/// Buffer variant of [`run_all`] (see [`run_str`]).
pub async fn run_all_str(content: &str, path: &Path, options: &RunOptions) -> RunReport {
    let mut report = RunReport::default();
    if let Err(failure) = run_all_str_fallible(content, path, options, &mut report).await {
        report.error = Some(*failure.error);
        report.pending_logs = failure.pending_logs;
        report.pending_traces = failure.pending_traces;
    }
    report
}

async fn run_all_str_fallible(
    content: &str,
    path: &Path,
    options: &RunOptions,
    report: &mut RunReport,
) -> std::result::Result<(), RunFailure> {
    let file = parser::parse_str_with(content, path, options.file_access.as_ref())?;
    let prepared = PreparedRun::prepare(file, options).await?;
    for request in &prepared.file.requests {
        report.results.push(prepared.execute(request).await?);
    }
    Ok(())
}

/// Variables visible to editors and other non-CLI consumers: environment
/// files + session values + `$historyFolder`, **without** CLI overrides.
/// Used by [`analyze`](crate::analyze) callers (GUI diagnostics/completions);
/// the CLI layer adds `--var` on top via [`RunOptions::cli_vars`].
pub fn context_vars(http_path: &Path, env_name: Option<&str>) -> Result<(Option<String>, VarMap)> {
    let environments: Environments = env::load_environments(http_path)?;
    let (environment, env_vars) = env::resolve_environment(&environments, env_name)?;
    let session = Session::load(http_path)?;
    let merged = merge_context_vars(env_vars, session.values_ref(&session::env_key(environment)));
    Ok((environment.map(str::to_string), merged))
}

/// Shared merge order: environment < session < `$historyFolder`.
fn merge_context_vars(env_vars: &VarMap, session_vars: Option<&VarMap>) -> VarMap {
    let mut vars = env_vars.clone();
    if let Some(session_vars) = session_vars {
        vars.extend(session_vars.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    vars.insert(
        "$historyFolder".to_string(),
        ".httpc-history".to_string(),
    );
    vars
}

/// Variables for editors/completions when the selected environment does
/// not resolve: the union of every environment's keys plus
/// `$historyFolder`. Keeps an unfinished environment selection from
/// producing a storm of false "undefined variable" warnings.
///
/// Tries [`context_vars`] first (selected environment + session), then
/// degrades to the union of all environments, and finally to just
/// `$historyFolder` when no environment file loads.
pub fn context_vars_union(http_path: &Path, env_name: Option<&str>) -> VarMap {
    if let Ok((_, vars)) = context_vars(http_path, env_name) {
        return vars;
    }
    let mut vars = VarMap::new();
    if let Ok(environments) = env::load_environments(http_path) {
        for env_vars in environments.environments.values() {
            vars.extend(env_vars.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
    }
    vars.insert("$historyFolder".to_string(), ".httpc-history".to_string());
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
        let mut vars = merge_context_vars(&self.env_vars, self.session.values_ref(&self.session_key()));
        vars.extend(options.cli_vars.iter().map(|(k, v)| (k.clone(), v.clone())));
        vars
    }

    fn extract_updates(
        &self,
        request: &HttpRequest,
        response: &ExecResponse,
    ) -> Result<VarMap> {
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
        Ok(updates)
    }
}

/// Extract `> name = source` values, merge them into the on-disk session
/// under its lock, and publish the merged view to the running chain.
fn apply_extracts_and_save(
    chain: &RwLock<ChainState>,
    file: &HttpFile,
    request: &HttpRequest,
    response: &ExecResponse,
) -> Result<()> {
    let (updates, session_key) = {
        let guard = chain
            .read()
            .unwrap_or_else(|poison| poison.into_inner());
        (
            guard.extract_updates(request, response)?,
            guard.session_key(),
        )
    };
    let session = Session::update_and_save(&file.path, &session_key, &updates)?;
    chain
        .write()
        .unwrap_or_else(|poison| poison.into_inner())
        .session = session;
    Ok(())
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

/// One parsed file plus the state every request of the invocation
/// shares: the live variable chain, HTTP clients, directory header
/// rules, and the interceptor engine. Single-request and batch runs
/// differ only in how many times they call [`Self::execute`].
struct PreparedRun<'a> {
    file: HttpFile,
    chain: Arc<RwLock<ChainState>>,
    options: &'a RunOptions,
    clients: exec::ClientPool,
    headers: header_rules::HeaderRules,
    interceptors: Option<intercept::InterceptorSet>,
}

impl<'a> PreparedRun<'a> {
    /// Build the shared state after parsing. Selection stays with the
    /// caller: a single-request run selects before this point, so a bad
    /// selector fails without loading environments or scripts.
    async fn prepare(
        file: HttpFile,
        options: &'a RunOptions,
    ) -> std::result::Result<Self, RunFailure> {
        let path = file.path.clone();
        let chain = Arc::new(RwLock::new(ChainState::load(&path, options)?));
        // One client pool for the whole run (reused by `run_one`).
        let clients = exec::ClientPool::new(&options.exec)?;
        let headers = header_rules::load(&path)?;
        // One interceptor set (one QuickJS runtime) for the whole run.
        let interceptors = intercept::InterceptorSet::prepare(
            &path,
            options,
            vars_provider(&chain, options),
        )
        .await?;
        Ok(Self {
            file,
            chain,
            options,
            clients,
            headers,
            interceptors,
        })
    }

    /// Resolve, intercept, execute, save, extract, and attach the
    /// buffered console lines/traces — the whole per-request pipeline.
    async fn execute(
        &self,
        request: &HttpRequest,
    ) -> std::result::Result<RunResult, RunFailure> {
        let mut result = match run_one(
            &self.file,
            request,
            &self.chain,
            self.options,
            &self.clients,
            &self.headers,
            self.interceptors.as_ref(),
        )
        .await
        {
            Ok(result) => result,
            Err(error) => return Err(self.drain(error)),
        };
        if let Some(interceptors) = &self.interceptors {
            result.logs = interceptors.take_logs();
            result.traces = interceptors.take_traces();
        }
        if !request.extract.is_empty()
            && let Err(error) =
                apply_extracts_and_save(&self.chain, &self.file, request, &result.response)
        {
            // The response ran; keep its console lines/traces with the
            // failure instead of dropping them with `result`.
            return Err(RunFailure {
                error: Box::new(error),
                pending_logs: result.logs,
                pending_traces: result.traces,
            });
        }
        Ok(result)
    }

    /// Package a fatal error with the live interceptor buffers.
    fn drain(&self, error: HttpcError) -> RunFailure {
        drain_failure(self.interceptors.as_ref(), error)
    }
}

async fn run_one(
    file: &HttpFile,
    request: &HttpRequest,
    chain: &RwLock<ChainState>,
    options: &RunOptions,
    clients: &exec::ClientPool,
    header_rules: &header_rules::HeaderRules,
    interceptors: Option<&intercept::InterceptorSet>,
) -> Result<RunResult> {
    // Statement-local read guard: dropped before any `.await` below.
    let vars = chain
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .vars_for(options);
    // Variable substitution, then directory header rules (rules match
    // the final URL/method and their values resolve against the live
    // variables) — the one pipeline every runner shares.
    let mut resolved = resolve::resolve_request(request, &vars, header_rules)?;
    // Interception: after variable substitution (hooks see the exact
    // request that would go out) …
    if let Some(interceptors) = interceptors {
        resolved = interceptors.on_request(resolved).await?;
    }
    let follow = options.exec.follow_redirects && !resolved.flags.no_redirect;
    // One jar per run: `@no-cookie-jar` selects the jar-less client so
    // this request neither reads nor writes cookies.
    let cookies = !resolved.flags.no_cookie_jar;
    let mut response =
        exec::execute_with_client(&resolved, clients.client_for(follow, cookies)).await?;
    // … and after the response arrives, BEFORE `>>` saves and `>`
    // extraction — script-shaped data feeds both.
    if let Some(interceptors) = interceptors {
        response = interceptors.on_response(&resolved, response).await?;
    }
    let saved = save_targets(
        &resolved,
        &file.path,
        &response,
        options.file_access.as_ref(),
    )?;
    // Automatic saving is best-effort: a bad output directory must not
    // discard a successful response. The caller turns this into a
    // warning notification.
    let (auto_saved, auto_save_error) = if options.auto_save {
        match auto_save_body(&file.path, &response, options.auto_save_dir.as_deref()) {
            Ok(saved) => (Some(saved), None),
            Err(error) => (None, Some(display_chain(&error))),
        }
    } else {
        (None, None)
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
        auto_save_error,
        logs: Vec::new(),
        traces: Vec::new(),
    })
}

/// Write `>>` / `>>!` save targets. Relative paths resolve against the
/// `.http` file's directory; `>>` keeps an existing file unless `!` is
/// given.
fn save_targets(
    request: &HttpRequest,
    http_path: &Path,
    response: &ExecResponse,
    file_access: Option<&FileAccessPolicy>,
) -> Result<Vec<SavedFile>> {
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
        // Policy first: even a skipped `>>` (existing file) must not
        // reveal whether an outside path exists.
        if let Some(policy) = file_access
            && !crate::paths::is_within_any(&path, &policy.write_roots)
        {
            return Err(HttpcError::FileAccessDenied {
                action: "write",
                path,
            });
        }
        if path.exists() && !target.force {
            saved.push(SavedFile { path, written: false });
            continue;
        }
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|source| HttpcError::IoWrite {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        fs_io::write_atomic(&path, &response.body).map_err(|source| HttpcError::IoWrite {
            path: path.clone(),
            source,
        })?;
        saved.push(SavedFile { path, written: true });
    }
    Ok(saved)
}

/// Write the response body as `YYYY-MM-DDTHHMMSS.<status>.<ext>` using
/// the local wall clock. `output_dir` selects the target directory
/// (`None` = beside `http_path`; a relative value also resolves beside
/// it); a missing target directory is created. The extension comes from
/// [`extension_for`]; a same-named file (same-second re-runs) is
/// overwritten.
fn auto_save_body(
    http_path: &Path,
    response: &ExecResponse,
    output_dir: Option<&Path>,
) -> Result<SavedFile> {
    let http_dir = http_path.parent().unwrap_or_else(|| Path::new("."));
    // A relative configured directory resolves beside the `.http` file
    // (the GUI resolves settings-relative paths to absolute before this
    // point; this is a defensive fallback).
    let owned;
    let (base, create): (&Path, bool) = match output_dir {
        Some(dir) if dir.is_absolute() => (dir, true),
        Some(dir) if !dir.as_os_str().is_empty() => {
            owned = http_dir.join(dir);
            (&owned, true)
        }
        _ => (http_dir, false),
    };
    if create {
        std::fs::create_dir_all(base).map_err(|source| HttpcError::IoWrite {
            path: base.to_path_buf(),
            source,
        })?;
    }
    let stamp = chrono::Local::now().format("%Y-%m-%dT%H%M%S");
    let ext = extension_for(response.header("Content-Type"));
    let path = base.join(format!("{stamp}.{}.{}", response.status, ext));
    fs_io::write_atomic(&path, &response.body).map_err(|source| HttpcError::IoWrite {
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
pub(crate) fn evaluate_source(source: &str, response: &ExecResponse) -> std::result::Result<String, String> {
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

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "httpc-chain-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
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

        let saved = save_targets(&request, &http_path, &response, None).unwrap();
        assert!(saved[0].written);
        assert!(!saved[1].written, ">> must not overwrite");
        assert!(saved[2].written, ">>! must overwrite");
        let content = std::fs::read_to_string(dir.join("out/a.json")).unwrap();
        assert_eq!(content, "saved-body");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_targets_outside_the_access_policy_are_rejected() {
        let root = temp_dir("save-policy-root");
        let outside = temp_dir("save-policy-outside");
        let http_path = root.join("t.http");
        let target = outside.join("leak.txt");
        let response = response_with("secret", &[]);
        let request = HttpRequest {
            name: None,
            method: "GET".into(),
            url: "http://a/".into(),
            headers: vec![],
            body: None,
            line: 1,
            flags: Default::default(),
            save_targets: vec![SaveTarget {
                path: target.to_string_lossy().into_owned(),
                force: true,
            }],
            extract: vec![],
        };
        let policy = FileAccessPolicy {
            read_roots: vec![root.clone()],
            write_roots: vec![root.clone()],
        };

        match save_targets(&request, &http_path, &response, Some(&policy)) {
            Err(HttpcError::FileAccessDenied { action, .. }) => {
                assert_eq!(action, "write");
            }
            other => panic!("expected a policy error, got {other:?}"),
        }
        assert!(!target.exists(), "nothing may be written outside the roots");

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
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

        let saved = auto_save_body(&http_path, &response, None).unwrap();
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
    fn auto_save_body_creates_configured_output_dir() {
        let dir = std::env::temp_dir().join(format!(
            "httpc-auto-save-dir-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let http_path = dir.join("t.http");
        let output = dir.join("nested").join("out");
        let response = response_with("body", &[("Content-Type", "text/plain")]);

        let saved = auto_save_body(&http_path, &response, Some(&output)).unwrap();
        assert_eq!(saved.path.parent(), Some(output.as_path()));
        assert!(output.is_dir(), "missing output directory is created");
        assert_eq!(std::fs::read_to_string(&saved.path).unwrap(), "body");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_save_body_reports_write_errors() {
        let dir = std::env::temp_dir().join(format!(
            "httpc-auto-save-error-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let http_path = dir.join("t.http");
        // A file where a directory is expected makes create_dir_all fail.
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, "not a directory").unwrap();
        let response = response_with("body", &[("Content-Type", "text/plain")]);

        let error = auto_save_body(&http_path, &response, Some(&blocker)).unwrap_err();
        let text = display_chain(&error);
        assert!(text.contains("failed to write"), "{text}");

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

        let a = auto_save_body(&http_path, &first, None).unwrap();
        let b = auto_save_body(&http_path, &second, None).unwrap();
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
        let updates = chain.extract_updates(&request, &response).unwrap();
        let session =
            Session::update_and_save(&http_path, &chain.session_key(), &updates).unwrap();
        chain.session = session;

        let reloaded = Session::load(&http_path).unwrap();
        assert_eq!(
            reloaded.values("dev").get("token").map(String::as_str),
            Some("t-123")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Minimal loopback server for the cookie-jar test: `/set-token` and
    /// `/set-other` answer with a `Set-Cookie`, every other path echoes
    /// the request's `Cookie` header (empty when there is none).
    struct CookieServer {
        port: u16,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl CookieServer {
        fn spawn() -> Self {
            use std::io::{Read, Write};
            let listener =
                std::net::TcpListener::bind("127.0.0.1:0").expect("bind cookie server");
            let port = listener.local_addr().expect("local addr").port();
            let handle = std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { break };
                    let mut read = Vec::new();
                    let mut buf = [0u8; 8192];
                    loop {
                        match stream.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                read.extend_from_slice(&buf[..n]);
                                if read.windows(4).any(|window| window == b"\r\n\r\n") {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let text = String::from_utf8_lossy(&read);
                    let path = text.split_whitespace().nth(1).unwrap_or("/").to_string();
                    if path == "/__stop" {
                        let _ = stream.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                        break;
                    }
                    let cookie = text
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("cookie")
                                .then(|| value.trim().to_string())
                        })
                        .unwrap_or_default();
                    let (set_cookie, body) = match path.as_str() {
                        "/set-token" => ("Set-Cookie: token=abc; Path=/\r\n", String::new()),
                        "/set-other" => ("Set-Cookie: other=1; Path=/\r\n", String::new()),
                        _ => ("", cookie),
                    };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\n{set_cookie}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                }
            });
            Self {
                port,
                handle: Some(handle),
            }
        }

        fn url(&self, path: &str) -> String {
            format!("http://127.0.0.1:{}{}", self.port, path)
        }
    }

    impl Drop for CookieServer {
        fn drop(&mut self) {
            use std::io::{Read, Write};
            if let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", self.port)) {
                let _ = stream.write_all(b"GET /__stop HTTP/1.1\r\nHost: test\r\n\r\n");
                let mut buf = [0u8; 256];
                let _ = stream.read(&mut buf);
            }
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    #[tokio::test]
    async fn cookie_jar_is_shared_per_run_and_no_cookie_jar_opts_out() {
        let server = CookieServer::spawn();
        let dir = temp_dir("cookies");
        let http_path = dir.join("c.http");
        let content = format!(
            "GET {set}\n\n\
             ###\n\
             # @no-cookie-jar\n\
             GET {echo}\n\n\
             ###\n\
             GET {echo}\n\n\
             ###\n\
             # @no-cookie-jar\n\
             GET {other}\n\n\
             ###\n\
             GET {echo}\n",
            set = server.url("/set-token"),
            echo = server.url("/echo"),
            other = server.url("/set-other"),
        );
        let options = RunOptions {
            exec: exec::ExecOptions {
                proxy: exec::ProxySetting::Direct,
                ..Default::default()
            },
            ..Default::default()
        };

        let report = run_all_str(&content, &http_path, &options).await;
        assert!(report.error.is_none(), "{:?}", report.error);
        assert_eq!(report.results.len(), 5);
        assert_eq!(
            report.results[1].response.body_text(),
            "",
            "@no-cookie-jar reads none of the stored cookies"
        );
        assert!(
            report.results[2].response.body_text().contains("token=abc"),
            "a normal request reads the run's jar"
        );
        let last = report.results[4].response.body_text();
        assert!(
            last.contains("token=abc"),
            "later requests still see the jar: {last}"
        );
        assert!(
            !last.contains("other=1"),
            "@no-cookie-jar wrote nothing to the jar: {last}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
