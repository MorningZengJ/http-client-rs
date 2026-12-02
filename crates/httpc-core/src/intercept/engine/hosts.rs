//! In-script host functions: `fetch`, `runRequest`, `resendRequest`,
//! and the `console.*` log sink.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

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
