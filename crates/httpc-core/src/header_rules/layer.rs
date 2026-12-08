use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use regex::Regex;

use crate::error::{HttpcError, Result};
use crate::header_positions::HeaderPosition;
use crate::parser::HttpRequest;
use crate::vars::{self, VarMap};

use super::headers_error;

/// One compiled rule layer. `headers` from the file's top level and
/// every rule produce one layer each, ordered lowest → highest priority.
#[derive(Debug)]
pub(crate) struct Layer {
    /// Source file, for error messages.
    pub(crate) path: PathBuf,
    /// `None` = any method. Uppercased.
    pub(crate) methods: Option<Vec<String>>,
    /// `None` = any URL. Unanchored search on the resolved URL.
    pub(crate) url: Option<Regex>,
    /// Replace the request's same-named headers instead of filling gaps.
    pub(crate) force_override: bool,
    pub(crate) headers: Vec<(String, String)>,
    /// Lowercase header name → value position in `path`, for editor jumps.
    pub(crate) positions: HashMap<String, HeaderPosition>,
}

/// The winning header for one lowercase name, plus the source file
/// used to attribute substitution/validation errors.
pub(crate) struct Winner<'a> {
    /// Raw spelling from the highest-priority layer that supplied it.
    pub(crate) name: String,
    /// Raw value template from that layer.
    pub(crate) value: String,
    /// Replace same-named request headers instead of filling gaps.
    pub(crate) force_override: bool,
    /// Source file, for error messages.
    pub(crate) path: &'a Path,
    /// Value position in `path`, when the file shape could be located.
    pub(crate) position: Option<HeaderPosition>,
}

/// Lowercased names the request itself declares.
pub(crate) fn declared_names(request: &HttpRequest) -> HashSet<String> {
    request
        .headers
        .iter()
        .map(|(name, _)| name.to_ascii_lowercase())
        .collect()
}

/// Method/URL gate for one layer.
pub(crate) fn layer_matches(layer: &Layer, request: &HttpRequest) -> bool {
    let method_ok = layer.methods.as_ref().is_none_or(|methods| {
        methods
            .iter()
            .any(|method| method.eq_ignore_ascii_case(&request.method))
    });
    let url_ok = layer
        .url
        .as_ref()
        .is_none_or(|url| url.is_match(&request.url));
    method_ok && url_ok
}

/// Trim, uppercase and validate a `method` entry.
pub(crate) fn uppercase_method(path: &Path, where_: &str, method: String) -> Result<String> {
    let method = method.trim().to_ascii_uppercase();
    if method.is_empty() {
        return Err(headers_error(
            path,
            format!("{where_}: method must be a non-empty string"),
        ));
    }
    Ok(method)
}

/// Variable failure while injecting: name the file, the offending
/// template and the available variables.
pub(crate) fn subst_failure(
    path: &Path,
    template: &str,
    error: vars::SubstError,
    vars: &VarMap,
) -> HttpcError {
    let detail = match error {
        vars::SubstError::Undefined(name) => {
            let available = vars::available_vars(vars);
            format!("undefined variable: {{{{{name}}}}} (available: {available})")
        }
        vars::SubstError::InvalidDynamic { name, message } => {
            format!("invalid dynamic variable {{{{{name}}}}}: {message}")
        }
    };
    headers_error(path, format!("header {template:?}: {detail}"))
}
