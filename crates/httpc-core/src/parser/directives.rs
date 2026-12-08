use std::path::Path;
use std::time::Duration;

use crate::error::{HttpcError, Result};

use super::*;

/// One parsed `@directive`. Unknown names stay forward-compatible; a
/// malformed value on a known directive is a parse error.
pub(crate) enum Directive {
    NoRedirect,
    NoCookieJar,
    NoAutoEncoding,
    NoLog,
    NoProxy,
    Timeout(Duration),
    ConnectionTimeout(Duration),
    Proxy(String),
    Unknown,
}

/// Parse the text after `@` (`no-redirect`, `timeout 600`, `timeout=5s`).
pub(crate) fn parse_directive(raw: &str) -> std::result::Result<Directive, String> {
    let raw = raw.trim();
    let split = raw
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(raw.len());
    let name = &raw[..split];
    let rest = raw[split..].trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest).trim();
    match name {
        "no-redirect" | "no-cookie-jar" | "no-auto-encoding" | "no-log" | "no-proxy" => {
            if !rest.is_empty() {
                return Err(format!("@{name} takes no value"));
            }
            Ok(match name {
                "no-redirect" => Directive::NoRedirect,
                "no-cookie-jar" => Directive::NoCookieJar,
                "no-auto-encoding" => Directive::NoAutoEncoding,
                "no-log" => Directive::NoLog,
                "no-proxy" => Directive::NoProxy,
                _ => unreachable!(),
            })
        }
        "proxy" => {
            if rest.is_empty() {
                return Err("@proxy requires a URL or 'direct'".to_string());
            }
            if rest.split_whitespace().count() > 1 {
                return Err("@proxy takes one URL or 'direct'".to_string());
            }
            if rest.eq_ignore_ascii_case("direct") || rest.eq_ignore_ascii_case("none") {
                Ok(Directive::NoProxy)
            } else {
                Ok(Directive::Proxy(rest.to_string()))
            }
        }
        "timeout" => Ok(Directive::Timeout(parse_duration(rest, name)?)),
        "connection-timeout" => Ok(Directive::ConnectionTimeout(parse_duration(rest, name)?)),
        _ => Ok(Directive::Unknown),
    }
}

/// Parse a directive duration: integer + optional `ms` / `s` / `m`
/// (case-insensitive). No unit means seconds, matching JetBrains.
pub(crate) fn parse_duration(raw: &str, name: &str) -> std::result::Result<Duration, String> {
    let text = raw.trim();
    if text.is_empty() {
        return Err(format!("@{name} requires a duration"));
    }
    let number_end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    if number_end == 0 {
        return Err(format!("@{name} requires a positive integer duration"));
    }
    let value: u64 = text[..number_end]
        .parse()
        .map_err(|_| format!("@{name} duration is too large"))?;
    if value == 0 {
        return Err(format!("@{name} duration must be greater than zero"));
    }
    let unit = text[number_end..].trim().to_ascii_lowercase();
    match unit.as_str() {
        "" | "s" => Ok(Duration::from_secs(value)),
        "ms" => Ok(Duration::from_millis(value)),
        "m" => {
            let secs = value
                .checked_mul(60)
                .ok_or_else(|| format!("@{name} duration is too large"))?;
            Ok(Duration::from_secs(secs))
        }
        other => Err(format!(
            "@{name} has an unknown time unit {other:?}; use ms, s, or m"
        )),
    }
}

/// Directives after applying file order: booleans OR together, the last
/// timeout/proxy wins.
pub(crate) struct AppliedDirectives {
    pub(crate) flags: RequestFlags,
    pub(crate) timeout: Option<Duration>,
    pub(crate) connection_timeout: Option<Duration>,
    pub(crate) proxy: Option<RequestProxy>,
}

/// Apply collected directives in file order. The last timeout/proxy
/// wins; booleans OR together.
pub(crate) fn apply_directives(
    directives: &[(usize, String)],
    path: &Path,
) -> Result<AppliedDirectives> {
    let mut flags = RequestFlags::default();
    let mut timeout = None;
    let mut connection_timeout = None;
    let mut proxy = None;
    for (line, raw) in directives {
        match parse_directive(raw) {
            Ok(Directive::NoRedirect) => flags.no_redirect = true,
            Ok(Directive::NoCookieJar) => flags.no_cookie_jar = true,
            Ok(Directive::NoAutoEncoding) => flags.no_auto_encoding = true,
            Ok(Directive::NoLog) => flags.no_log = true,
            Ok(Directive::NoProxy) => proxy = Some(RequestProxy::Direct),
            Ok(Directive::Timeout(value)) => timeout = Some(value),
            Ok(Directive::ConnectionTimeout(value)) => connection_timeout = Some(value),
            Ok(Directive::Proxy(value)) => proxy = Some(RequestProxy::Manual(value)),
            Ok(Directive::Unknown) => {}
            Err(message) => {
                return Err(HttpcError::Parse {
                    path: path.to_path_buf(),
                    line: *line,
                    message,
                });
            }
        }
    }
    Ok(AppliedDirectives {
        flags,
        timeout,
        connection_timeout,
        proxy,
    })
}

/// `>> path` / `>>! path` response-save directives.
pub(crate) fn parse_save_directive(line: &str) -> Option<SaveTarget> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix(">>")?;
    let force = rest.starts_with('!');
    let path = rest.strip_prefix('!').unwrap_or(rest).trim();
    if path.is_empty() {
        return None;
    }
    Some(SaveTarget {
        path: path.to_string(),
        force,
    })
}

/// The trimmed path of a `<> path` response reference in `line`.
/// `None` for a bare `<>`, a `<>` with only whitespace, or a line that
/// does not start with `<>`.
pub(crate) fn response_reference_path(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix("<>")?;
    let path = rest.trim();
    (!path.is_empty()).then_some(path)
}

/// `<> path` — a pure response reference (an auto-saved body recorded
/// under the request). Consumed like a directive but never saved again;
/// a bare `<>` with no path is left alone (treated as ordinary content).
pub(crate) fn is_response_reference(line: &str) -> bool {
    response_reference_path(line).is_some()
}

/// Every distinct `<> path` reference in `content`, in first-seen order,
/// trimmed. Matches the parser's consume rule (a bare `<>` is ignored)
/// and is tolerant of unparseable buffers, so the GUI can index a
/// buffer mid-edit.
pub fn response_reference_paths(content: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let ranges = script_line_ranges(content);
    for (idx, line) in content.lines().enumerate() {
        if line_in_script_ranges(&ranges, idx) {
            continue;
        }
        let Some(path) = response_reference_path(line) else {
            continue;
        };
        if !out.iter().any(|existing| existing == path) {
            out.push(path.to_string());
        }
    }
    out
}

/// `> name = source` variable-extraction rules. Returns `None` for `>>`
/// save directives (handled separately) and for `> {%` scripts (rejected
/// by [`misplaced_or_unsupported`]).
pub(crate) fn parse_extract_directive(line: &str) -> Option<ExtractRule> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix('>')?;
    if rest.starts_with('>') {
        return None; // `>>` save directive
    }
    let rest = rest.trim();
    if rest.starts_with("{%") {
        return None; // script — rejected with a clear error elsewhere
    }
    let (name, source) = rest.split_once('=')?;
    let name = name.trim();
    let source = source.trim();
    if name.is_empty() || source.is_empty() {
        return None;
    }
    Some(ExtractRule {
        name: name.to_string(),
        source: source.to_string(),
    })
}
