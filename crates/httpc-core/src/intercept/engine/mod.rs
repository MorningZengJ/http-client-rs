//! QuickJS runtime mechanics for one `run_*` call.
//!
//! One [`InterceptorSet`] owns one [`AsyncRuntime`] + [`AsyncContext`]
//! created at `prepare`, reused for every request in a `run_all`, and
//! dropped at the end of the run (fresh isolation between runs). All
//! JS interaction goes through [`AsyncContext::async_with`], which
//! pumps spawned Rust futures (module downloads, in-script `fetch`)
//! and the job queue while the JS future is polled — no separate
//! driver task is needed.
//!
//! Every JS operation is double-guarded:
//! - a wall-clock `tokio::time::timeout` (catches promises that never
//!   settle — the interrupt handler cannot fire while JS is suspended
//!   on one), and
//! - a runtime interrupt deadline set slightly *after* the wall clock
//!   (catches infinite synchronous loops, which the wall clock cannot
//!   interrupt because the poll call does not return).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rquickjs::prelude::*;
use rquickjs::{AsyncContext, AsyncRuntime};
use serde_json::Value as JsonValue;

use crate::RunOptions;
use crate::error::{HttpcError, Result};
use crate::exec::ExecResponse;
use crate::intercept::api;
use crate::intercept::discover;
use crate::intercept::fetcher::{SharedFetcher, fetcher_for};
use crate::intercept::loader::{DiskCache, InterceptorLoader, InterceptorResolver};
use crate::intercept::{
    InterceptorMode, ScriptLog, ScriptOutcome, ScriptTrace, TraceStatus, TraceSummary, VarsProvider,
};
use crate::parser::{HttpRequest, ScriptSource};
use crate::vars::VarMap;

mod bootstrap;
mod hosts;
mod js_error;
mod runtime;
mod trace;

#[cfg(test)]
mod tests;

use bootstrap::{
    bootstrap_source, call_source, eval_promise_module_with_filename, eval_promise_with_filename,
    inline_wrapper, peek_failed_entry, unwrap_envelope,
};
use hosts::{
    install_crypto_host, install_dom_host, install_exec_hosts, install_fetch_host,
    install_html_host, install_log_host, install_resend_request_host, install_run_request_host,
    install_sleep_host, install_stream_hosts, install_xpath_host,
};
use js_error::{
    JsFailure, interceptor_error, js_interceptor_error, js_script_error, script_timeout_error,
    timeout_error,
};
use runtime::{HOOK_TIMEOUT, LOAD_TIMEOUT, MEMORY_LIMIT, interrupt_handler, run_guarded};
use trace::summarize;

use crate::text_stream::{StreamHandle, StreamRegistry};

/// Loaded interceptors for one run: runtime + context plus the
/// execution order decided by each file's `order()` export.
pub struct InterceptorSet {
    context: AsyncContext,
    /// Entry files in discovery order (indices match JS `__httpcMods`).
    files: Vec<PathBuf>,
    /// Indices into `files`, sorted by `order()` then file name.
    sorted: Vec<usize>,
    deadline: Arc<Mutex<Option<Instant>>>,
    /// `console.*` lines drained by [`take_logs`](Self::take_logs)
    /// after each request (shared with the `__httpcLog` host fn).
    logs: Arc<Mutex<Vec<ScriptLog>>>,
    /// [`ScriptTrace`] records drained by [`take_traces`](Self::take_traces)
    /// after each request. Rust-side only — no JS host shares it.
    traces: Mutex<Vec<ScriptTrace>>,
    /// Whether hook lifecycle records are collected at all
    /// ([`RunOptions::trace_scripts`](crate::RunOptions::trace_scripts)).
    trace: bool,
    /// SSE/NDJSON/WebSocket streams registered for the current response
    /// script. Shared with the `__httpcStream*` hosts.
    streams: Arc<StreamRegistry>,
    /// Held so the runtime visibly outlives the context (drop order:
    /// context first, then runtime).
    _runtime: AsyncRuntime,
}

/// Read an inline or external handler script and return its source plus
/// the path used as the JS stack filename.
fn load_script_source(
    script: &ScriptSource,
    http_path: &Path,
    file_access: Option<&crate::FileAccessPolicy>,
) -> Result<(String, PathBuf)> {
    match script {
        ScriptSource::Inline { source, .. } => Ok((source.clone(), http_path.to_path_buf())),
        ScriptSource::File { path, line } => {
            let source = crate::parser::read_file_ref(path, *line, http_path, file_access)?;
            let resolved = http_path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join(path);
            Ok((source, resolved))
        }
    }
}

/// File policy and optional common block shared by an inline script run.
struct ScriptSources<'a> {
    file_access: Option<&'a crate::FileAccessPolicy>,
    common: Option<&'a ScriptSource>,
}

/// One inline script evaluation's attribution and module mode.
struct InlineEval<'a> {
    phase: &'a str,
    error_line: usize,
    line_offset: usize,
    module: bool,
}

/// JSON object for a variable map.
fn vars_json(vars: &VarMap) -> JsonValue {
    JsonValue::Object(
        vars.iter()
            .map(|(name, value)| (name.clone(), JsonValue::String(value.clone())))
            .collect(),
    )
}

/// JSON array of `[name, value]` pairs (order preserving).
fn pairs_json(pairs: &[(String, String)]) -> JsonValue {
    JsonValue::Array(
        pairs
            .iter()
            .map(|(name, value)| {
                JsonValue::Array(vec![
                    JsonValue::String(name.clone()),
                    JsonValue::String(value.clone()),
                ])
            })
            .collect(),
    )
}

/// JSON envelope returned by `__httpcInlineFinish`.
#[derive(serde::Deserialize)]
struct InlineEnvelope {
    #[serde(default)]
    globals: VarMap,
    #[serde(default)]
    headers: Vec<(String, String)>,
    #[serde(default, rename = "requestVars")]
    request_vars: VarMap,
    #[serde(default)]
    tests: Vec<crate::intercept::ScriptTest>,
    #[serde(default)]
    exited: bool,
}

impl InterceptorSet {
    /// Discover, load, and order the interceptors next to `http_path`.
    ///
    /// `Ok(None)` when disabled or the directory has no
    /// `*.interceptor.js|ts` files. Any load/order failure is `Err` —
    /// it blocks the whole run (never silently ignored).
    ///
    /// `vars` is the live `{{variable}}` view of the current run that
    /// in-script `runRequest()` calls resolve their target against.
    pub async fn prepare(
        http_path: &Path,
        options: &RunOptions,
        vars: VarsProvider,
    ) -> Result<Option<Self>> {
        Self::prepare_for_run(http_path, options, vars, None).await
    }

    /// Like [`prepare`](Self::prepare), but also builds the shared
    /// runtime when the request carries inline handler scripts even if
    /// no `*.interceptor.*` files exist. `first_script_line` is the
    /// first `< {%` / `> {%` line for the fail-closed error when the
    /// interceptor/script switch is off.
    pub async fn prepare_for_run(
        http_path: &Path,
        options: &RunOptions,
        vars: VarsProvider,
        first_script_line: Option<usize>,
    ) -> Result<Option<Self>> {
        if options.interceptors == InterceptorMode::Disabled {
            if let Some(line) = first_script_line {
                return Err(HttpcError::ScriptsDisabled {
                    path: http_path.to_path_buf(),
                    line,
                });
            }
            return Ok(None);
        }
        let fetcher = fetcher_for(&options.exec)?;
        Self::prepare_with_fetcher(
            http_path,
            options,
            fetcher,
            vars,
            first_script_line.is_some(),
        )
        .await
    }

    /// Test seam: same as [`prepare`](Self::prepare) with an injected
    /// fetcher so module downloads and in-script `fetch()` never touch
    /// the network in tests.
    pub(crate) async fn prepare_with_fetcher(
        http_path: &Path,
        options: &RunOptions,
        fetcher: SharedFetcher,
        vars: VarsProvider,
        has_inline_scripts: bool,
    ) -> Result<Option<Self>> {
        if options.interceptors == InterceptorMode::Disabled {
            return Ok(None);
        }
        let http_path = std::path::absolute(http_path).unwrap_or_else(|_| http_path.to_path_buf());
        let files = discover::find_interceptors(&http_path);
        if files.is_empty() && !has_inline_scripts {
            return Ok(None);
        }
        Self::prepare_files(files, http_path, options, fetcher, vars)
            .await
            .map(Some)
    }

    /// Load an explicit set of interceptor files — no discovery, no
    /// mode check (the caller decides; script preview runs a single
    /// file this way). `files` may be empty when the request only has
    /// inline handler scripts; `http_path` then anchors errors and
    /// relative `runRequest` targets. Both it and the files are
    /// absolutized here (idempotent) so module imports resolve
    /// against stable names.
    pub(crate) async fn prepare_files(
        files: Vec<PathBuf>,
        http_path: PathBuf,
        options: &RunOptions,
        fetcher: SharedFetcher,
        vars: VarsProvider,
    ) -> Result<Self> {
        // Absolute even when the caller's path was relative to the CWD:
        // imports resolve against these names, and relative
        // `runRequest` targets resolve against this file's directory.
        let http_path = std::path::absolute(&http_path).unwrap_or_else(|_| http_path.clone());
        let mut files = files;
        for file in &mut files {
            if let Ok(absolute) = std::path::absolute(file.as_path()) {
                *file = absolute;
            }
        }
        // Inline-only runs have no interceptor file to attribute engine
        // failures to; the `.http` path is the natural owner.
        let attribution = files.first().cloned().unwrap_or_else(|| http_path.clone());
        let exec = options.exec.clone();
        let file_access = options.file_access.clone();
        let script_exec_enabled = options.script_exec_enabled;
        let script_timeout = options
            .script_timeout
            .unwrap_or(std::time::Duration::from_secs(30));

        let cache = options.script_cache_dir.clone().map(DiskCache::new);
        if let Some(cache) = &cache {
            cache.ensure_fresh();
        }

        let runtime = AsyncRuntime::new().map_err(|err| {
            interceptor_error(&attribution, "load", format!("engine init: {err}"))
        })?;
        runtime.set_memory_limit(MEMORY_LIMIT).await;
        let deadline = Arc::new(Mutex::new(None));
        runtime
            .set_interrupt_handler(Some(interrupt_handler(deadline.clone())))
            .await;
        runtime
            .set_loader(
                InterceptorResolver,
                InterceptorLoader::new(fetcher.clone(), cache),
            )
            .await;
        let context = AsyncContext::full(&runtime).await.map_err(|err| {
            interceptor_error(&attribution, "load", format!("context init: {err}"))
        })?;

        // Install `__httpcFetch` + `__httpcRunRequest` +
        // `__httpcResendRequest` + `__httpcLog`, then import every
        // entry file.
        let bootstrap = bootstrap_source(&files);
        let logs = Arc::new(Mutex::new(Vec::new()));
        let streams = Arc::new(StreamRegistry::default());
        let host_streams = Arc::clone(&streams);
        let outcome = run_guarded(&deadline, LOAD_TIMEOUT, {
            let fetcher = fetcher.clone();
            let http_path = http_path.clone();
            let exec = exec.clone();
            let vars = vars.clone();
            let logs = logs.clone();
            context.async_with(async move |ctx| {
                install_fetch_host(&ctx, fetcher)?;
                install_run_request_host(&ctx, http_path, exec.clone(), file_access, vars)?;
                install_resend_request_host(&ctx, exec)?;
                install_log_host(&ctx, logs)?;
                install_sleep_host(&ctx)?;
                install_dom_host(&ctx)?;
                install_html_host(&ctx)?;
                install_xpath_host(&ctx)?;
                install_crypto_host(&ctx)?;
                install_exec_hosts(&ctx, script_exec_enabled, script_timeout)?;
                install_stream_hosts(&ctx, host_streams)?;
                let promise = ctx
                    .eval_promise(bootstrap.as_str())
                    .map_err(|err| JsFailure::from_js(&ctx, err))?;
                promise
                    .into_future::<rquickjs::Value>()
                    .await
                    .map_err(|err| {
                        JsFailure::from_js(&ctx, err).with_entry(peek_failed_entry(&ctx))
                    })
                    .map(|_| ())
            })
        })
        .await;

        match outcome {
            Err(_) => return Err(timeout_error(&attribution, "load", LOAD_TIMEOUT)),
            Ok(Err(failure)) => {
                let file = failure.entry.clone().unwrap_or_else(|| attribution.clone());
                return Err(js_interceptor_error(&file, "load", &failure));
            }
            Ok(Ok(())) => {}
        }

        // Prepare-phase records (load + order) buffer locally: a
        // failure below returns `Err` before `Self` exists, and the
        // error itself already carries file/phase/position — only
        // successful phases reach the run's first result.
        let mut prepare_traces = Vec::new();
        if options.trace_scripts {
            for file in &files {
                prepare_traces.push(ScriptTrace {
                    phase: "load".to_string(),
                    file: Some(file.to_string_lossy().into_owned()),
                    status: TraceStatus::Ok,
                    elapsed_ms: None,
                    summary: None,
                });
            }
        }

        // Collect orders (may be async), then sort once.
        let mut entries: Vec<(f64, PathBuf, usize)> = Vec::with_capacity(files.len());
        for (index, file) in files.iter().enumerate() {
            // `await` in-source: async-eval does not flatten the hook's
            // promise; the envelope is unwrapped after awaiting.
            let source = format!("await __httpcOrder({index})");
            let started = Instant::now();
            let outcome = run_guarded(
                &deadline,
                HOOK_TIMEOUT,
                context.async_with(async move |ctx| {
                    let promise = ctx
                        .eval_promise(source)
                        .map_err(|err| JsFailure::from_js(&ctx, err))?;
                    let envelope = promise
                        .into_future::<rquickjs::Value>()
                        .await
                        .map_err(|err| JsFailure::from_js(&ctx, err))?;
                    let value = unwrap_envelope(envelope);
                    <f64 as FromJs>::from_js(&ctx, value)
                        .map_err(|err| JsFailure::from_js(&ctx, err))
                }),
            )
            .await;
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let order = match outcome {
                Ok(Ok(value)) => {
                    if options.trace_scripts {
                        prepare_traces.push(ScriptTrace {
                            phase: "order".to_string(),
                            file: Some(file.to_string_lossy().into_owned()),
                            status: TraceStatus::Ok,
                            elapsed_ms: Some(elapsed_ms),
                            summary: None,
                        });
                    }
                    value
                }
                Ok(Err(failure)) => {
                    return Err(js_interceptor_error(file, "order", &failure));
                }
                Err(_) => return Err(timeout_error(file, "order", HOOK_TIMEOUT)),
            };
            entries.push((order, file.clone(), index));
        }
        entries.sort_by(|a, b| {
            discover::compare_entries(a.0, &a.1.to_string_lossy(), b.0, &b.1.to_string_lossy())
        });
        let sorted = entries.into_iter().map(|(_, _, index)| index).collect();

        Ok(Self {
            context,
            files,
            sorted,
            deadline,
            logs,
            traces: Mutex::new(prepare_traces),
            trace: options.trace_scripts,
            streams,
            _runtime: runtime,
        })
    }

    /// Register a live response stream for the script's `response.body`
    /// TextStream facade. The id disappears when the script closes it or
    /// [`close_streams`](Self::close_streams) runs after the handler.
    pub(crate) fn register_stream(&self, stream: StreamHandle) -> u64 {
        self.streams.register(stream)
    }

    /// Close every stream the script did not consume, so an unread SSE
    /// connection cannot outlive the response handler.
    pub(crate) fn close_streams(&self) {
        self.streams.close_all();
    }

    /// Drain the `console.*` lines emitted since the last call —
    /// called once per executed request so each [`RunResult`](crate::RunResult)
    /// carries exactly the logs of its own hook phases (plus the
    /// prepare/order phase, which lands on the first result).
    pub fn take_logs(&self) -> Vec<ScriptLog> {
        std::mem::take(
            &mut *self
                .logs
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()),
        )
    }

    /// Drain the [`ScriptTrace`] records emitted since the last call —
    /// same once-per-request drain semantics as [`take_logs`](Self::take_logs)
    /// (prepare/`order` records land on the first result).
    pub fn take_traces(&self) -> Vec<ScriptTrace> {
        std::mem::take(
            &mut *self
                .traces
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()),
        )
    }

    /// Run every `onRequest` hook in order. Returns the request the
    /// network layer will actually send.
    pub async fn on_request(&self, request: HttpRequest) -> Result<HttpRequest> {
        let mut request = request;
        for &index in &self.sorted {
            let file = &self.files[index];
            let argument = api::request_to_value(&request);
            let outcome = self.call_hook(index, "onRequest", &argument, None).await?;
            let Some(text) = outcome else {
                continue; // file exports no onRequest
            };
            let value: JsonValue = serde_json::from_str(&text).map_err(|err| {
                interceptor_error(
                    file,
                    "onRequest",
                    format!("hook returned malformed JSON: {err}"),
                )
            })?;
            request = api::request_from_value(&value, &request, &argument, file, "onRequest")?;
        }
        Ok(request)
    }

    /// Run every `onResponse` hook in order — before `>>` saves and
    /// `>` extraction see the response.
    pub async fn on_response(
        &self,
        request: &HttpRequest,
        response: ExecResponse,
    ) -> Result<ExecResponse> {
        let mut response = response;
        for &index in &self.sorted {
            let file = &self.files[index];
            let argument = api::response_to_value(&response);
            let second = api::request_to_value(request);
            let outcome = self
                .call_hook(index, "onResponse", &argument, Some(&second))
                .await?;
            let Some(text) = outcome else {
                continue; // file exports no onResponse
            };
            let value: JsonValue = serde_json::from_str(&text).map_err(|err| {
                interceptor_error(
                    file,
                    "onResponse",
                    format!("hook returned malformed JSON: {err}"),
                )
            })?;
            response = api::response_from_value(&value, &response, &argument, file, "onResponse")?;
        }
        Ok(response)
    }

    /// Run the request's `> {% ... %}` scripts after `onResponse` and
    /// before `>>` saves / `>` extraction. `payload` is the IDEA
    /// request/response/environment snapshot built by the caller; the
    /// engine adds the live `client.global` snapshot for each script.
    pub(crate) async fn run_response_scripts(
        &self,
        request: &HttpRequest,
        payload: &JsonValue,
        http_path: &Path,
        budget: Duration,
        file_access: Option<&crate::FileAccessPolicy>,
        common_script: Option<&ScriptSource>,
    ) -> Result<ScriptOutcome> {
        self.run_inline_scripts(
            &request.response_scripts,
            "responseHandler",
            payload,
            http_path,
            budget,
            ScriptSources {
                file_access,
                common: common_script,
            },
        )
        .await
    }

    /// Run the request's `< {% ... %}` scripts before variable
    /// substitution. Their `request.variables` overlay is returned for
    /// the caller to apply to this request.
    pub(crate) async fn run_pre_request_scripts(
        &self,
        request: &HttpRequest,
        payload: &JsonValue,
        http_path: &Path,
        budget: Duration,
        file_access: Option<&crate::FileAccessPolicy>,
        common_script: Option<&ScriptSource>,
    ) -> Result<ScriptOutcome> {
        self.run_inline_scripts(
            &request.pre_scripts,
            "preRequest",
            payload,
            http_path,
            budget,
            ScriptSources {
                file_access,
                common: common_script,
            },
        )
        .await
    }

    async fn run_inline_scripts(
        &self,
        scripts: &[ScriptSource],
        phase: &str,
        payload: &JsonValue,
        http_path: &Path,
        budget: Duration,
        sources: ScriptSources<'_>,
    ) -> Result<ScriptOutcome> {
        let mut outcome = ScriptOutcome {
            globals: payload
                .get("globals")
                .and_then(|value| serde_json::from_value(value.clone()).ok())
                .unwrap_or_default(),
            headers: payload
                .get("headers")
                .and_then(|value| serde_json::from_value(value.clone()).ok())
                .unwrap_or_default(),
            request_vars: payload
                .get("requestVars")
                .and_then(|value| serde_json::from_value(value.clone()).ok())
                .unwrap_or_default(),
            ..ScriptOutcome::default()
        };
        let common = match sources.common {
            Some(common) => Some(load_script_source(common, http_path, sources.file_access)?),
            None => None,
        };
        for script in scripts {
            let (source, eval_path) = load_script_source(script, http_path, sources.file_access)?;
            let (line_offset, error_line) = match script {
                ScriptSource::Inline { line, .. } => (line.saturating_sub(1), *line),
                ScriptSource::File { line, .. } => (0, *line),
            };
            let mut script_payload = payload.clone();
            if let Some(object) = script_payload.as_object_mut() {
                object.insert("phase".into(), JsonValue::String(phase.to_string()));
                object.insert("globals".into(), vars_json(&outcome.globals));
                object.insert("headers".into(), pairs_json(&outcome.headers));
                object.insert("requestVars".into(), vars_json(&outcome.request_vars));
                object.insert("lineOffset".into(), JsonValue::from(line_offset as u64));
            }
            let wrapped = inline_wrapper(&script_payload, &source);
            let (eval_source, eval_path, module) = match &common {
                Some((common_source, common_path)) => (
                    format!("{common_source}\n{wrapped}"),
                    common_path.clone(),
                    true,
                ),
                None => (wrapped, eval_path, false),
            };
            let text = self
                .run_inline_script(
                    &eval_source,
                    &eval_path,
                    InlineEval {
                        phase,
                        error_line,
                        line_offset,
                        module,
                    },
                    budget,
                )
                .await?;
            let envelope: InlineEnvelope =
                serde_json::from_str(&text).map_err(|err| HttpcError::Script {
                    path: eval_path.clone(),
                    line: error_line,
                    phase: phase.to_string(),
                    message: format!("{phase} returned malformed JSON: {err}"),
                    position: None,
                    stack: Vec::new(),
                })?;
            outcome.merge(ScriptOutcome {
                globals: envelope.globals,
                headers: envelope.headers,
                request_vars: envelope.request_vars,
                tests: envelope.tests,
                exited: envelope.exited,
            });
            if outcome.exited {
                break;
            }
        }
        Ok(outcome)
    }

    /// Evaluate one inline script and return the finish envelope text.
    async fn run_inline_script(
        &self,
        source: &str,
        file: &Path,
        eval: InlineEval<'_>,
        budget: Duration,
    ) -> Result<String> {
        let InlineEval {
            phase,
            error_line,
            line_offset,
            module,
        } = eval;
        let source = source.to_string();
        let file_name = file.to_string_lossy().into_owned();
        let outcome = run_guarded(
            &self.deadline,
            budget,
            self.context.async_with(async move |ctx| {
                let promise = if module {
                    eval_promise_module_with_filename(&ctx, &source, &file_name)
                } else {
                    eval_promise_with_filename(&ctx, &source, &file_name)
                }
                .map_err(|err| JsFailure::from_js(&ctx, err))?;
                let value = promise
                    .into_future::<rquickjs::Value>()
                    .await
                    .map_err(|err| JsFailure::from_js(&ctx, err))?;
                if module {
                    ctx.globals()
                        .get::<_, Option<std::string::String>>("__httpcInlineResult")
                        .map_err(|err| JsFailure::from_js(&ctx, err))?
                        .ok_or_else(|| {
                            JsFailure::from_js(
                                &ctx,
                                rquickjs::Error::new_from_js_message(
                                    "module",
                                    "string",
                                    "inline module returned no result",
                                ),
                            )
                        })
                } else {
                    let value = unwrap_envelope(value);
                    <String as FromJs>::from_js(&ctx, value)
                        .map_err(|err| JsFailure::from_js(&ctx, err))
                }
            }),
        )
        .await;
        match outcome {
            Err(_) => Err(script_timeout_error(file, phase, error_line, budget)),
            Ok(Err(failure)) => Err(js_script_error(file, phase, &failure, line_offset)),
            Ok(Ok(text)) => Ok(text),
        }
    }

    /// Invoke one file's hook. `Ok(None)` when the export is absent.
    async fn call_hook(
        &self,
        index: usize,
        phase: &str,
        argument: &JsonValue,
        second: Option<&JsonValue>,
    ) -> Result<Option<String>> {
        let file = &self.files[index];
        let source = format!("await {}", call_source(index, phase, argument, second));
        let started = Instant::now();
        let outcome = run_guarded(
            &self.deadline,
            HOOK_TIMEOUT,
            self.context.async_with(async move |ctx| {
                let promise = ctx
                    .eval_promise(source)
                    .map_err(|err| JsFailure::from_js(&ctx, err))?;
                let envelope = promise
                    .into_future::<rquickjs::Value>()
                    .await
                    .map_err(|err| JsFailure::from_js(&ctx, err))?;
                let value = unwrap_envelope(envelope);
                <Option<std::string::String> as FromJs>::from_js(&ctx, value)
                    .map_err(|err| JsFailure::from_js(&ctx, err))
            }),
        )
        .await;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        match outcome {
            Err(_) => {
                // Timeout: the summary is what the hook received —
                // it never got to produce anything.
                let summary = self.trace.then(|| summarize(argument));
                self.push_trace(phase, index, TraceStatus::Timeout, elapsed_ms, summary);
                Err(timeout_error(file, phase, HOOK_TIMEOUT))
            }
            Ok(Err(failure)) => {
                let summary = self.trace.then(|| summarize(argument));
                self.push_trace(phase, index, TraceStatus::Error, elapsed_ms, summary);
                Err(js_interceptor_error(file, phase, &failure))
            }
            // Export absent: nothing ran, nothing to trace.
            Ok(Ok(None)) => Ok(None),
            Ok(Ok(Some(text))) => {
                // Success traces what the hook produced; a non-JSON
                // return simply gets no summary (the merge step below
                // reports that as its own error).
                let summary = self
                    .trace
                    .then(|| serde_json::from_str::<JsonValue>(&text).ok())
                    .flatten()
                    .as_ref()
                    .map(summarize);
                self.push_trace(phase, index, TraceStatus::Ok, elapsed_ms, summary);
                Ok(Some(text))
            }
        }
    }

    /// Record one hook lifecycle row when tracing is on.
    fn push_trace(
        &self,
        phase: &str,
        index: usize,
        status: TraceStatus,
        elapsed_ms: u64,
        summary: Option<TraceSummary>,
    ) {
        if !self.trace {
            return;
        }
        self.traces
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(ScriptTrace {
                phase: phase.to_string(),
                file: Some(self.files[index].to_string_lossy().into_owned()),
                status,
                elapsed_ms: Some(elapsed_ms),
                summary,
            });
    }
}
