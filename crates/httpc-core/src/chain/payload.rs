use serde_json::Value as JsonValue;

use crate::ScriptGlobals;
use crate::exec::ExecResponse;
use crate::parser::{HttpFile, HttpRequest};
use crate::vars::VarMap;

use super::{IterationRun, ResponseView, ScriptPayloadData};

/// Snapshot the `.http` request, the resolved request, the response, and
/// the environment/global variables for the IDEA handler-script API.
pub(crate) fn script_payload(
    file: &HttpFile,
    request: &HttpRequest,
    resolved: &HttpRequest,
    response: &ExecResponse,
    data: &ScriptPayloadData<'_>,
) -> JsonValue {
    let environment = data.environment;
    let globals = data.globals;
    let request_vars = data.request_vars;
    let iteration = data.iteration;
    let (mime_type, charset) = content_type_parts(response);
    let body_type =
        if mime_type == "application/xml" || mime_type == "text/xml" || mime_type.ends_with("+xml")
        {
            "xml"
        } else if mime_type == "text/html" {
            "html"
        } else if mime_type == "application/json" || mime_type.ends_with("+json") {
            "json"
        } else {
            "text"
        };
    // One decode/parse for both the typed body and `bodyText`.
    let view = ResponseView::new(response);
    let body = if body_type == "json"
        && let Ok(value) = view.json()
    {
        value.clone()
    } else {
        JsonValue::String(view.text().to_string())
    };
    let header_pairs = |pairs: &[(String, String)]| {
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
    };
    let variable_object = |vars: &VarMap| {
        JsonValue::Object(
            vars.iter()
                .map(|(name, value)| (name.clone(), JsonValue::String(value.clone())))
                .collect(),
        )
    };
    let iteration_index = iteration.map(|it| it.index).unwrap_or(0);
    let template_values: Vec<String> = iteration.map(|it| it.values.to_vec()).unwrap_or_default();
    serde_json::json!({
        "phase": "responseHandler",
        "file": file.path.to_string_lossy(),
        "lineOffset": 0,
        "iteration": iteration_index,
        "templateValues": template_values,
        "globals": variable_object(&globals.variables),
        "headers": header_pairs(&globals.headers),
        "requestVars": variable_object(request_vars),
        "fileVariables": file_variables_object(file),
        "environment": variable_object(environment),
        "streamId": data.stream_id,
        "request": {
            "name": request.name,
            "method": resolved.method,
            "url": resolved.url,
            "rawUrl": request.url,
            "headers": header_pairs(&resolved.headers),
            "body": resolved.body,
            "rawBody": request.body,
        },
        "response": {
            "status": response.status,
            "reason": response.reason,
            "body": body,
            "bodyType": body_type,
            "bodyText": view.text(),
            "headers": header_pairs(&response.headers),
            "contentType": {
                "mimeType": mime_type,
                "charset": charset,
            },
        },
    })
}

/// Snapshot for `< {% ... %}` scripts: the raw request plus a
/// best-effort substituted view using the variables known at this point.
pub(crate) fn pre_script_payload(
    file: &HttpFile,
    request: &HttpRequest,
    vars: &VarMap,
    environment: &VarMap,
    globals: &ScriptGlobals,
    iteration: Option<&IterationRun<'_>>,
) -> JsonValue {
    let substitute = |text: &str| crate::vars::substitute_known(text, vars);
    let header_pairs = JsonValue::Array(
        request
            .headers
            .iter()
            .map(|(name, value)| {
                JsonValue::Array(vec![
                    JsonValue::String(name.clone()),
                    JsonValue::String(substitute(value)),
                ])
            })
            .collect(),
    );
    let variable_object = |vars: &VarMap| {
        JsonValue::Object(
            vars.iter()
                .map(|(name, value)| (name.clone(), JsonValue::String(value.clone())))
                .collect(),
        )
    };
    let iteration_index = iteration.map(|it| it.index).unwrap_or(0);
    let template_values: Vec<String> = iteration.map(|it| it.values.to_vec()).unwrap_or_default();
    serde_json::json!({
        "phase": "preRequest",
        "file": file.path.to_string_lossy(),
        "lineOffset": 0,
        "iteration": iteration_index,
        "templateValues": template_values,
        "globals": variable_object(&globals.variables),
        "headers": JsonValue::Array(
            globals
                .headers
                .iter()
                .map(|(name, value)| {
                    JsonValue::Array(vec![
                        JsonValue::String(name.clone()),
                        JsonValue::String(value.clone()),
                    ])
                })
                .collect(),
        ),
        "requestVars": {},
        "fileVariables": file_variables_object(file),
        "environment": variable_object(environment),
        "request": {
            "name": request.name,
            "method": request.method,
            "url": substitute(&request.url),
            "rawUrl": request.url,
            "headers": header_pairs,
            "body": request.body.as_deref().map(substitute),
            "rawBody": request.body,
        },
    })
}

/// JSON object for a file's in-place `@name = value` definitions.
fn file_variables_object(file: &HttpFile) -> JsonValue {
    JsonValue::Object(
        file.file_variables
            .iter()
            .map(|(name, value)| (name.clone(), JsonValue::String(value.clone())))
            .collect(),
    )
}

/// Split a `Content-Type` header into lowercased MIME and optional
/// charset (quotes stripped).
fn content_type_parts(response: &ExecResponse) -> (String, Option<String>) {
    let raw = response.header("Content-Type").unwrap_or("");
    let mut parts = raw.split(';');
    let mime = parts.next().unwrap_or("").trim().to_ascii_lowercase();
    let charset = parts.find_map(|part| {
        part.trim()
            .strip_prefix("charset=")
            .map(|value| value.trim().trim_matches('"').to_string())
    });
    (mime, charset)
}
