//! In-script host functions: `fetch`, `runRequest`, `resendRequest`,
//! and the `console.*` log sink.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rquickjs::prelude::*;
use rquickjs::{Ctx, Function};
use serde_json::Value as JsonValue;

use super::js_error::JsFailure;
use crate::FileAccessPolicy;
use crate::error::display_chain;
use crate::exec::ExecOptions;
use crate::intercept::api;
use crate::intercept::fetcher::{FetchRequest, SharedFetcher};
use crate::intercept::{ScriptLog, VarsProvider, nested};

#[derive(serde::Serialize)]
pub(super) struct FetchEnvelope {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "statusText")]
    pub(super) status_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) headers: Option<serde_json::Map<String, JsonValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) error: Option<String>,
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
pub(super) fn execute_fetch(
    fetcher: &SharedFetcher,
    url: &str,
    init: Option<&str>,
) -> FetchEnvelope {
    let mut request = FetchRequest::get(url);
    if let Some(init) = init {
        let parsed: JsonValue = match serde_json::from_str(init) {
            Ok(value) => value,
            Err(err) => {
                return fetch_envelope_error(format!("fetch init is not valid JSON: {err}"));
            }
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

/// One response envelope shared by `runRequest()` / `resendRequest()`
/// — `{ response?, error? }`; the JS wrappers turn an `error` field
/// into a rejected promise.
#[derive(serde::Serialize)]
struct ResponseEnvelope {
    #[serde(skip_serializing_if = "Option::is_none")]
    response: Option<JsonValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn envelope_error(message: impl Into<String>) -> ResponseEnvelope {
    ResponseEnvelope {
        response: None,
        error: Some(message.into()),
    }
}

/// Execute one in-script `runRequest()` call: select the target
/// request, substitute `{{variables}}` from the live run context, and
/// send it — no interceptors, no `>>`/`>` side effects. Serialized as
/// a JSON envelope (errors become an `error` field; the JS wrapper
/// turns that into a rejected promise).
///
/// Blocking (`block_in_place` + `Handle::block_on`, same as in-script
/// `fetch()`): the nested request is bounded by `ExecOptions.timeout`
/// instead of the hook wall clock — the wall clock only fires when
/// the polled future yields, and blocking keeps it from yielding
/// mid-request.
fn execute_run_request(
    vars: &VarsProvider,
    exec: &ExecOptions,
    file_access: Option<&FileAccessPolicy>,
    http_path: &Path,
    file: &str,
    selector: Option<&str>,
) -> ResponseEnvelope {
    let target = match selector {
        None => nested::Target::First,
        Some(json) => match serde_json::from_str::<JsonValue>(json) {
            Ok(JsonValue::String(name)) if !name.is_empty() => nested::Target::Name(name),
            Ok(JsonValue::Number(number)) if number.as_u64().is_some() => {
                // Checked `as_u64` above; index positions are small.
                nested::Target::Index(number.as_u64().expect("u64 checked") as usize)
            }
            Ok(_) => return envelope_error("runRequest: invalid selector"),
            Err(err) => {
                return envelope_error(format!("runRequest: invalid selector JSON: {err}"));
            }
        },
    };
    let vars = vars();
    let outcome = tokio::task::block_in_place(|| {
        tokio::runtime::Handle::current().block_on(nested::execute_nested(
            &vars,
            exec,
            file_access,
            http_path,
            file,
            target,
        ))
    });
    match outcome {
        Ok(response) => ResponseEnvelope {
            response: Some(api::response_to_value(&response)),
            error: None,
        },
        Err(err) => envelope_error(format!("runRequest: {}", display_chain(&err))),
    }
}

/// Execute one in-script `resendRequest()` call: build a full request
/// from the script's object and send it — no interceptors, no `>>`
/// saves, no `>` extraction, exactly like `runRequest`. No
/// `{{variable}}` substitution: hook arguments are already resolved,
/// so whatever the script passes is what goes on the wire.
///
/// Blocking (`block_in_place` + `Handle::block_on`, same seam as
/// `runRequest`): bounded by `ExecOptions.timeout` instead of the hook
/// wall clock.
fn execute_resend_request(exec: &ExecOptions, json: &str) -> ResponseEnvelope {
    let value: JsonValue = match serde_json::from_str(json) {
        Ok(value) => value,
        Err(err) => {
            return envelope_error(format!("resendRequest: request is not valid JSON: {err}"));
        }
    };
    let request = match api::request_from_value_fresh(&value) {
        Ok(request) => request,
        Err(message) => return envelope_error(format!("resendRequest: {message}")),
    };
    let outcome = tokio::task::block_in_place(|| {
        tokio::runtime::Handle::current().block_on(crate::exec::execute(&request, exec))
    });
    match outcome {
        Ok(response) => ResponseEnvelope {
            response: Some(api::response_to_value(&response)),
            error: None,
        },
        Err(err) => envelope_error(format!("resendRequest: {}", display_chain(&err))),
    }
}

/// Register `__httpcFetch(url, initJson) -> envelopeJson` — the async
/// host function whose future is driven by the runtime scheduler.
/// (`Async` wraps a plain closure that *returns* a future, not an
/// async closure.)
pub(super) fn install_fetch_host(
    ctx: &Ctx<'_>,
    fetcher: SharedFetcher,
) -> std::result::Result<(), JsFailure> {
    let host = Function::new(
        ctx.clone(),
        Async(
            move |url: std::string::String, init: Option<std::string::String>| {
                let fetcher = fetcher.clone();
                async move {
                    let envelope = execute_fetch(&fetcher, &url, init.as_deref());
                    serde_json::to_string(&envelope).unwrap_or_else(|_| {
                        "{\"error\":\"fetch envelope encode failed\"}".to_string()
                    })
                }
            },
        ),
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcFetch", host)
        .map_err(|err| JsFailure::from_js(ctx, err))
}

/// Register `__httpcRunRequest(file, selectorJson) -> envelopeJson` —
/// the async host function behind the `runRequest()` global.
/// (`Async` wraps a plain closure that *returns* a future, not an
/// async closure; the second argument is `null` when the script
/// omitted the selector.)
pub(super) fn install_run_request_host(
    ctx: &Ctx<'_>,
    http_path: PathBuf,
    exec: ExecOptions,
    file_access: Option<FileAccessPolicy>,
    vars: VarsProvider,
) -> std::result::Result<(), JsFailure> {
    let host = Function::new(
        ctx.clone(),
        Async(
            move |file: std::string::String, selector: Option<std::string::String>| {
                let (http_path, exec, vars) = (http_path.clone(), exec.clone(), vars.clone());
                let file_access = file_access.clone();
                async move {
                    let envelope = execute_run_request(
                        &vars,
                        &exec,
                        file_access.as_ref(),
                        &http_path,
                        &file,
                        selector.as_deref(),
                    );
                    serde_json::to_string(&envelope).unwrap_or_else(|_| {
                        "{\"error\":\"runRequest envelope encode failed\"}".to_string()
                    })
                }
            },
        ),
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcRunRequest", host)
        .map_err(|err| JsFailure::from_js(ctx, err))
}

/// Register `__httpcResendRequest(requestJson) -> envelopeJson` — the
/// async host function behind the `resendRequest()` global. Needs only
/// the exec options: the request object is fully built by the script
/// (no file path, no `{{variable}}` context).
pub(super) fn install_resend_request_host(
    ctx: &Ctx<'_>,
    exec: ExecOptions,
) -> std::result::Result<(), JsFailure> {
    let host = Function::new(
        ctx.clone(),
        Async(move |request_json: std::string::String| {
            let exec = exec.clone();
            async move {
                let envelope = execute_resend_request(&exec, &request_json);
                serde_json::to_string(&envelope).unwrap_or_else(|_| {
                    "{\"error\":\"resendRequest envelope encode failed\"}".to_string()
                })
            }
        }),
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcResendRequest", host)
        .map_err(|err| JsFailure::from_js(ctx, err))
}

/// Register `__httpcLog(level, message, contextJson)` — the sync host
/// function behind `console.*`. Lines buffer in `logs` until
/// [`InterceptorSet::take_logs`](super::InterceptorSet::take_logs)
/// drains them after the request; the context
/// (`{file, phase, line?, column?}` or null) comes from the JS dispatch
/// helpers, which know which interceptor is executing and where the
/// call happened.
/// Install `__httpcSleep(ms) -> Promise<void>` for the `sleep()` global.
/// Capped at 30 seconds; the inline-script deadline is the real bound.
pub(super) fn install_sleep_host(ctx: &Ctx<'_>) -> std::result::Result<(), JsFailure> {
    let host = Function::new(
        ctx.clone(),
        Async(move |milliseconds: f64| async move {
            let millis = if milliseconds.is_finite() && milliseconds > 0.0 {
                milliseconds.min(30_000.0) as u64
            } else {
                0
            };
            tokio::time::sleep(std::time::Duration::from_millis(millis)).await;
        }),
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcSleep", host)
        .map_err(|err| JsFailure::from_js(ctx, err))
}

/// Install the synchronous `__httpcCrypto(op, argsJson)` host used by the
/// `crypto.*` / `crypto.subtle` / `jwt.*` facades. Key handles live in
/// this context's store, so they disappear with the run.
pub(super) fn install_crypto_host(ctx: &Ctx<'_>) -> std::result::Result<(), JsFailure> {
    let store = Arc::new(Mutex::new(crate::crypto::CryptoStore::default()));
    let host = Function::new(
        ctx.clone(),
        move |op: std::string::String, args: std::string::String| -> std::string::String {
            let envelope = match crate::crypto::dispatch(&store, &op, &args) {
                Ok(value) => value,
                Err(error) => serde_json::json!({ "error": error }),
            };
            envelope.to_string()
        },
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcCrypto", host)
        .map_err(|err| JsFailure::from_js(ctx, err))
}

/// Install the `__httpcStreamNext/Close/Send` hosts behind the
/// `response.body.onEachLine/onEachMessage` facades. `next` is async so
/// the JS loop yields to other script work; `close` aborts the reader.
pub(super) fn install_stream_hosts(
    ctx: &Ctx<'_>,
    streams: Arc<crate::text_stream::StreamRegistry>,
) -> std::result::Result<(), JsFailure> {
    let next_streams = Arc::clone(&streams);
    let next_host = Function::new(
        ctx.clone(),
        Async(move |id: f64| {
            let streams = Arc::clone(&next_streams);
            async move {
                match streams.next(id as u64).await {
                    crate::text_stream::StreamItem::Value(value) => {
                        serde_json::json!({ "value": value })
                    }
                    crate::text_stream::StreamItem::Error(error) => {
                        serde_json::json!({ "error": error })
                    }
                    crate::text_stream::StreamItem::Done => {
                        serde_json::json!({ "done": true })
                    }
                }
                .to_string()
            }
        }),
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcStreamNextHost", next_host)
        .map_err(|err| JsFailure::from_js(ctx, err))?;

    let close_streams = Arc::clone(&streams);
    let close_host = Function::new(ctx.clone(), move |id: f64| {
        close_streams.close(id as u64);
    })
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcStreamCloseHost", close_host)
        .map_err(|err| JsFailure::from_js(ctx, err))?;

    let send_streams = Arc::clone(&streams);
    let send_host = Function::new(
        ctx.clone(),
        Async(move |id: f64, text: std::string::String| {
            let streams = Arc::clone(&send_streams);
            async move {
                match streams.send(id as u64, text).await {
                    Ok(()) => "{}".to_string(),
                    Err(error) => serde_json::json!({ "error": error }).to_string(),
                }
            }
        }),
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcStreamSendHost", send_host)
        .map_err(|err| JsFailure::from_js(ctx, err))
}

/// Install the synchronous and asynchronous shell hosts behind the
/// `exec*` / `spawn*` facades. Both fail closed when shell execution is
/// disabled, so a missing setting can never be bypassed by calling the
/// host directly.
pub(super) fn install_exec_hosts(
    ctx: &Ctx<'_>,
    enabled: bool,
    script_timeout: Duration,
) -> std::result::Result<(), JsFailure> {
    let sync_host = Function::new(
        ctx.clone(),
        move |op: std::string::String, args: std::string::String| -> std::string::String {
            if !enabled {
                return crate::shell::disabled_envelope().to_string();
            }
            let envelope = match crate::shell::parse(&op, &args) {
                Ok(request) => {
                    let result = tokio::task::block_in_place(|| {
                        tokio::runtime::Handle::current()
                            .block_on(crate::shell::execute(request, script_timeout))
                    });
                    crate::shell::envelope(&result)
                }
                Err(error) => serde_json::json!({ "error": error }),
            };
            envelope.to_string()
        },
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcExecSyncHost", sync_host)
        .map_err(|err| JsFailure::from_js(ctx, err))?;

    let async_host = Function::new(
        ctx.clone(),
        Async(
            move |op: std::string::String, args: std::string::String| async move {
                if !enabled {
                    return crate::shell::disabled_envelope().to_string();
                }
                let envelope = match crate::shell::parse(&op, &args) {
                    Ok(request) => crate::shell::envelope(
                        &crate::shell::execute(request, script_timeout).await,
                    ),
                    Err(error) => serde_json::json!({ "error": error }),
                };
                envelope.to_string()
            },
        ),
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcExecAsyncHost", async_host)
        .map_err(|err| JsFailure::from_js(ctx, err))
}

/// Install the synchronous `__httpcParseHTML(html)` host used by the
/// `DOMParser` facade. Returns `{document}` or `{error}`.
pub(super) fn install_html_host(ctx: &Ctx<'_>) -> std::result::Result<(), JsFailure> {
    let host = Function::new(
        ctx.clone(),
        |html: std::string::String| -> std::string::String {
            match crate::dom::parse_html(&html) {
                Ok(document) => serde_json::json!({ "document": document }).to_string(),
                Err(error) => serde_json::json!({ "error": error }).to_string(),
            }
        },
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcParseHTML", host)
        .map_err(|err| JsFailure::from_js(ctx, err))
}

/// Install the synchronous `__httpcParseXML(xml)` host used by the
/// `DOMParser` facade. Returns `{document}` or `{error}`.
pub(super) fn install_dom_host(ctx: &Ctx<'_>) -> std::result::Result<(), JsFailure> {
    let host = Function::new(
        ctx.clone(),
        |xml: std::string::String| -> std::string::String {
            match crate::dom::parse_xml(&xml) {
                Ok(document) => serde_json::json!({ "document": document }).to_string(),
                Err(error) => serde_json::json!({ "error": error }).to_string(),
            }
        },
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcParseXML", host)
        .map_err(|err| JsFailure::from_js(ctx, err))
}

/// Install the synchronous `__httpcXPath(xml, expression)` host used by
/// the `xpath()` script helper. Returns a JSON `{value}` or `{error}`.
pub(super) fn install_xpath_host(ctx: &Ctx<'_>) -> std::result::Result<(), JsFailure> {
    let host = Function::new(
        ctx.clone(),
        |xml: std::string::String, expression: std::string::String| -> std::string::String {
            match crate::xpath::evaluate(&xml, &expression) {
                Ok(value) => serde_json::json!({ "value": value.to_json() }).to_string(),
                Err(error) => serde_json::json!({ "error": error }).to_string(),
            }
        },
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcXPath", host)
        .map_err(|err| JsFailure::from_js(ctx, err))
}

pub(super) fn install_log_host(
    ctx: &Ctx<'_>,
    logs: Arc<Mutex<Vec<ScriptLog>>>,
) -> std::result::Result<(), JsFailure> {
    let host = Function::new(
        ctx.clone(),
        move |level: std::string::String,
              message: std::string::String,
              context: Option<std::string::String>| {
            let (file, phase, line, column) = context
                .and_then(|json| {
                    let value: JsonValue = serde_json::from_str(&json).ok()?;
                    let object = value.as_object()?;
                    Some((
                        object.get("file")?.as_str()?.to_string(),
                        object.get("phase")?.as_str()?.to_string(),
                        object.get("line").and_then(JsonValue::as_u64),
                        object.get("column").and_then(JsonValue::as_u64),
                    ))
                })
                .map_or((None, None, None, None), |(file, phase, line, column)| {
                    (
                        Some(file),
                        Some(phase),
                        // u64 → u32: line/columns are tiny; `as` keeps
                        // the truncation local to this parse.
                        line.map(|n| n as u32),
                        column.map(|n| n as u32),
                    )
                });
            logs.lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(ScriptLog {
                    level,
                    message,
                    file,
                    phase,
                    line,
                    column,
                });
        },
    )
    .map_err(|err| JsFailure::from_js(ctx, err))?;
    ctx.globals()
        .set("__httpcLog", host)
        .map_err(|err| JsFailure::from_js(ctx, err))
}
