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

use reqwest::header::{HeaderName, HeaderValue};
use reqwest::{Method, Url};
use serde_json::{Map, Value};

use crate::error::{HttpcError, Result};
use crate::exec::ExecResponse;
use crate::parser::HttpRequest;

/// Blocking error for anything a script did wrong. `message` starts
/// with the phase (`onRequest`, `onResponse`, …) so the final
/// `interceptor <file> failed: <message>` reads top-down.
pub(crate) fn error(file: &Path, message: impl Into<String>) -> HttpcError {
    HttpcError::Interceptor {
        file: file.to_path_buf(),
        message: message.into(),
    }
}

/// Headers as a plain object: duplicate names are joined with `", "`,
/// except `set-cookie` which is joined with `"\n"` (split back on the
/// way in — header values cannot contain raw newlines, so the round
/// trip is lossless). The first-seen spelling of a name is kept.
/// Also re-used for the headers exposed by the in-script `fetch()`.
pub(crate) fn headers_to_map(headers: &[(String, String)]) -> Map<String, Value> {
    let mut map = Map::new();
    for (name, value) in headers {
        let existing = map
            .keys()
            .find(|key| key.eq_ignore_ascii_case(name))
            .cloned();
        match existing {
            Some(key) => {
                let separator = if name.eq_ignore_ascii_case("set-cookie") {
                    "\n"
                } else {
                    ", "
                };
                let entry = map.get_mut(&key).expect("key just found");
                let current = entry.as_str().unwrap_or("");
                *entry = Value::String(format!("{current}{separator}{value}"));
            }
            None => {
                map.insert(name.clone(), Value::String(value.clone()));
            }
        }
    }
    map
}

fn headers_from_value(value: &Value, file: &Path, phase: &str) -> Result<Vec<(String, String)>> {
    let Some(obj) = value.as_object() else {
        return Err(error(
            file,
            format!("{phase}: `headers` must be an object mapping names to strings"),
        ));
    };
    let mut headers = Vec::with_capacity(obj.len());
    for (name, val) in obj {
        let text = val.as_str().ok_or_else(|| {
            error(file, format!("{phase}: header {name:?} must be a string"))
        })?;
        HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| error(file, format!("{phase}: invalid header name {name:?}")))?;
        if name.eq_ignore_ascii_case("set-cookie") {
            // Joined with "\n" on the way in — split back into pairs.
            for part in text.split('\n') {
                HeaderValue::from_str(part).map_err(|err| {
                    error(
                        file,
                        format!("{phase}: invalid value for header {name:?}: {err}"),
                    )
                })?;
                headers.push((name.clone(), part.to_string()));
            }
        } else {
            HeaderValue::from_str(text).map_err(|err| {
                error(
                    file,
                    format!("{phase}: invalid value for header {name:?}: {err}"),
                )
            })?;
            headers.push((name.clone(), text.to_string()));
        }
    }
    Ok(headers)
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
/// request. Only fields present in `value` **and** differing from the
/// original are replaced; unchanged fields keep the original Rust
/// value (so untouched duplicate headers stay unjoined, untouched
/// binary-safe data is never round-tripped).
pub(crate) fn request_from_value(
    value: &Value,
    original: &HttpRequest,
    file: &Path,
    phase: &str,
) -> Result<HttpRequest> {
    let Some(obj) = value.as_object() else {
        return Err(error(
            file,
            format!("{phase}: expected a plain object request value"),
        ));
    };
    let orig = request_to_value(original);
    let mut result = original.clone();
    for (key, val) in obj {
        if orig.get(key) == Some(val) {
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
                            format!("{phase}: `name` must be a string or null"),
                        ));
                    }
                };
            }
            "method" => {
                let text = val
                    .as_str()
                    .ok_or_else(|| error(file, format!("{phase}: `method` must be a string")))?;
                Method::from_bytes(text.as_bytes())
                    .map_err(|_| error(file, format!("{phase}: invalid method {text:?}")))?;
                result.method = text.to_string();
            }
            "url" => {
                let text = val
                    .as_str()
                    .ok_or_else(|| error(file, format!("{phase}: `url` must be a string")))?;
                Url::parse(text)
                    .map_err(|err| error(file, format!("{phase}: invalid url {text:?}: {err}")))?;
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
                            format!("{phase}: `body` must be a string or null"),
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
    map.insert("elapsedMs".into(), Value::from(response.elapsed.as_millis() as u64));
    Value::Object(map)
}

/// Apply a hook's (possibly mutated) object onto the original
/// response. `elapsedMs` is read-only — the script's value is never
/// taken. The body keeps the original raw bytes whenever the hook
/// did not actually change the text; a changed body re-encodes from
/// the (lossy) string, which is the documented limitation for
/// non-UTF-8 payloads the script rewrites.
pub(crate) fn response_from_value(
    value: &Value,
    original: &ExecResponse,
    file: &Path,
    phase: &str,
) -> Result<ExecResponse> {
    let Some(obj) = value.as_object() else {
        return Err(error(
            file,
            format!("{phase}: expected a plain object response value"),
        ));
    };
    let orig = response_to_value(original);
    let mut result = original.clone();
    for (key, val) in obj {
        if orig.get(key) == Some(val) {
            continue;
        }
        match key.as_str() {
            "status" => {
                let number = val.as_u64().ok_or_else(|| {
                    error(file, format!("{phase}: `status` must be an integer"))
                })?;
                result.status = u16::try_from(number).map_err(|_| {
                    error(file, format!("{phase}: `status` out of range: {number}"))
                })?;
            }
            "reason" => {
                result.reason = val.as_str().ok_or_else(|| {
                    error(file, format!("{phase}: `reason` must be a string"))
                })?.to_string();
            }
            "url" => {
                result.url = val
                    .as_str()
                    .ok_or_else(|| error(file, format!("{phase}: `url` must be a string")))?
                    .to_string();
            }
            "headers" => {
                result.headers = headers_from_value(val, file, phase)?;
            }
            "body" => {
                let text = val
                    .as_str()
                    .ok_or_else(|| error(file, format!("{phase}: `body` must be a string")))?;
                let original_text = String::from_utf8_lossy(&original.body);
                result.body = if text == original_text.as_ref() {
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

        let back = request_from_value(&value, &request, Path::new("a.interceptor.js"), "onRequest")
            .expect("round trip");
        assert_eq!(back.headers, request.headers, "set-cookie splits back to pairs");
    }

    #[test]
    fn unchanged_value_keeps_original_fields() {
        let request = request();
        let value = request_to_value(&request);
        let back = request_from_value(&value, &request, Path::new("a.interceptor.js"), "onRequest")
            .unwrap();
        assert_eq!(back.headers, request.headers, "duplicate headers stay unjoined");
        assert_eq!(back.method, "GET");
    }

    #[test]
    fn changed_fields_replace_and_bad_types_block() {
        let request = request();
        let mut value = request_to_value(&request);
        value["method"] = json_str("POST");
        value["headers"]["Authorization"] = json_str("Bearer t");
        let back = request_from_value(&value, &request, Path::new("a.interceptor.js"), "onRequest")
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
        assert!(back
            .headers
            .iter()
            .any(|(k, v)| k == "X-Tag" && v == "one, two"));
        assert_eq!(
            back.headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("Set-Cookie"))
                .count(),
            2,
            "set-cookie pairs survive the round trip"
        );

        let mut bad = request_to_value(&request);
        bad["method"] = Value::from(42);
        let err =
            request_from_value(&bad, &request, Path::new("a.interceptor.js"), "onRequest")
                .expect_err("method: 42 must block");
        assert!(err.to_string().contains("onRequest"), "phase in message: {err}");

        let mut bad_url = request_to_value(&request);
        bad_url["url"] = json_str("not a url");
        let err =
            request_from_value(&bad_url, &request, Path::new("a.interceptor.js"), "onRequest")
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
        let back =
            response_from_value(&touched, &response, Path::new("a.interceptor.js"), "onResponse")
                .unwrap();
        assert_eq!(back.status, 404);
        assert_eq!(back.body, response.body, "untouched body keeps raw bytes");

        // Hook rewrites the body: re-encoded from the string.
        let mut rewritten = value;
        rewritten["body"] = json_str("[]");
        let back =
            response_from_value(&rewritten, &response, Path::new("a.interceptor.js"), "onResponse")
                .unwrap();
        assert_eq!(back.body, b"[]".to_vec());
    }

    #[test]
    fn elapsed_ms_is_read_only_and_status_validated() {
        let response = response_with(b"ok".to_vec());
        let mut value = response_to_value(&response);
        value["elapsedMs"] = Value::from(999_999);
        let back =
            response_from_value(&value, &response, Path::new("a.interceptor.js"), "onResponse")
                .unwrap();
        assert_eq!(back.elapsed, response.elapsed, "script cannot forge timing");

        let mut bad = response_to_value(&response);
        bad["status"] = json_str("200");
        let err =
            response_from_value(&bad, &response, Path::new("a.interceptor.js"), "onResponse")
                .expect_err("status must be an integer");
        assert!(err.to_string().contains("must be an integer"), "{err}");
    }

    fn json_str(text: &str) -> Value {
        Value::String(text.to_string())
    }
}
