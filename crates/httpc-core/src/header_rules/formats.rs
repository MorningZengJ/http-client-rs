use std::path::Path;

use crate::error::Result;

use super::{RawFile, headers_error};

// ---------------------------------------------------------------------------
// Format-specific parsing (the only places the format crates appear)
// ---------------------------------------------------------------------------

/// Parse `.headers.json`.
pub(crate) fn parse_json(path: &Path, text: &str) -> Result<RawFile> {
    serde_json::from_str(text)
        .map_err(|error| headers_error(path, format!("JSON parse error: {error}")))
}

/// Static schema reminder appended to YAML *syntax* errors. It never
/// echoes source lines, which may contain secrets.
pub(crate) const YAML_SCHEMA_HINT: &str = "header-rule YAML uses `rules:` with `headers:` maps (or a top-level \
     `headers:` map); `method`, `url`, `override` and `headers` must align, \
     header entries go under `headers:`, and template values must be quoted, \
     e.g. '{{token}}'";

/// Parse `.headers.yml|yaml` via serde-saphyr (pure Rust). Options
/// tuned for header values: `strict_booleans` keeps YAML 1.1 spellings
/// (`yes`/`no`/`on`/`off`) as strings instead of coercing them to
/// booleans, and duplicate keys are rejected (the default policy).
/// `.without_snippet()` keeps the error single-line with line/column
/// instead of the default multi-line snippet; syntax errors get a static
/// schema hint.
pub(crate) fn parse_yaml(path: &Path, text: &str) -> Result<RawFile> {
    let options = serde_saphyr::options! {
        strict_booleans: true,
    };
    serde_saphyr::from_str_with_options(text, options).map_err(|error| {
        let mut message = format!("YAML parse error: {}", error.without_snippet());
        if is_yaml_syntax_error(&error) {
            message.push_str("; hint: ");
            message.push_str(YAML_SCHEMA_HINT);
        }
        headers_error(path, message)
    })
}

/// True when serde-saphyr's error came from the underlying YAML parser
/// (syntax/indentation) rather than the typed deserialization layer.
/// Uses the public error enum, so it does not match on message text.
pub(crate) fn is_yaml_syntax_error(error: &serde_saphyr::Error) -> bool {
    matches!(
        error.without_snippet(),
        serde_saphyr::Error::ExternalMessage { source, .. }
            if matches!(
                source.as_ref(),
                serde_saphyr::ExternalMessageSource::Parser(_)
            )
    )
}

/// Parse `.headers.toml`. The crate's Display is a multi-line
/// rustc-style snippet; flatten it to the project's single-line style,
/// keeping location and reason.
pub(crate) fn parse_toml(path: &Path, text: &str) -> Result<RawFile> {
    toml::from_str(text).map_err(|error| {
        headers_error(
            path,
            format!("TOML parse error: {}", flatten_error(&error.to_string())),
        )
    })
}

/// Collapse a multi-line parser error into one line: keep non-empty
/// lines that are neither snippet rows (starting with `|`) nor source
/// echoes, joined with ": ".
pub(crate) fn flatten_error(display: &str) -> String {
    display
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.starts_with('|')
                && !line.starts_with("...")
                && !line.starts_with('^')
        })
        .collect::<Vec<_>>()
        .join(": ")
}

/// Dispatch on the file extension (case-insensitive; `load` only joins
/// the canonical lowercase names).
pub(crate) fn parse_file(path: &Path, text: &str) -> Result<RawFile> {
    let lower = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match lower.as_str() {
        "json" => parse_json(path, text),
        "toml" => parse_toml(path, text),
        // `load` only reaches here for yml/yaml names.
        _ => parse_yaml(path, text),
    }
}
