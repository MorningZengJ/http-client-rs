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
use rquickjs::{AsyncContext, AsyncRuntime, Ctx, Error as JsError, Function};
use serde_json::Value as JsonValue;

use crate::error::{HttpcError, Result};
use crate::exec::ExecResponse;
use crate::intercept::api;
use crate::intercept::discover;
use crate::intercept::fetcher::{FetchRequest, SharedFetcher, fetcher_for};
use crate::intercept::loader::{DiskCache, InterceptorLoader, InterceptorResolver};
use crate::intercept::InterceptorMode;
use crate::parser::HttpRequest;
use crate::RunOptions;

/// Module loading (bootstrap + imports) budget.
const LOAD_TIMEOUT: Duration = Duration::from_secs(10);
/// Budget per `order()` / `onRequest()` / `onResponse()` call.
const HOOK_TIMEOUT: Duration = Duration::from_secs(5);
/// Added to the interrupt deadline so the wall-clock timeout produces
/// the friendlier message when both would fire; the interrupt only has
/// to exist as the backstop for synchronous infinite loops.
const INTERRUPT_GRACE: Duration = Duration::from_millis(500);
/// JS heap cap — scripts are trusted but mistakes happen.
const MEMORY_LIMIT: usize = 64 * 1024 * 1024;

// ---------------------------------------------------------------------------
// JS failure capture
// ---------------------------------------------------------------------------

/// A JS-side failure: `message` + `stack` extracted from the thrown
/// value (via `ctx.catch()`), plus the entry file when the failure
/// happened while importing it (bootstrap records it before rethrowing).
struct JsFailure {
    message: String,
    stack: String,
    entry: Option<PathBuf>,
}

impl JsFailure {
    fn from_js(ctx: &Ctx<'_>, error: JsError) -> Self {
        match error {
            JsError::Exception => {
                let thrown = ctx.catch();
                let (message, stack) = match thrown.as_object() {
                    Some(object) => {
                        let message = object
                            .get::<_, std::string::String>("message")
                            .unwrap_or_else(|_| value_to_string(ctx, &thrown));
                        let stack = object
                            .get::<_, std::string::String>("stack")
                            .unwrap_or_default();
                        (message, stack)
                    }
                    None => (value_to_string(ctx, &thrown), std::string::String::new()),
                };
                Self {
                    message,
                    stack,
                    entry: None,
                }
            }
            other => Self {
                message: other.to_string(),
                stack: std::string::String::new(),
                entry: None,
            },
        }
    }

    fn with_entry(mut self, entry: Option<PathBuf>) -> Self {
        self.entry = entry;
        self
    }

    /// `message\nstack` (stack omitted when absent — loader-originated
    /// errors have no JS frames).
    fn text(&self) -> String {
        if self.stack.is_empty() {
            self.message.clone()
        } else {
            format!("{}\n{}", self.message, self.stack)
        }
    }
}

/// Best-effort string coercion of an arbitrary thrown value (strings
/// and Errors carry their payload in `String()` / `message`).
fn value_to_string<'js>(ctx: &Ctx<'js>, value: &rquickjs::Value<'js>) -> String {
    <std::string::String as FromJs>::from_js(ctx, value.clone()).unwrap_or_else(|_| format!("{value:?}"))
}

/// Build the blocking error the GUI banner / CLI stderr will show.
fn interceptor_error(file: &Path, phase: &str, detail: impl AsRef<str>) -> HttpcError {
    let detail = detail.as_ref();
    let message = if detail.is_empty() {
        phase.to_string()
    } else {
        format!("{phase}: {detail}")
    };
    HttpcError::Interceptor {
        file: file.to_path_buf(),
        message,
    }
}

fn timeout_error(file: &Path, phase: &str, budget: Duration) -> HttpcError {
    HttpcError::Interceptor {
        file: file.to_path_buf(),
        message: format!("{phase} timed out after {}s", budget.as_secs()),
    }
}

// ---------------------------------------------------------------------------
// Guarded execution
// ---------------------------------------------------------------------------

/// Await `work` under a wall-clock timeout while arming the runtime
/// interrupt deadline slightly beyond it. `Err(budget)` means the wall
/// clock fired (the caller renders file + phase).
async fn run_guarded<T>(
    deadline: &Mutex<Option<Instant>>,
    budget: Duration,
    work: impl std::future::Future<Output = T>,
) -> std::result::Result<T, Duration> {
    set_deadline(deadline, Some(Instant::now() + budget + INTERRUPT_GRACE));
    let outcome = tokio::time::timeout(budget, work).await;
    set_deadline(deadline, None);
    outcome.map_err(|_| budget)
}

fn set_deadline(deadline: &Mutex<Option<Instant>>, value: Option<Instant>) {
    let mut guard = deadline.lock().unwrap_or_else(|poison| poison.into_inner());
    *guard = value;
}

fn interrupt_handler(
    deadline: Arc<Mutex<Option<Instant>>>,
) -> Box<dyn FnMut() -> bool + Send + 'static> {
    Box::new(move || match *deadline.lock().unwrap_or_else(|p| p.into_inner()) {
        Some(at) => Instant::now() >= at,
        None => false,
    })
}

// ---------------------------------------------------------------------------
// Bootstrap
// ---------------------------------------------------------------------------

const HELPERS_JS: &str = r#"
globalThis.__httpcMods = [];
globalThis.__httpcFailedEntry = null;
globalThis.fetch = async (url, init) => {
  const initJson = (init === undefined || init === null) ? null : JSON.stringify(init);
  const envelope = JSON.parse(await __httpcFetch(String(url), initJson));
  if (envelope.error) throw new Error(envelope.error);
  const body = envelope.body;
  return {
    status: envelope.status,
    statusText: envelope.statusText,
    ok: envelope.status >= 200 && envelope.status < 300,
    url: envelope.url,
    headers: envelope.headers,
    text: () => Promise.resolve(body),
    json: () => Promise.resolve(JSON.parse(body)),
  };
};
globalThis.__httpcOrder = async (i) => {
  const f = __httpcMods[i].mod.order;
  if (typeof f !== "function") return 0;
  const v = await f();
  if (typeof v !== "number" || !Number.isFinite(v)) {
    throw new Error("order() must return a finite number, got: " + String(v));
  }
  return v;
};
globalThis.__httpcCall = async (i, phase, argJson, secondJson) => {
  const f = __httpcMods[i].mod[phase];
  if (typeof f !== "function") return null;
  const arg = JSON.parse(argJson);
  const second = secondJson === null ? undefined : JSON.parse(secondJson);
  const ret = phase === "onResponse" ? await f(arg, second) : await f(arg);
  const isPlainObject = ret !== null && typeof ret === "object" && !Array.isArray(ret) &&
    (Object.getPrototypeOf(ret) === Object.prototype || Object.getPrototypeOf(ret) === null);
  return JSON.stringify(isPlainObject ? ret : arg);
};
"#;

/// Build the bootstrap: helper globals plus one guarded dynamic import
/// per interceptor file (recorded in `__httpcFailedEntry` before the
/// error propagates so failures can be attributed to the right file).
fn bootstrap_source(files: &[PathBuf]) -> String {
    let mut source = String::from(HELPERS_JS);
    for file in files {
        let literal = serde_json::to_string(&file.to_string_lossy()).expect("string serializes");
        source.push_str("try { ");
        source.push_str(&format!("__httpcMods.push({{ mod: await import({literal}) }}); "));
        source.push_str(&format!("}} catch (e) {{ __httpcFailedEntry = {literal}; throw e; }}\n"));
    }
    source
}

// ---------------------------------------------------------------------------
// In-script fetch
// ---------------------------------------------------------------------------

#[derive(serde::Serialize)]
struct FetchEnvelope {
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "statusText")]
    status_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    headers: Option<serde_json::Map<String, JsonValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn fetch_envelope_error(message: impl Into<String>) -> FetchEnvelope {
    FetchEnvelope {
        status: None,
        status_text: None,
        url: None,
        headers: None,
        body: None,
        error: Some(message.into()),
    }
}

/// Execute one in-script `fetch()` call through the run's fetcher and
/// serialize the result as a JSON envelope (errors become an `error`
/// field; the JS wrapper turns that into a rejected promise).
fn execute_fetch(fetcher: &SharedFetcher, url: &str, init: Option<&str>) -> FetchEnvelope {
    let mut request = FetchRequest::get(url);
    if let Some(init) = init {
        let parsed: JsonValue = match serde_json::from_str(init) {
            Ok(value) => value,
            Err(err) => return fetch_envelope_error(format!("fetch init is not valid JSON: {err}")),
        };
        let Some(obj) = parsed.as_object() else {
            return fetch_envelope_error("fetch init must be a plain object");
        };
        if let Some(method) = obj.get("method") {
            match method.as_str() {
                Some(text) => request.method = text.to_string(),
                None => return fetch_envelope_error("fetch init.method must be a string"),
            }
        }
        if let Some(body) = obj.get("body") {
            match body {
                JsonValue::Null => {}
                JsonValue::String(text) => request.body = Some(text.clone()),
                _ => return fetch_envelope_error("fetch init.body must be a string"),
            }
        }
        if let Some(headers) = obj.get("headers")
            && !headers.is_null()
        {
            let Some(map) = headers.as_object() else {
                return fetch_envelope_error("fetch init.headers must be an object of strings");
            };
            for (name, value) in map {
                match value.as_str() {
                    Some(text) => request.headers.push((name.clone(), text.to_string())),
                    None => {
                        return fetch_envelope_error(format!(
                            "fetch init.headers.{name} must be a string"
                        ));
                    }
                }
            }
        }
    }

    match fetcher.fetch(request) {
        Ok(response) => FetchEnvelope {
            status: Some(response.status),
            status_text: Some(response.status_text),
            url: Some(response.url),
            headers: Some(api::headers_to_map(&response.headers)),
            body: Some(response.body),
            error: None,
        },
        Err(message) => fetch_envelope_error(message),
    }
}

// ---------------------------------------------------------------------------
// InterceptorSet
// ---------------------------------------------------------------------------

/// Loaded interceptors for one run: runtime + context plus the
/// execution order decided by each file's `order()` export.
pub struct InterceptorSet {
    context: AsyncContext,
    /// Entry files in discovery order (indices match JS `__httpcMods`).
    files: Vec<PathBuf>,
    /// Indices into `files`, sorted by `order()` then file name.
    sorted: Vec<usize>,
    deadline: Arc<Mutex<Option<Instant>>>,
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
    pub async fn prepare(http_path: &Path, options: &RunOptions) -> Result<Option<Self>> {
        let fetcher = fetcher_for(&options.exec)?;
        Self::prepare_with_fetcher(http_path, options, fetcher).await
    }

    /// Test seam: same as [`prepare`](Self::prepare) with an injected
    /// fetcher so module downloads and in-script `fetch()` never touch
    /// the network in tests.
    pub(crate) async fn prepare_with_fetcher(
        http_path: &Path,
        options: &RunOptions,
        fetcher: SharedFetcher,
    ) -> Result<Option<Self>> {
        if options.interceptors == InterceptorMode::Disabled {
            return Ok(None);
        }
        let mut files = discover::find_interceptors(http_path);
        if files.is_empty() {
            return Ok(None);
        }
        // Imports resolve against these names, so make them absolute
        // even when the .http path was relative to the CWD.
        for file in &mut files {
            if let Ok(absolute) = std::path::absolute(file.as_path()) {
                *file = absolute;
            }
        }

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

        // Install `__httpcFetch`, then import every entry file.
        let bootstrap = bootstrap_source(&files);
        let outcome = run_guarded(&deadline, LOAD_TIMEOUT, {
            let fetcher = fetcher.clone();
            context.async_with(async move |ctx| {
                install_fetch_host(&ctx, fetcher)?;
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
                return Err(interceptor_error(&file, "load", failure.text()));
            }
            Ok(Ok(())) => {}
        }

        // Collect orders (may be async), then sort once.
        let mut entries: Vec<(f64, PathBuf, usize)> = Vec::with_capacity(files.len());
        for (index, file) in files.iter().enumerate() {
            // `await` in-source: async-eval does not flatten the hook's
            // promise; the envelope is unwrapped after awaiting.
            let source = format!("await __httpcOrder({index})");
            let outcome = run_guarded(&deadline, HOOK_TIMEOUT, context.async_with(async move |ctx| {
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
            }))
            .await;
            let order = match outcome {
                Ok(Ok(value)) => value,
                Ok(Err(failure)) => {
                    return Err(interceptor_error(file, "order", failure.text()));
                }
                Err(_) => return Err(timeout_error(file, "order", HOOK_TIMEOUT)),
            };
            entries.push((order, file.clone(), index));
        }
        entries.sort_by(|a, b| {
            discover::compare_entries(
                a.0,
                &a.1.to_string_lossy(),
                b.0,
                &b.1.to_string_lossy(),
            )
        });
        let sorted = entries.into_iter().map(|(_, _, index)| index).collect();

        Ok(Some(Self {
            context,
            files,
            sorted,
            deadline,
            _runtime: runtime,
        }))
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
                interceptor_error(file, "onRequest", format!("hook returned malformed JSON: {err}"))
            })?;
            request = api::request_from_value(&value, &request, file, "onRequest")?;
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
                interceptor_error(file, "onResponse", format!("hook returned malformed JSON: {err}"))
            })?;
            response = api::response_from_value(&value, &response, file, "onResponse")?;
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
        match outcome {
            Err(_) => Err(timeout_error(file, phase, HOOK_TIMEOUT)),
            Ok(Err(failure)) => Err(interceptor_error(file, phase, failure.text())),
            Ok(Ok(value)) => Ok(value),
        }
    }
}

/// `__httpcCall(idx, phase, argJson, secondJson)` with JSON-encoded
/// string literals (double-encoded so the JSON text survives as a JS
/// string the helper parses).
fn call_source(index: usize, phase: &str, argument: &JsonValue, second: Option<&JsonValue>) -> String {
    let phase_literal = serde_json::to_string(phase).expect("static string serializes");
    let argument_literal =
        serde_json::to_string(&argument.to_string()).expect("JSON text serializes");
    let second_literal = match second {
        Some(value) => serde_json::to_string(&value.to_string()).expect("JSON text serializes"),
        None => "null".to_string(),
    };
    format!("__httpcCall({index}, {phase_literal}, {argument_literal}, {second_literal})")
}

/// QuickJS's async-eval mode (`eval_promise`) resolves with a
/// `{ value }` envelope and does **not** flatten a completion value
/// that is itself a promise — sources therefore `await` explicitly and
/// results are unwrapped here. Only used for this protocol's known
/// shapes (numbers, string-or-null, discarded bootstrap results).
fn unwrap_envelope(envelope: rquickjs::Value<'_>) -> rquickjs::Value<'_> {
    if let Some(object) = envelope.as_object()
        && let Ok(value) = object.get::<_, rquickjs::Value>("value")
        && !value.is_undefined()
    {
        return value;
    }
    envelope
}

/// The entry recorded by the bootstrap before rethrowing (or `None`).
fn peek_failed_entry(ctx: &Ctx<'_>) -> Option<PathBuf> {
    ctx.globals()
        .get::<_, Option<String>>("__httpcFailedEntry")
        .ok()
        .flatten()
        .map(PathBuf::from)
}

/// Register `__httpcFetch(url, initJson) -> envelopeJson` — the async
/// host function whose future is driven by the runtime scheduler.
/// (`Async` wraps a plain closure that *returns* a future, not an
/// async closure.)
fn install_fetch_host(ctx: &Ctx<'_>, fetcher: SharedFetcher) -> std::result::Result<(), JsFailure> {
    let host = Function::new(
        ctx.clone(),
        Async(
            move |url: std::string::String, init: Option<std::string::String>| {
                let fetcher = fetcher.clone();
                async move {
                    let envelope = execute_fetch(&fetcher, &url, init.as_deref());
                    serde_json::to_string(&envelope)
                        .unwrap_or_else(|_| "{\"error\":\"fetch envelope encode failed\"}".to_string())
                }
            },
        ),
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcFetch", host)
        .map_err(|err| JsFailure::from_js(ctx, err))
}

#[cfg(test)]
mod tests;
