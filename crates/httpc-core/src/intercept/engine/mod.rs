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
use std::time::Instant;

use rquickjs::prelude::*;
use rquickjs::{AsyncContext, AsyncRuntime};
use serde_json::Value as JsonValue;

use crate::RunOptions;
use crate::error::Result;
use crate::exec::ExecResponse;
use crate::intercept::api;
use crate::intercept::discover;
use crate::intercept::fetcher::{SharedFetcher, fetcher_for};
use crate::intercept::loader::{DiskCache, InterceptorLoader, InterceptorResolver};
use crate::intercept::{
    InterceptorMode, ScriptLog, ScriptTrace, TraceStatus, TraceSummary, VarsProvider,
};
use crate::parser::HttpRequest;

mod bootstrap;
mod hosts;
mod js_error;
mod runtime;
mod trace;

#[cfg(test)]
mod tests;

use bootstrap::{bootstrap_source, call_source, peek_failed_entry, unwrap_envelope};
use hosts::{
    install_fetch_host, install_log_host, install_resend_request_host, install_run_request_host,
};
use js_error::{JsFailure, interceptor_error, js_interceptor_error, timeout_error};
use runtime::{HOOK_TIMEOUT, LOAD_TIMEOUT, MEMORY_LIMIT, interrupt_handler, run_guarded};
use trace::summarize;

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
    /// Held so the runtime visibly outlives the context (drop order:
    /// context first, then runtime).
    _runtime: AsyncRuntime,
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
        let fetcher = fetcher_for(&options.exec)?;
        Self::prepare_with_fetcher(http_path, options, fetcher, vars).await
    }

    /// Test seam: same as [`prepare`](Self::prepare) with an injected
    /// fetcher so module downloads and in-script `fetch()` never touch
    /// the network in tests.
    pub(crate) async fn prepare_with_fetcher(
        http_path: &Path,
        options: &RunOptions,
        fetcher: SharedFetcher,
        vars: VarsProvider,
    ) -> Result<Option<Self>> {
        if options.interceptors == InterceptorMode::Disabled {
            return Ok(None);
        }
        let http_path = std::path::absolute(http_path).unwrap_or_else(|_| http_path.to_path_buf());
        let files = discover::find_interceptors(&http_path);
        if files.is_empty() {
            return Ok(None);
        }
        Self::prepare_files(files, http_path, options, fetcher, vars)
            .await
            .map(Some)
    }

    /// Load an explicit set of interceptor files — no discovery, no
    /// mode check (the caller decides; script preview runs a single
    /// file this way). `files` must be non-empty. `http_path` anchors
    /// relative `runRequest` targets; both it and the files are
    /// absolutized here (idempotent) so module imports resolve
    /// against stable names.
    pub(crate) async fn prepare_files(
        files: Vec<PathBuf>,
        http_path: PathBuf,
        options: &RunOptions,
        fetcher: SharedFetcher,
        vars: VarsProvider,
    ) -> Result<Self> {
        debug_assert!(
            !files.is_empty(),
            "prepare_files requires at least one file"
        );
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
        let exec = options.exec.clone();
        let file_access = options.file_access.clone();

        let cache = options.script_cache_dir.clone().map(DiskCache::new);
        if let Some(cache) = &cache {
            cache.ensure_fresh();
        }

        let runtime = AsyncRuntime::new()
            .map_err(|err| interceptor_error(&files[0], "load", format!("engine init: {err}")))?;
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
        let context = AsyncContext::full(&runtime)
            .await
            .map_err(|err| interceptor_error(&files[0], "load", format!("context init: {err}")))?;

        // Install `__httpcFetch` + `__httpcRunRequest` +
        // `__httpcResendRequest` + `__httpcLog`, then import every
        // entry file.
        let bootstrap = bootstrap_source(&files);
        let logs = Arc::new(Mutex::new(Vec::new()));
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
            Err(_) => return Err(timeout_error(&files[0], "load", LOAD_TIMEOUT)),
            Ok(Err(failure)) => {
                let file = failure.entry.clone().unwrap_or_else(|| files[0].clone());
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
            _runtime: runtime,
        })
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
