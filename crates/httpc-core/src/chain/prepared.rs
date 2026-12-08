use std::sync::{Arc, Mutex, RwLock};

use serde_json::Value as JsonValue;

use crate::error::Result;
use crate::exec;
use crate::header_rules;
use crate::intercept;
use crate::parser::{HttpFile, HttpRequest, ScriptSource};
use crate::vars::VarMap;
use crate::{HttpcError, RunOptions, RunResult, ScriptGlobals};

use super::{ChainState, RunFailure, apply_extracts, drain_failure, run_one, vars_provider};

/// One parsed file plus the state every request of the invocation
/// shares: the live variable chain, HTTP clients, directory header
/// rules, and the interceptor engine. Single-request and batch runs
/// differ only in how many times they call [`Self::execute`].
pub(crate) struct PreparedRun<'a> {
    pub(crate) file: HttpFile,
    pub(crate) chain: Arc<RwLock<ChainState>>,
    pub(crate) options: &'a RunOptions,
    pub(crate) clients: exec::ClientPool,
    pub(crate) headers: header_rules::HeaderRules,
    pub(crate) interceptors: Option<intercept::InterceptorSet>,
    pub(crate) script_globals: Arc<RwLock<ScriptGlobals>>,
    pub(crate) iteration: Option<Iteration>,
    /// Extractions accumulated across this invocation, persisted once by
    /// [`Self::flush_session`].
    pending_extracts: Mutex<VarMap>,
}

/// One collection iteration: the variable name and its array values.
pub(crate) struct Iteration {
    pub(crate) variable: String,
    pub(crate) values: Vec<String>,
}

/// Borrowed iteration state for one executed request.
pub(crate) struct IterationRun<'a> {
    pub(crate) variable: &'a str,
    pub(crate) index: usize,
    pub(crate) value: &'a str,
    pub(crate) values: &'a [String],
}

/// Variables and iteration data shared by both handler payloads.
pub(crate) struct ScriptPayloadData<'a> {
    pub(crate) environment: &'a VarMap,
    pub(crate) globals: &'a ScriptGlobals,
    pub(crate) request_vars: &'a VarMap,
    pub(crate) iteration: Option<&'a IterationRun<'a>>,
    pub(crate) stream_id: Option<u64>,
}

fn parse_iteration_values(variable: &str, raw: &str) -> Result<Vec<String>> {
    let value: JsonValue = serde_json::from_str(raw)
        .map_err(|_| HttpcError::InvalidIteration(variable.to_string()))?;
    let array = value
        .as_array()
        .ok_or_else(|| HttpcError::InvalidIteration(variable.to_string()))?;
    Ok(array
        .iter()
        .map(|item| match item {
            JsonValue::String(text) => text.clone(),
            other => serde_json::to_string(other).unwrap_or_default(),
        })
        .collect())
}

impl<'a> PreparedRun<'a> {
    /// Build the shared state after parsing. Selection stays with the
    /// caller: a single-request run selects before this point, so a bad
    /// selector fails without loading environments or scripts.
    pub(crate) async fn prepare(
        file: HttpFile,
        options: &'a RunOptions,
    ) -> std::result::Result<Self, RunFailure> {
        let path = file.path.clone();
        // Environment/session discovery, header-rule loading, and
        // iteration parsing all touch the filesystem synchronously; keep
        // them off the async worker.
        let load_path = path.clone();
        let load_options = options.clone();
        let file_vars = file.file_variables.clone();
        let iteration_variable = options.iteration_variable.clone();
        let (state, iteration, headers) = tokio::task::spawn_blocking(
            move || -> Result<(ChainState, Option<Iteration>, header_rules::HeaderRules)> {
                let mut state = ChainState::load(&load_path, &load_options)?;
                state.file_vars = file_vars.iter().cloned().collect();
                let iteration = match iteration_variable.as_deref() {
                    Some(variable) => {
                        let raw = state
                            .vars_for_with_globals(&load_options, &VarMap::new())
                            .get(variable)
                            .cloned()
                            .ok_or_else(|| HttpcError::InvalidIteration(variable.to_string()))?;
                        let values = parse_iteration_values(variable, &raw)?;
                        Some(Iteration {
                            variable: variable.to_string(),
                            values,
                        })
                    }
                    None => None,
                };
                let headers = header_rules::load_without_positions(&load_path)?;
                Ok((state, iteration, headers))
            },
        )
        .await
        .map_err(|error| HttpcError::Io {
            path: path.clone(),
            source: std::io::Error::other(error),
        })??;
        let chain = Arc::new(RwLock::new(state));
        // One client pool for the whole run (reused by `run_one`).
        let clients = exec::ClientPool::new(&options.exec)?;
        // First inline script line: the engine needs it only for the
        // fail-closed error when scripts are disabled.
        let first_script_line = file
            .common_script
            .iter()
            .chain(file.requests.iter().flat_map(|request| {
                request
                    .pre_scripts
                    .iter()
                    .chain(request.response_scripts.iter())
            }))
            .map(|script| match script {
                ScriptSource::Inline { line, .. } | ScriptSource::File { line, .. } => *line,
            })
            .min(); // Process-scoped globals: the GUI injects its app-level store;
        // one-shot runs and tests get a fresh, isolated one.
        let script_globals = options
            .script_globals
            .clone()
            .unwrap_or_else(|| Arc::new(RwLock::new(ScriptGlobals::default())));
        // One interceptor set (one QuickJS runtime) for the whole run.
        let interceptors = intercept::InterceptorSet::prepare_for_run(
            &path,
            options,
            vars_provider(&chain, options, &script_globals),
            first_script_line,
        )
        .await?;
        Ok(Self {
            file,
            chain,
            options,
            clients,
            headers,
            interceptors,
            script_globals,
            iteration,
            pending_extracts: Mutex::new(VarMap::new()),
        })
    }

    /// Resolve, intercept, execute, save, extract, and attach the
    /// buffered console lines/traces — the whole per-request pipeline.
    pub(crate) async fn execute(
        &self,
        request: &HttpRequest,
    ) -> std::result::Result<RunResult, RunFailure> {
        self.execute_iteration(request, None).await
    }

    pub(crate) async fn execute_iteration(
        &self,
        request: &HttpRequest,
        iteration: Option<IterationRun<'_>>,
    ) -> std::result::Result<RunResult, RunFailure> {
        let mut result = match run_one(self, request, iteration).await {
            Ok(result) => result,
            Err(error) => return Err(self.drain(error)),
        };
        if let Some(interceptors) = &self.interceptors {
            result.logs = interceptors.take_logs();
            result.traces = interceptors.take_traces();
        }
        if !request.extract.is_empty() {
            match apply_extracts(&self.chain, request, &result.response) {
                Ok(updates) => self
                    .pending_extracts
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .extend(updates),
                Err(error) => {
                    // The response ran; keep its console lines/traces with the
                    // failure instead of dropping them with `result`.
                    return Err(RunFailure {
                        error: Box::new(error),
                        pending_logs: result.logs,
                        pending_traces: result.traces,
                    });
                }
            }
        }
        Ok(result)
    }

    /// Persist every extraction this invocation accumulated in one
    /// session write. Call after the last request (or before returning a
    /// failure) — values are already visible in memory either way.
    pub(crate) fn flush_session(&self) -> std::result::Result<(), RunFailure> {
        let updates = std::mem::take(
            &mut *self
                .pending_extracts
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()),
        );
        super::flush_session(&self.chain, &self.file, updates).map_err(|error| self.drain(error))
    }

    /// Package a fatal error with the live interceptor buffers.
    pub(crate) fn drain(&self, error: HttpcError) -> RunFailure {
        drain_failure(self.interceptors.as_ref(), error)
    }
}
