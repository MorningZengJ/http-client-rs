//! JS-visible object shapes for interceptor hooks and the conversion
//! rules back into [`HttpRequest`] / [`ExecResponse`].
//!
//! Hooks receive plain JSON objects —
//! `{name, method, url, headers, body}` for requests and
//! `{status, reason, url, headers, body, elapsedMs}` for responses.
//! Conversions here only apply fields the script actually changed
//! (an unchanged value compares equal and keeps the original Rust
//! field byte-for-byte), and every changed value is validated so a
//! bad mutation blocks the run with the interceptor file name
//! attached instead of being silently coerced.

use std::path::Path;

use indexmap::IndexMap;
use indexmap::map::Entry;
use reqwest::header::{HeaderName, HeaderValue};
use reqwest::{Method, Url};
use serde_json::{Map, Value};

use crate::error::{HttpcError, Result};
use crate::exec::ExecResponse;
use crate::parser::{HttpRequest, RequestFlags};

/// Blocking error for anything a script did wrong. `message` starts
/// with the phase (`onRequest`, `onResponse`, …) so the final
/// `interceptor <file> failed: <message>` reads top-down; `phase` is
/// repeated as a structured field for programmatic consumers.
pub(crate) fn error(file: &Path, phase: &str, message: impl Into<String>) -> HttpcError {
    HttpcError::Interceptor {
        file: file.to_path_buf(),
        message: message.into(),
        phase: Some(phase.to_string()),
        position: None,
        stack: Vec::new(),
    }
}

/// JSON kind name for a [`Value`], in serde `invalid type` style.
/// Validation messages report the kind only — never the value — so
/// response bodies and header values (sensitive or huge) are never
/// echoed into the error.
fn json_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// `` `field` must be {expected} (got {kind}) `` — the canonical type
/// error text. `expected` is the human phrase already in use for the
/// field, e.g. "a string" or "a string or null".
fn type_error(field: &str, expected: &str, got: &Value) -> String {
    format!("`{field}` must be {expected} (got {})", json_kind(got))
}

/// Fix hint appended to `body` type errors: hooks see the raw text,
/// so values parsed from it must be stringified back.
const BODY_HINT: &str =
    "hooks receive `body` as raw text — write parsed values back with JSON.stringify";

/// Headers as a plain object: duplicate names are joined with `", "`,
/// except `set-cookie` which is joined with `"\n"` (split back on the
/// way in — header values cannot contain raw newlines, so the round
/// trip is lossless). The first-seen spelling of a name is kept.
/// Also re-used for the headers exposed by the in-script `fetch()`.
///
/// One lowercase index makes the merge O(n) instead of scanning the
/// growing map for every header.
pub(crate) fn headers_to_map(headers: &[(String, String)]) -> Map<String, Value> {
    let mut merged: IndexMap<String, (String, String)> = IndexMap::new();
    for (name, value) in headers {
        let separator = if name.eq_ignore_ascii_case("set-cookie") {
            "\n"
        } else {
            ", "
        };
        match merged.entry(name.to_ascii_lowercase()) {
            Entry::Occupied(mut entry) => {
                let (_, current) = entry.get_mut();
                current.push_str(separator);
                current.push_str(value);
            }
            Entry::Vacant(entry) => {
                entry.insert((name.clone(), value.clone()));
            }
        }
    }
    merged
        .into_iter()
        .map(|(_, (name, value))| (name, Value::String(value)))
        .collect()
}

/// Validate a script-provided headers object into header pairs. Bare
/// error messages (no phase/file attribution): [`headers_from_value`]
/// and the `resendRequest` fresh parser wrap them for their callers.
fn headers_from_value_str(value: &Value) -> std::result::Result<Vec<(String, String)>, String> {
    let Some(obj) = value.as_object() else {
        return Err(type_error(
            "headers",
            "an object mapping names to strings",
            value,
        ));
    };
    let mut headers = Vec::with_capacity(obj.len());
    for (name, val) in obj {
        let text = val
            .as_str()
            .ok_or_else(|| format!("header {name:?} must be a string (got {})", json_kind(val)))?;
        HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| format!("invalid header name {name:?}"))?;
        if name.eq_ignore_ascii_case("set-cookie") {
            // Joined with "\n" on the way in — split back into pairs.
            for part in text.split('\n') {
                HeaderValue::from_str(part)
                    .map_err(|err| format!("invalid value for header {name:?}: {err}"))?;
                headers.push((name.clone(), part.to_string()));
            }
        } else {
            HeaderValue::from_str(text)
                .map_err(|err| format!("invalid value for header {name:?}: {err}"))?;
            headers.push((name.clone(), text.to_string()));
        }
    }
    Ok(headers)
}

fn headers_from_value(value: &Value, file: &Path, phase: &str) -> Result<Vec<(String, String)>> {
    headers_from_value_str(value)
        .map_err(|message| error(file, phase, format!("{phase}: {message}")))
}

/// The request object a hook sees.
pub(crate) fn request_to_value(request: &HttpRequest) -> Value {
    let mut map = Map::new();
    map.insert(
        "name".into(),
        match &request.name {
            Some(name) => Value::String(name.clone()),
            None => Value::Null,
        },
    );
    map.insert("method".into(), Value::String(request.method.clone()));
    map.insert("url".into(), Value::String(request.url.clone()));
    map.insert(
        "headers".into(),
        Value::Object(headers_to_map(&request.headers)),
    );
    map.insert(
        "body".into(),
        match &request.body {
            Some(body) => Value::String(body.clone()),
            None => Value::Null,
        },
    );
    Value::Object(map)
}

/// Apply a hook's (possibly mutated) object onto the original
/// request. `baseline` is the object the hook received (built once by
/// [`request_to_value`]); only fields that differ from it are
/// replaced, so unchanged fields keep the original Rust value
/// (untouched duplicate headers stay unjoined, untouched binary-safe
/// data is never round-tripped). An unchanged object returns the
/// original request without rebuilding it.
pub(crate) fn request_from_value(
    value: &Value,
    original: &HttpRequest,
    baseline: &Value,
    file: &Path,
    phase: &str,
) -> Result<HttpRequest> {
    let Some(obj) = value.as_object() else {
        return Err(error(
            file,
            phase,
            format!(
                "{phase}: expected a plain object request value (got {})",
                json_kind(value)
            ),
        ));
    };
    if value == baseline {
        return Ok(original.clone());
    }
    let mut result = original.clone();
    for (key, val) in obj {
        if baseline.get(key) == Some(val) {
            continue;
        }
        match key.as_str() {
            "name" => {
                result.name = match val {
                    Value::Null => None,
                    Value::String(name) => Some(name.clone()),
                    _ => {
                        return Err(error(
                            file,
                            phase,
                            format!("{phase}: {}", type_error("name", "a string or null", val)),
                        ));
                    }
                };
            }
            "method" => {
                let text = val.as_str().ok_or_else(|| {
                    error(
                        file,
                        phase,
                        format!("{phase}: {}", type_error("method", "a string", val)),
                    )
                })?;
                Method::from_bytes(text.as_bytes())
                    .map_err(|_| error(file, phase, format!("{phase}: invalid method {text:?}")))?;
                result.method = text.to_string();
            }
            "url" => {
                let text = val.as_str().ok_or_else(|| {
                    error(
                        file,
                        phase,
                        format!("{phase}: {}", type_error("url", "a string", val)),
                    )
                })?;
                Url::parse(text).map_err(|err| {
                    error(file, phase, format!("{phase}: invalid url {text:?}: {err}"))
                })?;
                result.url = text.to_string();
            }
            "headers" => {
                result.headers = headers_from_value(val, file, phase)?;
            }
            "body" => {
                result.body = match val {
                    Value::Null => None,
                    Value::String(body) => Some(body.clone()),
                    _ => {
                        return Err(error(
                            file,
                            phase,
                            format!(
                                "{phase}: {}; {}",
                                type_error("body", "a string or null", val),
                                BODY_HINT
                            ),
                        ));
                    }
                };
            }
            // Unknown keys are ignored: hooks only see the documented
            // fields, and extra properties are not an error.
            _ => {}
        }
    }
    Ok(result)
}

/// Build a complete [`HttpRequest`] from a script-provided object (the
/// `resendRequest` global). Unlike [`request_from_value`] there is no
/// original baseline: `method` and `url` are required non-empty
/// strings; `name` / `headers` / `body` are optional; unknown keys are
/// ignored. Errors are bare strings — the engine wraps them in the
/// `resendRequest:` envelope error.
pub(crate) fn request_from_value_fresh(value: &Value) -> std::result::Result<HttpRequest, String> {
    let Some(obj) = value.as_object() else {
        return Err(format!(
            "request must be a plain object (got {})",
            json_kind(value)
        ));
    };
    let method = match obj.get("method") {
        None => return Err("`method` is required".to_string()),
        Some(Value::String(text)) if !text.is_empty() => {
            Method::from_bytes(text.as_bytes()).map_err(|_| format!("invalid method {text:?}"))?;
            text.clone()
        }
        Some(Value::String(_)) => return Err("`method` must be a non-empty string".to_string()),
        Some(val) => return Err(type_error("method", "a string", val)),
    };
    let url = match obj.get("url") {
        None => return Err("`url` is required".to_string()),
        Some(Value::String(text)) if !text.is_empty() => {
            Url::parse(text).map_err(|err| format!("invalid url {text:?}: {err}"))?;
            text.clone()
        }
        Some(Value::String(_)) => return Err("`url` must be a non-empty string".to_string()),
        Some(val) => return Err(type_error("url", "a string", val)),
    };
    let name = match obj.get("name") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(name.clone()),
        Some(val) => return Err(type_error("name", "a string or null", val)),
    };
    let headers = match obj.get("headers") {
        None => Vec::new(),
        Some(value) => headers_from_value_str(value)?,
    };
    let body = match obj.get("body") {
        None | Some(Value::Null) => None,
        Some(Value::String(body)) => Some(body.clone()),
        Some(val) => {
            return Err(format!(
                "{}; {}",
                type_error("body", "a string or null", val),
                BODY_HINT
            ));
        }
    };
    Ok(HttpRequest {
        name,
        method,
        url,
        headers,
        body,
        line: 1,
        flags: RequestFlags::default(),
        save_targets: Vec::new(),
        extract: Vec::new(),
        version: None,
        timeout: None,
        connection_timeout: None,
        proxy: None,
        pre_scripts: Vec::new(),
        response_scripts: Vec::new(),
    })
}

/// The response object a hook sees. `elapsedMs` is informational.
pub(crate) fn response_to_value(response: &ExecResponse) -> Value {
    let mut map = Map::new();
    map.insert("status".into(), Value::from(response.status));
    map.insert("reason".into(), Value::String(response.reason.clone()));
    map.insert("url".into(), Value::String(response.url.clone()));
    map.insert(
        "headers".into(),
        Value::Object(headers_to_map(&response.headers)),
    );
    map.insert(
        "body".into(),
        Value::String(String::from_utf8_lossy(&response.body).into_owned()),
    );
    map.insert(
        "elapsedMs".into(),
        Value::from(response.elapsed.as_millis() as u64),
    );
    Value::Object(map)
}

/// Apply a hook's (possibly mutated) object onto the original
/// response. `baseline` is the object the hook received (built once
/// by [`response_to_value`]). `elapsedMs` is read-only — the script's
/// value is never taken. The body keeps the original raw bytes
/// whenever the hook did not actually change the text; a changed body
/// re-encodes from the (lossy) string, which is the documented
/// limitation for non-UTF-8 payloads the script rewrites.
pub(crate) fn response_from_value(
    value: &Value,
    original: &ExecResponse,
    baseline: &Value,
    file: &Path,
    phase: &str,
) -> Result<ExecResponse> {
    let Some(obj) = value.as_object() else {
        return Err(error(
            file,
            phase,
            format!(
                "{phase}: expected a plain object response value (got {})",
                json_kind(value)
            ),
        ));
    };
    if value == baseline {
        return Ok(original.clone());
    }
    let mut result = original.clone();
    for (key, val) in obj {
        if baseline.get(key) == Some(val) {
            continue;
        }
        match key.as_str() {
            "status" => {
                let number = val.as_number().ok_or_else(|| {
                    error(
                        file,
                        phase,
                        format!("{phase}: {}", type_error("status", "an integer", val)),
                    )
                })?;
                let number = number.as_u64().ok_or_else(|| {
                    error(
                        file,
                        phase,
                        format!(
                            "{phase}: `status` must be an integer between 0 and 65535 (got number {number})"
                        ),
                    )
                })?;
                result.status = u16::try_from(number).map_err(|_| {
                    error(
                        file,
                        phase,
                        format!("{phase}: `status` out of range: {number}"),
                    )
                })?;
            }
            "reason" => {
                result.reason = val
                    .as_str()
                    .ok_or_else(|| {
                        error(
                            file,
                            phase,
                            format!("{phase}: {}", type_error("reason", "a string", val)),
                        )
                    })?
                    .to_string();
            }
            "url" => {
                result.url = val
                    .as_str()
                    .ok_or_else(|| {
                        error(
                            file,
                            phase,
                            format!("{phase}: {}", type_error("url", "a string", val)),
                        )
                    })?
                    .to_string();
            }
            "headers" => {
                result.headers = headers_from_value(val, file, phase)?;
            }
            "body" => {
                let text = val.as_str().ok_or_else(|| {
                    error(
                        file,
                        phase,
                        format!(
                            "{phase}: {}; {}",
                            type_error("body", "a string", val),
                            BODY_HINT
                        ),
                    )
                })?;
                let unchanged = baseline.get("body").and_then(Value::as_str) == Some(text);
                result.body = if unchanged {
                    // Untouched (or rewritten identically): keep the
                    // exact original bytes, even for binary payloads.
                    original.body.clone()
                } else {
                    text.as_bytes().to_vec()
                };
            }
            // `elapsedMs` is read-only and any other key is ignored.
            _ => {}
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn request() -> HttpRequest {
        HttpRequest {
            name: Some("demo".into()),
            method: "GET".into(),
            url: "http://a.test/x".into(),
            headers: vec![
                ("Accept".into(), "application/json".into()),
                ("X-Tag".into(), "one".into()),
                ("X-Tag".into(), "two".into()),
                ("Set-Cookie".into(), "a=1".into()),
                ("Set-Cookie".into(), "b=2".into()),
            ],
            body: None,
            line: 1,
            flags: Default::default(),
            save_targets: vec![],
            extract: vec![],
            version: None,
            timeout: None,
            connection_timeout: None,
            proxy: None,
            pre_scripts: Vec::new(),
            response_scripts: Vec::new(),
        }
    }

    fn response_with(body: Vec<u8>) -> ExecResponse {
        ExecResponse {
            status: 200,
            reason: "OK".into(),
            url: "http://a.test/x".into(),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body,
            elapsed: Duration::from_millis(12),
        }
    }

    #[test]
    fn headers_join_and_split_are_lossless_for_set_cookie() {
        let request = request();
        let value = request_to_value(&request);
        let headers = value.get("headers").unwrap();
        assert_eq!(
            headers.get("X-Tag").and_then(Value::as_str),
            Some("one, two"),
            "duplicates join with ', '"
        );
        assert_eq!(
            headers.get("Set-Cookie").and_then(Value::as_str),
            Some("a=1\nb=2"),
            "set-cookie joins with newline"
        );

        let back = request_from_value(
            &value,
            &request,
            &value,
            Path::new("a.interceptor.js"),
            "onRequest",
        )
        .expect("round trip");
        assert_eq!(
            back.headers, request.headers,
            "set-cookie splits back to pairs"
        );
    }

    #[test]
    fn unchanged_value_keeps_original_fields() {
        let request = request();
        let value = request_to_value(&request);
        let back = request_from_value(
            &value,
            &request,
            &value,
            Path::new("a.interceptor.js"),
            "onRequest",
        )
        .unwrap();
        assert_eq!(
            back.headers, request.headers,
            "duplicate headers stay unjoined"
        );
        assert_eq!(back.method, "GET");
    }

    #[test]
    fn changed_fields_replace_and_bad_types_block() {
        let request = request();
        let baseline = request_to_value(&request);
        let mut value = baseline.clone();
        value["method"] = json_str("POST");
        value["headers"]["Authorization"] = json_str("Bearer t");
        let back = request_from_value(
            &value,
            &request,
            &baseline,
            Path::new("a.interceptor.js"),
            "onRequest",
        )
        .unwrap();
        assert_eq!(back.method, "POST");
        assert!(
            back.headers
                .iter()
                .any(|(k, v)| k == "Authorization" && v == "Bearer t"),
            "added header lands in the request"
        );
        // The headers object as a whole was rewritten, so it comes back
        // through the documented plain-object representation: duplicate
        // names joined with ", ", set-cookie pairs split back out.
        assert_eq!(
            back.headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("X-Tag"))
                .count(),
            1
        );
        assert!(
            back.headers
                .iter()
                .any(|(k, v)| k == "X-Tag" && v == "one, two")
        );
        assert_eq!(
            back.headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("Set-Cookie"))
                .count(),
            2,
            "set-cookie pairs survive the round trip"
        );

        let baseline = request_to_value(&request);
        let mut bad = baseline.clone();
        bad["method"] = Value::from(42);
        let err = request_from_value(
            &bad,
            &request,
            &baseline,
            Path::new("a.interceptor.js"),
            "onRequest",
        )
        .expect_err("method: 42 must block");
        assert!(
            err.to_string().contains("onRequest"),
            "phase in message: {err}"
        );
        assert!(
            err.to_string().contains("(got number)"),
            "actual kind: {err}"
        );

        let baseline = request_to_value(&request);
        let mut bad_url = baseline.clone();
        bad_url["url"] = json_str("not a url");
        let err = request_from_value(
            &bad_url,
            &request,
            &baseline,
            Path::new("a.interceptor.js"),
            "onRequest",
        )
        .expect_err("invalid url must block");
        assert!(err.to_string().contains("invalid url"), "{err}");
    }

    #[test]
    fn response_body_keeps_raw_bytes_until_actually_changed() {
        // Invalid UTF-8: lossy text is what the hook sees.
        let response = response_with(vec![0xff, 0xfe, b'{', b'}']);
        let value = response_to_value(&response);
        assert!(value["body"].as_str().unwrap().contains('\u{fffd}'));

        // Hook only touches status: original bytes must survive.
        let mut touched = value.clone();
        touched["status"] = Value::from(404);
        let back = response_from_value(
            &touched,
            &response,
            &value,
            Path::new("a.interceptor.js"),
            "onResponse",
        )
        .unwrap();
        assert_eq!(back.status, 404);
        assert_eq!(back.body, response.body, "untouched body keeps raw bytes");

        // Hook rewrites the body: re-encoded from the string.
        let mut rewritten = value.clone();
        rewritten["body"] = json_str("[]");
        let back = response_from_value(
            &rewritten,
            &response,
            &value,
            Path::new("a.interceptor.js"),
            "onResponse",
        )
        .unwrap();
        assert_eq!(back.body, b"[]".to_vec());
    }

    #[test]
    fn elapsed_ms_is_read_only_and_status_validated() {
        let response = response_with(b"ok".to_vec());
        let baseline = response_to_value(&response);
        let mut value = baseline.clone();
        value["elapsedMs"] = Value::from(999_999);
        let back = response_from_value(
            &value,
            &response,
            &baseline,
            Path::new("a.interceptor.js"),
            "onResponse",
        )
        .unwrap();
        assert_eq!(back.elapsed, response.elapsed, "script cannot forge timing");

        let mut bad = baseline.clone();
        bad["status"] = json_str("200");
        let err = response_from_value(
            &bad,
            &response,
            &baseline,
            Path::new("a.interceptor.js"),
            "onResponse",
        )
        .expect_err("status must be an integer");
        assert!(
            err.to_string().contains("must be an integer (got string)"),
            "actual kind: {err}"
        );
    }

    #[test]
    fn fresh_request_builds_minimal_and_full_objects() {
        let value = serde_json::json!({ "method": "POST", "url": "http://a.test/x" });
        let request = request_from_value_fresh(&value).expect("minimal object builds");
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "http://a.test/x");
        assert!(request.headers.is_empty());
        assert_eq!(request.name, None);
        assert_eq!(request.body, None);
        assert!(
            request.save_targets.is_empty() && request.extract.is_empty(),
            "side-effect free by construction"
        );
        assert!(!request.flags.no_redirect);

        let value = serde_json::json!({
            "method": "GET",
            "url": "http://a.test/y",
            "name": "demo",
            "headers": { "X-Tag": "one", "Set-Cookie": "a=1\nb=2" },
            "body": "hello",
            "status": 200, // unknown keys ignored
            "elapsedMs": 1,
        });
        let request = request_from_value_fresh(&value).expect("full object builds");
        assert_eq!(request.name.as_deref(), Some("demo"));
        assert_eq!(request.body.as_deref(), Some("hello"));
        let mut headers = request.headers.clone();
        headers.sort();
        assert_eq!(
            headers,
            vec![
                ("Set-Cookie".into(), "a=1".into()),
                ("Set-Cookie".into(), "b=2".into()),
                ("X-Tag".into(), "one".into()),
            ],
            "set-cookie pairs split back out"
        );
    }

    #[test]
    fn fresh_request_rejects_bad_shapes() {
        let cases: &[(&str, serde_json::Value, &str)] = &[
            (
                "not an object",
                serde_json::json!(42),
                "request must be a plain object",
            ),
            (
                "missing method",
                serde_json::json!({ "url": "http://a.test/x" }),
                "`method` is required",
            ),
            (
                "missing url",
                serde_json::json!({ "method": "GET" }),
                "`url` is required",
            ),
            (
                "method wrong type",
                serde_json::json!({ "method": 42, "url": "http://a.test/x" }),
                "`method` must be a string (got number)",
            ),
            (
                "method empty",
                serde_json::json!({ "method": "", "url": "http://a.test/x" }),
                "`method` must be a non-empty string",
            ),
            (
                "method invalid",
                serde_json::json!({ "method": "G ET", "url": "http://a.test/x" }),
                "invalid method",
            ),
            (
                "url wrong type",
                serde_json::json!({ "method": "GET", "url": 42 }),
                "`url` must be a string (got number)",
            ),
            (
                "url invalid",
                serde_json::json!({ "method": "GET", "url": "not a url" }),
                "invalid url",
            ),
            (
                "headers not an object",
                serde_json::json!({ "method": "GET", "url": "http://a.test/x", "headers": null }),
                "`headers` must be an object mapping names to strings (got null)",
            ),
            (
                "header bad name",
                serde_json::json!({ "method": "GET", "url": "http://a.test/x", "headers": { "Bad Name": "x" } }),
                "invalid header name",
            ),
            (
                "body wrong type",
                serde_json::json!({ "method": "GET", "url": "http://a.test/x", "body": 42 }),
                "`body` must be a string or null (got number)",
            ),
            (
                "name wrong type",
                serde_json::json!({ "method": "GET", "url": "http://a.test/x", "name": 42 }),
                "`name` must be a string or null (got number)",
            ),
        ];
        for (label, value, expected) in cases {
            let err = request_from_value_fresh(value).expect_err(label);
            assert!(
                err.contains(expected),
                "{label}: expected {expected:?} in {err:?}"
            );
        }
    }

    #[test]
    fn validation_errors_carry_actual_json_kind() {
        // Request side: every type error names the field, the expected
        // type, and the kind of the value the hook actually provided.
        let request = request();
        let baseline = request_to_value(&request);

        let mut bad = baseline.clone();
        bad["name"] = Value::Bool(true);
        let err = request_from_value(
            &bad,
            &request,
            &baseline,
            Path::new("a.interceptor.js"),
            "onRequest",
        )
        .expect_err("name: boolean blocks");
        let text = err.to_string();
        assert!(text.contains("onRequest"), "{text}");
        assert!(
            text.contains("`name` must be a string or null (got boolean)"),
            "{text}"
        );

        // Body errors carry the raw-text hint, never the value itself.
        let mut bad = baseline.clone();
        bad["body"] = Value::Number(42.into());
        let err = request_from_value(
            &bad,
            &request,
            &baseline,
            Path::new("a.interceptor.js"),
            "onRequest",
        )
        .expect_err("body: number blocks");
        let text = err.to_string();
        assert!(
            text.contains("`body` must be a string or null (got number)"),
            "{text}"
        );
        assert!(text.contains("JSON.stringify"), "hint present: {text}");

        // Header values report the offending kind.
        let mut bad = baseline.clone();
        bad["headers"]["X-Tag"] = Value::Number(7.into());
        let err = request_from_value(
            &bad,
            &request,
            &baseline,
            Path::new("a.interceptor.js"),
            "onRequest",
        )
        .expect_err("header: number blocks");
        assert!(
            err.to_string()
                .contains("header \"X-Tag\" must be a string (got number)"),
            "{err}"
        );

        // Response side: status distinguishes "wrong kind" from a
        // number that is not a valid status.
        let response = response_with(b"{\"old\":1}".to_vec());
        let baseline = response_to_value(&response);

        let mut bad = baseline.clone();
        bad["status"] = Value::Number((-1).into());
        let err = response_from_value(
            &bad,
            &response,
            &baseline,
            Path::new("a.interceptor.js"),
            "onResponse",
        )
        .expect_err("status: -1 blocks");
        let text = err.to_string();
        assert!(text.contains("between 0 and 65535"), "{text}");
        assert!(text.contains("(got number -1)"), "{text}");

        let mut bad = baseline.clone();
        bad["status"] = json_str("200");
        let err = response_from_value(
            &bad,
            &response,
            &baseline,
            Path::new("a.interceptor.js"),
            "onResponse",
        )
        .expect_err("status: string blocks");
        assert!(
            err.to_string()
                .contains("`status` must be an integer (got string)"),
            "{err}"
        );

        let mut bad = baseline.clone();
        bad["reason"] = Value::Null;
        let err = response_from_value(
            &bad,
            &response,
            &baseline,
            Path::new("a.interceptor.js"),
            "onResponse",
        )
        .expect_err("reason: null blocks");
        assert!(
            err.to_string()
                .contains("`reason` must be a string (got null)"),
            "{err}"
        );

        let mut bad = baseline.clone();
        bad["body"] = serde_json::json!({ "token": "ABC" });
        let err = response_from_value(
            &bad,
            &response,
            &baseline,
            Path::new("a.interceptor.js"),
            "onResponse",
        )
        .expect_err("body: object blocks");
        let text = err.to_string();
        assert!(
            text.contains("`body` must be a string (got object)"),
            "{text}"
        );
        assert!(text.contains("JSON.stringify"), "hint present: {text}");
    }

    fn json_str(text: &str) -> Value {
        Value::String(text.to_string())
    }
}
