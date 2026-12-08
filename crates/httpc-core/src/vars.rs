//! `{{variable}}` substitution, including IntelliJ-style dynamic
//! variables (`{{$timestamp}}`, `{{$random.uuid}}`, …).

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::error::HttpcError;
use crate::parser::HttpRequest;

/// Variable map used during substitution.
pub type VarMap = HashMap<String, String>;

/// `{{name}}` placeholder; names contain no braces. Compiled once per
/// process. Exposed for editor diagnostics ([`facade::editor`](crate::facade::editor)).
pub(crate) static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{([^{}]*)\}\}").expect("static regex is valid"));

/// Dynamic variables offered as editor completions:
/// `(label, insert_text, detail)`. Functions are inserted with `()` so
/// the caller can fill in arguments.
pub const DYNAMIC_COMPLETIONS: &[(&str, &str, &str)] = &[
    ("$uuid", "$uuid", "UUID-v4"),
    ("$random.uuid", "$random.uuid", "UUID-v4"),
    (
        "$timestamp",
        "$timestamp",
        "current UNIX timestamp (seconds)",
    ),
    (
        "$isoTimestamp",
        "$isoTimestamp",
        "current time, ISO-8601 UTC",
    ),
    ("$randomInt", "$randomInt", "random integer 0..1000"),
    (
        "$random.integer",
        "$random.integer()",
        "random integer in [from, to); no args: 0..1000",
    ),
    (
        "$random.float",
        "$random.float()",
        "random float in [from, to); no args: 0..1000",
    ),
    (
        "$random.alphabetic",
        "$random.alphabetic()",
        "random letters of the given length",
    ),
    (
        "$random.alphanumeric",
        "$random.alphanumeric()",
        "random letters/digits/_ of the given length",
    ),
    (
        "$random.hexadecimal",
        "$random.hexadecimal()",
        "random hex string of the given length",
    ),
    (
        "$historyFolder",
        "$historyFolder",
        "response history directory (next to the .http file)",
    ),
];

/// Failure modes for [`substitute`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubstError {
    /// No variable with this name exists (and it is not a known dynamic
    /// variable).
    Undefined(String),
    /// A dynamic variable was recognized but its arguments are malformed.
    InvalidDynamic { name: String, message: String },
}

/// Replace every `{{name}}` placeholder in `text`.
///
/// Lookup order for each placeholder:
/// 1. The provided `vars` map (so CLI/environment definitions can shadow
///    anything, including dynamic variables).
/// 2. Built-in dynamic variables starting with `$` (see
///    `resolve_dynamic`).
///
/// Names are looked up after trimming whitespace (`{{ name }}` works).
/// Unterminated `{{` sequences are left as-is. Substituted values are not
/// scanned again for placeholders.
///
/// The first substitution error aborts the call; placeholders after the
/// error may already have been expanded but the output is discarded.
pub fn substitute(text: &str, vars: &VarMap) -> std::result::Result<String, SubstError> {
    // `regex::Replacer` closures cannot return `Result`, so record the
    // first error here and surface it after the replacement pass.
    let mut first_error: Option<SubstError> = None;
    let replaced = PLACEHOLDER
        .replace_all(text, |caps: &Captures<'_>| {
            let name = caps[1].trim();
            match resolve_name(name, vars) {
                Ok(value) => value,
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                    // Keep the placeholder verbatim; the error is returned
                    // below and this intermediate output is discarded.
                    caps[0].to_string()
                }
            }
        })
        .into_owned();
    match first_error {
        Some(error) => Err(error),
        None => Ok(replaced),
    }
}

/// Replace the placeholders whose names are defined in `vars`, leaving
/// unknown placeholders and built-in dynamic names (`$…`) verbatim.
///
/// Editor previews use this instead of [`substitute`]: a missing variable
/// mid-edit must not hide the rest of the template, and dynamic values
/// (UUIDs, timestamps, random strings) would change on every refresh.
/// Substituted values are not scanned again, like [`substitute`].
pub fn substitute_known(text: &str, vars: &VarMap) -> String {
    PLACEHOLDER
        .replace_all(text, |caps: &Captures<'_>| {
            let name = caps[1].trim();
            if name.starts_with('$') {
                return caps[0].to_string();
            }
            vars.get(name)
                .cloned()
                .unwrap_or_else(|| caps[0].to_string())
        })
        .into_owned()
}

/// Resolve one placeholder name: variable map first, then dynamics.
fn resolve_name(name: &str, vars: &VarMap) -> std::result::Result<String, SubstError> {
    match vars.get(name) {
        Some(value) => Ok(value.clone()),
        None => resolve_dynamic(name),
    }
}

/// Map a [`SubstError`] onto [`HttpcError`], attaching the sorted names
/// of the available variables to "undefined" failures. Shared by
/// [`substitute_request`] and the directory header-rule injection.
///
/// The variable list is formatted only for the failure branch: building
/// it eagerly sorted the whole map on every successful substitution.
pub(crate) fn subst_error(error: SubstError, vars: &VarMap) -> HttpcError {
    match error {
        SubstError::Undefined(name) => HttpcError::UndefinedVariable(name, available_vars(vars)),
        SubstError::InvalidDynamic { name, message } => {
            HttpcError::InvalidDynamicVariable(name, message)
        }
    }
}

/// Substitute variables in the URL, header names/values, and body of a
/// request, producing a new resolved request.
pub fn substitute_request(
    request: &HttpRequest,
    vars: &VarMap,
) -> std::result::Result<HttpRequest, HttpcError> {
    substitute_request_inner(request, vars, true)
}

/// [`substitute_request`] for editor previews and copy resolution: the
/// result drops handler scripts, which those callers never read. Inline
/// scripts can be large, and the preview runs per keystroke over every
/// request block.
pub(crate) fn substitute_request_for_editor(
    request: &HttpRequest,
    vars: &VarMap,
) -> std::result::Result<HttpRequest, HttpcError> {
    substitute_request_inner(request, vars, false)
}

fn substitute_request_inner(
    request: &HttpRequest,
    vars: &VarMap,
    copy_scripts: bool,
) -> std::result::Result<HttpRequest, HttpcError> {
    let map_err = |error: SubstError| subst_error(error, vars);

    let url = substitute(&request.url, vars).map_err(map_err)?;
    let headers = request
        .headers
        .iter()
        .map(|(name, value)| {
            Ok((
                substitute(name, vars).map_err(map_err)?,
                substitute(value, vars).map_err(map_err)?,
            ))
        })
        .collect::<std::result::Result<Vec<_>, HttpcError>>()?;
    let body = request
        .body
        .as_ref()
        .map(|body| substitute(body, vars).map_err(map_err))
        .transpose()?;
    let save_targets = request
        .save_targets
        .iter()
        .map(|target| {
            Ok(crate::parser::SaveTarget {
                path: substitute(&target.path, vars).map_err(map_err)?,
                force: target.force,
            })
        })
        .collect::<std::result::Result<Vec<_>, HttpcError>>()?;
    let proxy = request
        .proxy
        .as_ref()
        .map(|proxy| match proxy {
            crate::parser::RequestProxy::Direct => Ok(crate::parser::RequestProxy::Direct),
            crate::parser::RequestProxy::Manual(url) => substitute(url, vars)
                .map(crate::parser::RequestProxy::Manual)
                .map_err(map_err),
        })
        .transpose()?;

    Ok(HttpRequest {
        name: request.name.clone(),
        method: request.method.clone(),
        url,
        headers,
        body,
        line: request.line,
        flags: request.flags,
        save_targets,
        extract: request.extract.clone(),
        version: request.version,
        timeout: request.timeout,
        connection_timeout: request.connection_timeout,
        proxy,
        pre_scripts: if copy_scripts {
            request.pre_scripts.clone()
        } else {
            Vec::new()
        },
        response_scripts: if copy_scripts {
            request.response_scripts.clone()
        } else {
            Vec::new()
        },
    })
}

/// Sorted, comma-joined variable names for error messages.
pub fn available_vars(vars: &VarMap) -> String {
    let mut names: Vec<&str> = vars.keys().map(String::as_str).collect();
    names.sort_unstable();
    names.join(", ")
}

/// Resolve a built-in dynamic variable (names start with `$`).
///
/// Semantics follow the IntelliJ HTTP Client documentation:
/// - `$uuid`, `$random.uuid` — UUID-v4
/// - `$timestamp` — current UNIX timestamp in **seconds**
/// - `$isoTimestamp` — ISO-8601 UTC, millisecond precision
/// - `$randomInt` — integer in `[0, 1000)`
/// - `$random.integer(from, to)` — integer in `[from, to)`; no arguments
///   means `[0, 1000)`
/// - `$random.float(from, to)` — float in `[from, to)`; no arguments
///   means `[0, 1000)`
/// - `$random.alphabetic(len)`, `$random.alphanumeric(len)`,
///   `$random.hexadecimal(len)` — random strings of the given length
///
/// Returns [`SubstError::Undefined`] for names that are neither in the
/// variable map nor recognized here.
pub fn resolve_dynamic(name: &str) -> std::result::Result<String, SubstError> {
    match name {
        "$uuid" | "$random.uuid" => Ok(uuid::Uuid::new_v4().to_string()),
        "$timestamp" => Ok(chrono::Utc::now().timestamp().to_string()),
        "$isoTimestamp" => {
            Ok(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        }
        "$randomInt" => Ok(rand::random_range(0..1000).to_string()),
        // Faker table first (parameterless paths like $random.name.lastName,
        // plus $random.email), then the parameterized $random.* functions.
        _ if name.starts_with("$random.") => match crate::faker::resolve(name) {
            Some(value) => Ok(value),
            None => resolve_random_function(name),
        },
        _ => Err(SubstError::Undefined(name.to_string())),
    }
}

fn resolve_random_function(name: &str) -> std::result::Result<String, SubstError> {
    let rest = name
        .strip_prefix("$random.")
        .expect("caller checked prefix");
    let invalid = |message: &str| SubstError::InvalidDynamic {
        name: name.to_string(),
        message: message.to_string(),
    };

    let function = rest.split('(').next().unwrap_or("");
    const KNOWN: [&str; 5] = [
        "integer",
        "float",
        "alphabetic",
        "alphanumeric",
        "hexadecimal",
    ];
    if !KNOWN.contains(&function) {
        return Err(SubstError::Undefined(name.to_string()));
    }

    let Some(open) = rest.find('(') else {
        return Err(invalid("expected '(' after the function name"));
    };
    let (function, args_part) = rest.split_at(open);
    let args_str = args_part
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .ok_or_else(|| invalid("expected a closing ')'"))?;
    let args: Vec<&str> = if args_str.trim().is_empty() {
        Vec::new()
    } else {
        args_str.split(',').map(str::trim).collect()
    };

    match function {
        "integer" => {
            let (from, to) = int_bounds(&args, &invalid)?;
            if from >= to {
                return Err(invalid("`from` must be smaller than `to`"));
            }
            Ok(rand::random_range(from..to).to_string())
        }
        "float" => {
            let (from, to) = float_bounds(&args, &invalid)?;
            // partial_cmp: also rejects NaN inputs (returns None).
            if from.partial_cmp(&to) != Some(std::cmp::Ordering::Less) {
                return Err(invalid("`from` must be smaller than `to`"));
            }
            Ok(rand::random_range(from..to).to_string())
        }
        "alphabetic" | "alphanumeric" | "hexadecimal" => {
            let length = length_arg(&args, &invalid)?;
            Ok(random_string(function, length))
        }
        _ => Err(SubstError::Undefined(name.to_string())),
    }
}

fn int_bounds(
    args: &[&str],
    invalid: &dyn Fn(&str) -> SubstError,
) -> std::result::Result<(i64, i64), SubstError> {
    match args {
        [] => Ok((0, 1000)),
        [from, to] => Ok((
            from.parse::<i64>()
                .map_err(|_| invalid("`from` must be an integer"))?,
            to.parse::<i64>()
                .map_err(|_| invalid("`to` must be an integer"))?,
        )),
        _ => Err(invalid("expected 0 or 2 arguments")),
    }
}

fn float_bounds(
    args: &[&str],
    invalid: &dyn Fn(&str) -> SubstError,
) -> std::result::Result<(f64, f64), SubstError> {
    match args {
        [] => Ok((0.0, 1000.0)),
        [from, to] => Ok((
            from.parse::<f64>()
                .map_err(|_| invalid("`from` must be a number"))?,
            to.parse::<f64>()
                .map_err(|_| invalid("`to` must be a number"))?,
        )),
        _ => Err(invalid("expected 0 or 2 arguments")),
    }
}

fn length_arg(
    args: &[&str],
    invalid: &dyn Fn(&str) -> SubstError,
) -> std::result::Result<usize, SubstError> {
    match args {
        [length] => {
            let length = length
                .parse::<usize>()
                .map_err(|_| invalid("length must be a positive integer"))?;
            if length == 0 {
                return Err(invalid("length must be greater than 0"));
            }
            Ok(length)
        }
        _ => Err(invalid("expected exactly 1 argument")),
    }
}

fn random_string(function: &str, length: usize) -> String {
    const LOWER_UPPER: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const ALPHANUMERIC: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_";
    const HEX: &[u8] = b"0123456789abcdef";
    let alphabet: &[u8] = match function {
        "alphabetic" => LOWER_UPPER,
        "alphanumeric" => ALPHANUMERIC,
        _ => HEX,
    };
    (0..length)
        .map(|_| alphabet[rand::random_range(0..alphabet.len())] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> VarMap {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn request(url: &str) -> HttpRequest {
        HttpRequest {
            name: None,
            method: "GET".into(),
            url: url.into(),
            headers: vec![],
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

    #[test]
    fn replaces_multiple_placeholders() {
        let v = vars(&[("a", "1"), ("b", "2")]);
        assert_eq!(
            substitute("x={{a}}&y={{b}}&z={{a}}", &v).unwrap(),
            "x=1&y=2&z=1"
        );
    }

    #[test]
    fn trims_names_inside_braces() {
        let v = vars(&[("host", "http://h")]);
        assert_eq!(substitute("{{ host }}", &v).unwrap(), "http://h");
    }

    #[test]
    fn unknown_variable_reports_name() {
        let v = vars(&[("a", "1")]);
        assert_eq!(
            substitute("{{missing}}", &v).unwrap_err(),
            SubstError::Undefined("missing".into())
        );
    }

    #[test]
    fn unterminated_braces_are_literal() {
        let v = vars(&[("a", "1")]);
        assert_eq!(substitute("{a} {{a", &v).unwrap(), "{a} {{a");
    }

    #[test]
    fn substituted_values_are_not_rescanned() {
        let v = vars(&[("a", "{{b}}"), ("b", "nope")]);
        assert_eq!(substitute("{{a}}", &v).unwrap(), "{{b}}");
    }

    #[test]
    fn substitute_known_replaces_only_defined_names() {
        let v = vars(&[("host", "http://h"), ("token", "t-1")]);
        assert_eq!(
            substitute_known("{{host}}/x?t={{ token }}&m={{missing}}", &v),
            "http://h/x?t=t-1&m={{missing}}"
        );
    }

    #[test]
    fn substitute_known_keeps_dynamic_names_raw() {
        let v = vars(&[("$timestamp", "123"), ("$historyFolder", "out")]);
        assert_eq!(
            substitute_known("{{$uuid}} {{$timestamp}} {{$historyFolder}}", &v),
            "{{$uuid}} {{$timestamp}} {{$historyFolder}}"
        );
    }

    #[test]
    fn substitute_known_does_not_rescan_values() {
        let v = vars(&[("a", "{{b}}"), ("b", "nope")]);
        assert_eq!(substitute_known("{{a}}", &v), "{{b}}");
    }

    #[test]
    fn substitute_known_leaves_unterminated_braces_literal() {
        let v = vars(&[("a", "1")]);
        assert_eq!(substitute_known("{a} {{a", &v), "{a} {{a");
    }

    #[test]
    fn substitutes_url_headers_and_body() {
        let req = HttpRequest {
            name: None,
            method: "POST".into(),
            url: "{{host}}/path".into(),
            headers: vec![("X-Auth".into(), "{{token}}".into())],
            body: Some("{\"k\":\"{{token}}\"}".into()),
            line: 1,
            flags: Default::default(),
            save_targets: vec![],
            extract: vec![],
            version: None,
            timeout: None,
            connection_timeout: None,
            proxy: Some(crate::parser::RequestProxy::Manual(
                "https://user:{{token}}@{{proxyHost}}:443".into(),
            )),
            pre_scripts: Vec::new(),
            response_scripts: Vec::new(),
        };
        let v = vars(&[
            ("host", "http://h"),
            ("token", "t0"),
            ("proxyHost", "proxy.test"),
        ]);
        let resolved = substitute_request(&req, &v).unwrap();
        assert_eq!(resolved.url, "http://h/path");
        assert_eq!(resolved.headers[0].1, "t0");
        assert_eq!(resolved.body.as_deref(), Some("{\"k\":\"t0\"}"));
        assert_eq!(
            resolved.proxy,
            Some(crate::parser::RequestProxy::Manual(
                "https://user:t0@proxy.test:443".into()
            ))
        );
    }

    #[test]
    fn undefined_variable_includes_available_names() {
        let v = vars(&[("alpha", "1"), ("beta", "2")]);
        match substitute_request(&request("{{nope}}"), &v) {
            Err(HttpcError::UndefinedVariable(name, available)) => {
                assert_eq!(name, "nope");
                assert_eq!(available, "alpha, beta");
            }
            other => panic!("unexpected result: {other:?}"),
        }
    }

    #[test]
    fn user_variables_shadow_dynamic_variables() {
        let v = vars(&[("$timestamp", "12345")]);
        assert_eq!(substitute("{{ $timestamp }}", &v).unwrap(), "12345");
    }

    #[test]
    fn timestamp_is_unix_seconds() {
        let value = resolve_dynamic("$timestamp").unwrap();
        let seconds: i64 = value.parse().expect("numeric");
        // Sanity window: years 2001..=2286 in seconds.
        assert!((1_000_000_000..10_000_000_000).contains(&seconds));
    }

    #[test]
    fn iso_timestamp_has_iso8601_utc_shape() {
        let value = resolve_dynamic("$isoTimestamp").unwrap();
        assert!(value.ends_with('Z'), "expected Z suffix: {value}");
        assert!(value.contains('T'), "expected date/time separator: {value}");
        // e.g. 2026-11-20T12:34:56.789Z
        assert_eq!(value.len(), 24, "unexpected length: {value}");
    }

    #[test]
    fn uuid_has_version4_shape() {
        let value = resolve_dynamic("$random.uuid").unwrap();
        assert_eq!(value.len(), 36);
        let groups: Vec<&str> = value.split('-').collect();
        assert_eq!(groups.len(), 5);
        assert_eq!(groups[2].chars().next(), Some('4'), "version nibble");
        assert!(matches!(
            groups[3].chars().next(),
            Some('8' | '9' | 'a' | 'b')
        ));
        assert_ne!(resolve_dynamic("$uuid").unwrap(), value, "fresh each call");
    }

    #[test]
    fn random_int_range() {
        for _ in 0..50 {
            let value: i64 = resolve_dynamic("$randomInt").unwrap().parse().unwrap();
            assert!((0..1000).contains(&value));
        }
    }

    #[test]
    fn random_integer_with_and_without_args() {
        for _ in 0..50 {
            let default: i64 = resolve_dynamic("$random.integer()")
                .unwrap()
                .parse()
                .unwrap();
            assert!((0..1000).contains(&default));
            let custom: i64 = resolve_dynamic("$random.integer(10, 1000)")
                .unwrap()
                .parse()
                .unwrap();
            assert!((10..1000).contains(&custom));
        }
    }

    #[test]
    fn random_float_range() {
        for _ in 0..20 {
            let value: f64 = resolve_dynamic("$random.float(10.5, 20.3)")
                .unwrap()
                .parse()
                .unwrap();
            assert!((10.5..20.3).contains(&value));
        }
    }

    #[test]
    fn random_string_lengths_and_alphabets() {
        let alpha = resolve_dynamic("$random.alphabetic(8)").unwrap();
        assert_eq!(alpha.len(), 8);
        assert!(alpha.chars().all(|c| c.is_ascii_alphabetic()));

        let alnum = resolve_dynamic("$random.alphanumeric(12)").unwrap();
        assert_eq!(alnum.len(), 12);
        assert!(alnum.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));

        let hex = resolve_dynamic("$random.hexadecimal(16)").unwrap();
        assert_eq!(hex.len(), 16);
        assert!(hex.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn malformed_dynamic_variables_are_reported() {
        assert!(matches!(
            resolve_dynamic("$random.integer(1)"),
            Err(SubstError::InvalidDynamic { .. })
        ));
        assert!(matches!(
            resolve_dynamic("$random.integer(a, b)"),
            Err(SubstError::InvalidDynamic { .. })
        ));
        assert!(matches!(
            resolve_dynamic("$random.alphabetic(0)"),
            Err(SubstError::InvalidDynamic { .. })
        ));
        // Unknown dynamic name falls back to "undefined" — the editor
        // renders $-prefixed misses as "unsupported dynamic variable".
        assert_eq!(
            resolve_dynamic("$random.beer.name"),
            Err(SubstError::Undefined("$random.beer.name".into()))
        );
        // Faker-backed path resolves to a generated value.
        let last = resolve_dynamic("$random.name.lastName").expect("faker path");
        assert!(!last.is_empty() && !last.starts_with('$'));
    }

    #[test]
    fn dynamic_variables_work_through_substitute() {
        let text = substitute("id={{$random.uuid}}&ts={{$timestamp}}", &VarMap::new()).unwrap();
        assert!(text.contains("&ts="));
        let id = text.split("id=").nth(1).unwrap().split('&').next().unwrap();
        assert_eq!(id.len(), 36);
    }
}
