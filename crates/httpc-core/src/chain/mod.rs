//! Request-chain orchestration: run one or all requests, resolve
//! variables from env/session/CLI, apply interceptor hooks, extract
//! values, and write save targets.
//!
//! The public entry points are re-exported from the crate root; the
//! [`ChainState`] and helpers here are the implementation.

use std::path::Path;

use crate::env::{self, Environments};
use crate::error::Result;
use crate::parser;
use crate::session::{self, Session};
use crate::vars::VarMap;
use crate::{HttpcError, RunOptions, RunResult, intercept};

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
    let content = match tokio::fs::read_to_string(path).await {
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
    let result = prepared.execute(&request).await?;
    prepared.flush_session()?;
    Ok(result)
}

/// Execute every request in the file in order. Variables extracted by
/// `> name = source` rules become available to subsequent requests (both
/// in this run and in later invocations via the session file).
pub async fn run_all(path: impl AsRef<Path>, options: &RunOptions) -> RunReport {
    let path = path.as_ref();
    let content = match tokio::fs::read_to_string(path).await {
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
    let outcome: std::result::Result<(), RunFailure> = async {
        for request in &prepared.file.requests {
            match &prepared.iteration {
                Some(iteration) => {
                    for (index, value) in iteration.values.iter().enumerate() {
                        report.results.push(
                            prepared
                                .execute_iteration(
                                    request,
                                    Some(IterationRun {
                                        variable: &iteration.variable,
                                        index,
                                        value,
                                        values: &iteration.values,
                                    }),
                                )
                                .await?,
                        );
                    }
                }
                None => report.results.push(prepared.execute(request).await?),
            }
        }
        Ok(())
    }
    .await;
    // Persist accumulated extractions once, even when a request failed
    // mid-run; the successful extractions before the failure still count.
    let flushed = prepared.flush_session();
    outcome.and(flushed)
}

/// Variables visible to editors and other non-CLI consumers: environment
/// files + session values + `$historyFolder`, **without** CLI overrides.
/// Used by [`facade::editor`](crate::facade::editor) callers (GUI diagnostics/completions);
/// the CLI layer adds `--var` on top via [`RunOptions::cli_vars`].
pub fn context_vars(http_path: &Path, env_name: Option<&str>) -> Result<(Option<String>, VarMap)> {
    let environments: Environments = env::load_environments(http_path)?;
    let (environment, env_vars) = env::resolve_environment(&environments, env_name)?;
    let session = Session::load(http_path)?;
    let merged = crate::context::merge_context_vars(
        env_vars,
        session.values_ref(&session::env_key(environment)),
    );
    Ok((environment.map(str::to_string), merged))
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
    crate::context::context_snapshot(http_path, env_name).vars
}

mod execute;
mod extract;
mod payload;
mod prepared;
mod save;
mod state;

pub(crate) use execute::run_one;
pub(crate) use extract::*;
pub(crate) use payload::*;
pub(crate) use prepared::*;
pub(crate) use save::*;
pub(crate) use state::*;

#[cfg(test)]
mod tests;
