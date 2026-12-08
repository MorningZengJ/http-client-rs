//! Parser for IDEA-style `.http` request files.
//!
//! Format rules:
//! - Requests are separated by lines starting with `###`.
//! - Text after `###` on the same line is the optional request name and
//!   applies to the request block that follows it.
//! - The first non-empty, non-comment line of a block is `METHOD URL`;
//!   a trailing `HTTP/1.1` / `HTTP/2` / `HTTP/3` token is stripped.
//!   The method defaults to `GET` when the line has no alphabetic
//!   leading token (i.e. the line is just a URL).
//! - Lines up to the first blank line are headers (`Name: Value`, split
//!   on the first colon only).
//! - Everything after the first blank line is the raw body, except that
//!   leading comment (`#`, `//`) and directive lines are stripped before
//!   the body starts.
//! - Comments (`#`, `//`) are recognized in the request-line/header
//!   section and at the start of the body, never inside body content.
//! - `# @directive` comments become [`RequestFlags`].
//! - `>>` / `>>!` lines are response-save directives ([`SaveTarget`]).
//! - `<> path` lines are pure response references: they are consumed
//!   like directives (never body content) but never become save targets.
//! - `> name = source` lines are variable-extraction rules
//!   ([`ExtractRule`]); `> {% ... %}` scripts are rejected with
//!   [`HttpcError::Unsupported`].
//! - A body consisting of (or containing) a `< path` line reads that
//!   file — path relative to the `.http` file — as body content. Lines
//!   starting with `<` that are not followed by whitespace (e.g. XML
//!   `<root>`) are left untouched.

use std::path::Path;

use crate::FileAccessPolicy;
use crate::error::{HttpcError, Result};

mod blocks;
mod body_refs;
mod common;
mod directives;
mod request_line;
mod scripts;
mod types;

pub use directives::response_reference_paths;
pub use types::{
    ExtractRule, HttpFile, HttpRequest, RequestFlags, RequestProxy, SaveTarget, ScriptSource,
};

pub use crate::protocol::HttpVersion;
pub(crate) use blocks::*;
pub(crate) use body_refs::*;
pub(crate) use common::*;
pub(crate) use directives::*;
pub(crate) use request_line::*;
pub(crate) use scripts::*;
pub(crate) use types::{RequestBlock, ScriptKind};

pub fn parse_file(path: impl AsRef<Path>) -> Result<HttpFile> {
    parse_file_with(path, None)
}

/// [`parse_file`] with an optional request-controlled file allowlist.
pub fn parse_file_with(
    path: impl AsRef<Path>,
    file_access: Option<&FileAccessPolicy>,
) -> Result<HttpFile> {
    let path = path.as_ref();
    let content = std::fs::read_to_string(path).map_err(|source| HttpcError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    parse_str_with(&content, path, file_access)
}

/// Parse `.http` content already in memory. `< file` references are
/// resolved relative to `path`'s directory.
pub fn parse_str(content: &str, path: impl AsRef<Path>) -> Result<HttpFile> {
    parse_str_with(content, path, None)
}

/// [`parse_str`] with an optional request-controlled file allowlist.
pub fn parse_str_with(
    content: &str,
    path: impl AsRef<Path>,
    file_access: Option<&FileAccessPolicy>,
) -> Result<HttpFile> {
    let path = path.as_ref().to_path_buf();
    let (content, common_script) = extract_common_script(content, &path)?;
    let blocks = parse_blocks(&content, &path, file_access, true)?;
    let mut file_variables = Vec::new();
    let mut requests = Vec::with_capacity(blocks.len());
    for block in blocks {
        file_variables.extend(block.file_variables);
        requests.push(block.request);
    }
    Ok(HttpFile {
        path,
        requests,
        file_variables,
        common_script,
    })
}

/// Parse only the request-line/header structure editor previews need.
/// Body `< file` references are not read: the preview never uses the body,
/// and an unrelated unreadable reference must not hide the header preview.
pub(crate) fn parse_str_blocks(content: &str, path: impl AsRef<Path>) -> Result<Vec<RequestBlock>> {
    let path = path.as_ref();
    let (content, _) = extract_common_script(content, path)?;
    parse_blocks(&content, path, None, false)
}

#[cfg(test)]
mod tests;
