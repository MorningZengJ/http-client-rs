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

use std::path::{Path, PathBuf};

use crate::FileAccessPolicy;
use crate::error::{HttpcError, Result};

/// Per-request flags parsed from `# @name` directive comments.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct RequestFlags {
    /// `# @no-redirect` — do not follow redirects for this request.
    pub no_redirect: bool,
    /// `# @no-cookie-jar` — do not reuse stored cookies.
    pub no_cookie_jar: bool,
    /// `# @no-auto-encoding` — send the body exactly as written.
    pub no_auto_encoding: bool,
}

/// A `>>` / `>>!` response-save directive.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SaveTarget {
    /// Destination path; may contain `{{variables}}` and
    /// `{{$historyFolder}}`. Relative paths resolve against the `.http`
    /// file's directory.
    pub path: String,
    /// `>>!` — overwrite an existing file. `>>` skips existing files.
    pub force: bool,
}

/// A `> name = source` variable-extraction rule: after the response
/// arrives, `source` is evaluated and the value is stored as `name` for
/// subsequent requests (see the session module).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ExtractRule {
    /// Variable name to set.
    pub name: String,
    /// Where to read the value from: `json.path.to.value`,
    /// `header.Header-Name`, or `body`.
    pub source: String,
}

/// A single request parsed from a `.http` file. Values may still contain
/// unresolved `{{variable}}` placeholders.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HttpRequest {
    /// Name given after `###`, if any.
    pub name: Option<String>,
    /// HTTP method (uppercased when alphabetic).
    pub method: String,
    /// Request URL, possibly containing `{{variables}}`.
    pub url: String,
    /// Headers in file order; values may contain `{{variables}}`.
    pub headers: Vec<(String, String)>,
    /// Raw body text after the header block, if present.
    pub body: Option<String>,
    /// 1-based line number of the request line, for error messages.
    pub line: usize,
    /// Directives (`@no-redirect`, …) parsed from comments.
    pub flags: RequestFlags,
    /// `>>` response-save targets.
    pub save_targets: Vec<SaveTarget>,
    /// `> name = source` extraction rules for subsequent requests.
    pub extract: Vec<ExtractRule>,
}

/// All requests parsed from one `.http` file.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct HttpFile {
    pub path: PathBuf,
    pub requests: Vec<HttpRequest>,
}

impl HttpFile {
    /// Select a request by name (first match), then by 0-based index, then
    /// the first request when neither is given.
    pub fn select(&self, name: Option<&str>, index: Option<usize>) -> Result<&HttpRequest> {
        if let Some(name) = name {
            return self
                .requests
                .iter()
                .find(|r| r.name.as_deref() == Some(name))
                .ok_or_else(|| HttpcError::RequestNotFound(format!("name {name:?}")));
        }
        if let Some(index) = index {
            return self
                .requests
                .get(index)
                .ok_or_else(|| HttpcError::RequestNotFound(format!("index {index}")));
        }
        self.requests
            .first()
            .ok_or_else(|| HttpcError::NoRequests(self.path.clone()))
    }
}

/// One parsed request plus the source line where its header section ends.
/// Editor previews anchor view zones after that line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RequestBlock {
    pub(crate) request: HttpRequest,
    /// 1-based line of the last explicit header; the request line when the
    /// block declares no headers.
    pub(crate) header_end_line: usize,
}

/// Read and parse a `.http` file from disk.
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
    let blocks = parse_blocks(content, &path, file_access, true)?;
    Ok(HttpFile {
        path,
        requests: blocks.into_iter().map(|block| block.request).collect(),
    })
}

/// Parse only the request-line/header structure editor previews need.
/// Body `< file` references are not read: the preview never uses the body,
/// and an unrelated unreadable reference must not hide the header preview.
pub(crate) fn parse_str_blocks(content: &str, path: impl AsRef<Path>) -> Result<Vec<RequestBlock>> {
    parse_blocks(content, path.as_ref(), None, false)
}

fn parse_blocks(
    content: &str,
    path: &Path,
    file_access: Option<&FileAccessPolicy>,
    expand_body_refs: bool,
) -> Result<Vec<RequestBlock>> {
    // Strip UTF-8 BOM (Windows editors add it) and normalize all line endings.
    let content = crate::text::strip_bom(content);
    let normalized = crate::text::normalize_line_endings(content);
    let lines: Vec<&str> = normalized.split('\n').collect();

    let mut blocks = Vec::new();
    let mut block: Vec<(usize, &str)> = Vec::new();
    // Name set by the most recent `###` line; applies to the next block.
    let mut pending_name: Option<String> = None;

    for (idx, line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        if let Some(rest) = line.strip_prefix("###") {
            if let Some(parsed) = parse_block(
                &block,
                pending_name.take(),
                path,
                file_access,
                expand_body_refs,
            )? {
                blocks.push(parsed);
            }
            block.clear();
            let name = rest.trim();
            pending_name = Some(name.to_string()).filter(|n| !n.is_empty());
            continue;
        }
        block.push((line_no, line));
    }
    if let Some(parsed) = parse_block(&block, pending_name, path, file_access, expand_body_refs)? {
        blocks.push(parsed);
    }

    if blocks.is_empty() {
        return Err(HttpcError::NoRequests(path.to_path_buf()));
    }
    Ok(blocks)
}

/// Mutable state accumulated while scanning one block.
#[derive(Default)]
struct BlockParts {
    directives: Vec<String>,
    save_targets: Vec<SaveTarget>,
    extract: Vec<ExtractRule>,
}

impl BlockParts {
    /// Classify a comment/directive line outside established body content;
    /// returns `true` when the line was consumed.
    fn consume_line(&mut self, line: &str) -> bool {
        if let Some(comment) = comment_content(line) {
            if let Some(directive) = directive_name(comment) {
                self.directives.push(directive.to_string());
            }
            return true;
        }
        self.consume_directives(line)
    }

    /// Consume save/extract directive lines only (comments are left
    /// alone). Used inside established body content, where comments are
    /// ordinary text.
    fn consume_directives(&mut self, line: &str) -> bool {
        if let Some(target) = parse_save_directive(line) {
            self.save_targets.push(target);
            return true;
        }
        if is_response_reference(line) {
            // `<> path` is a pure response reference (auto-saved body
            // marker): eat the line without recording a save target.
            return true;
        }
        if let Some(rule) = parse_extract_directive(line) {
            self.extract.push(rule);
            return true;
        }
        false
    }
}

/// Parse one block of lines into a request. Returns `None` for blocks that
/// contain no request line (e.g. a trailing `###` or comment-only block).
fn parse_block(
    lines: &[(usize, &str)],
    name: Option<String>,
    path: &Path,
    file_access: Option<&FileAccessPolicy>,
    expand_body_refs: bool,
) -> Result<Option<RequestBlock>> {
    let mut parts = BlockParts::default();

    // Phase 1: locate the request line (skip blanks, comments, directives;
    // reject constructs that cannot work in this position).
    let mut i = 0;
    while i < lines.len() {
        let (line_no, line) = lines[i];
        if parts.consume_line(line) {
            i += 1;
            continue;
        }
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        if let Some(feature) = misplaced_in_header(line) {
            return Err(HttpcError::Unsupported {
                path: path.to_path_buf(),
                line: line_no,
                feature: feature.to_string(),
            });
        }
        break;
    }
    if i >= lines.len() {
        return Ok(None);
    }
    let (req_line_no, req_line) = lines[i];
    let (method, url) = parse_request_line(req_line);
    // View zones in editor previews sit after the last header line; with no
    // headers they follow the request line directly.
    let mut header_end_line = req_line_no;
    i += 1;

    // Phase 2: headers until the first blank line, then body. Comments and
    // directive lines are stripped while the body has not started yet.
    let mut headers = Vec::new();
    let mut body_lines: Vec<(usize, &str)> = Vec::new();
    let mut in_body = false;
    while i < lines.len() {
        let (line_no, line) = lines[i];
        if in_body {
            let body_started = !body_lines.is_empty();
            if !body_started && (line.trim().is_empty() || parts.consume_line(line)) {
                // Leading blanks/comments/directives are not body content.
            } else if !body_started && line.trim_start().starts_with('>') {
                return Err(HttpcError::Unsupported {
                    path: path.to_path_buf(),
                    line: line_no,
                    feature: script_error_message().to_string(),
                });
            } else if body_started && parts.consume_directives(line) {
                // `>>` / `>` directives are recognized anywhere in the
                // body too; ordinary content (incl. comments) is kept.
            } else {
                body_lines.push((line_no, line));
            }
        } else if line.trim().is_empty() {
            in_body = true;
        } else if parts.consume_line(line) {
            // Comment / save / extract directive in the header section.
        } else if let Some(feature) = misplaced_in_header(line) {
            return Err(HttpcError::Unsupported {
                path: path.to_path_buf(),
                line: line_no,
                feature: feature.to_string(),
            });
        } else {
            let (header_name, header_value) =
                line.split_once(':')
                    .ok_or_else(|| HttpcError::InvalidHeader {
                        path: path.to_path_buf(),
                        line: line_no,
                        message: format!("expected 'Name: Value', found {line:?}"),
                    })?;
            let header_name = header_name.trim();
            if header_name.is_empty() {
                return Err(HttpcError::InvalidHeader {
                    path: path.to_path_buf(),
                    line: line_no,
                    message: "empty header name".to_string(),
                });
            }
            headers.push((header_name.to_string(), header_value.trim().to_string()));
            header_end_line = line_no;
        }
        i += 1;
    }
    // Trailing blank lines are structural (file ending, blank line before
    // the next `###`), not body content — drop them. Internal blank lines
    // are preserved.
    while body_lines
        .last()
        .is_some_and(|(_, line)| line.trim().is_empty())
    {
        body_lines.pop();
    }
    let body = if in_body && !body_lines.is_empty() && expand_body_refs {
        Some(expand_body_file_refs(&body_lines, path, file_access)?)
    } else {
        None
    };

    Ok(Some(RequestBlock {
        request: HttpRequest {
            name,
            method,
            url,
            headers,
            body,
            line: req_line_no,
            flags: flags_from_directives(&parts.directives),
            save_targets: parts.save_targets,
            extract: parts.extract,
        },
        header_end_line,
    }))
}

/// Content of a comment line, or `None` when the line is not a comment.
/// Both `#` and `//` styles are supported (IntelliJ HTTP Client allows
/// both).
fn comment_content(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    if let Some(rest) = trimmed.strip_prefix("//") {
        return Some(rest.trim());
    }
    if let Some(rest) = trimmed.strip_prefix('#') {
        // `###` separators are handled at the file level; within a block a
        // leading `#` always starts a comment.
        return Some(rest.trim());
    }
    None
}

/// Name of an `@directive` comment (text after `@`, first word only).
fn directive_name(comment: &str) -> Option<&str> {
    comment
        .strip_prefix('@')
        .map(|rest| rest.split_whitespace().next().unwrap_or(""))
}

/// `>> path` / `>>! path` response-save directives.
fn parse_save_directive(line: &str) -> Option<SaveTarget> {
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
fn response_reference_path(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix("<>")?;
    let path = rest.trim();
    (!path.is_empty()).then_some(path)
}

/// `<> path` — a pure response reference (an auto-saved body recorded
/// under the request). Consumed like a directive but never saved again;
/// a bare `<>` with no path is left alone (treated as ordinary content).
fn is_response_reference(line: &str) -> bool {
    response_reference_path(line).is_some()
}

/// Every distinct `<> path` reference in `content`, in first-seen order,
/// trimmed. Matches the parser's consume rule (a bare `<>` is ignored)
/// and is tolerant of unparseable buffers, so the GUI can index a
/// buffer mid-edit.
pub fn response_reference_paths(content: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in content.lines() {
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

/// Constructs that cannot work in the request-line/header section:
/// a file reference before the blank line, or a script/malformed set
/// directive. `None` for ordinary lines (including XML-like `<root>`).
fn misplaced_in_header(line: &str) -> Option<&'static str> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('<') && trimmed[1..].starts_with(char::is_whitespace) {
        return Some(
            "file body reference (`< file`) — it must appear in the body \
             section, after the blank line",
        );
    }
    if trimmed.starts_with('>') {
        return Some(script_error_message());
    }
    None
}

fn script_error_message() -> &'static str {
    "response handler script (`> {% … %}`) or malformed set directive; \
     expected `> name = source`"
}

/// Build flags from collected `@directive` names. Unknown directives are
/// ignored (forward compatibility).
fn flags_from_directives(directives: &[String]) -> RequestFlags {
    let mut flags = RequestFlags::default();
    for directive in directives {
        match directive.as_str() {
            "no-redirect" => flags.no_redirect = true,
            "no-cookie-jar" => flags.no_cookie_jar = true,
            "no-auto-encoding" => flags.no_auto_encoding = true,
            _ => {}
        }
    }
    flags
}

/// Expand `< path` file references in the body. A body that is exactly
/// one reference line is replaced by the file's full content; otherwise
/// matching lines are replaced in place (multipart-style usage). Read
/// failures are reported with the reference's line number so editors can
/// place a marker.
/// Body files are text; refuse anything larger than an editor buffer
/// instead of materializing an arbitrary file into memory.
const MAX_BODY_FILE_BYTES: u64 = 16 * 1024 * 1024;

fn expand_body_file_refs(
    lines: &[(usize, &str)],
    http_path: &Path,
    file_access: Option<&FileAccessPolicy>,
) -> Result<String> {
    if lines.len() == 1
        && let Some(target) = file_ref_target(lines[0].1)
    {
        return read_file_ref(target, lines[0].0, http_path, file_access);
    }

    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for (line_no, line) in lines {
        match file_ref_target(line) {
            Some(target) => {
                let content = read_file_ref(target, *line_no, http_path, file_access)?;
                let mut content_lines = content.split('\n').collect::<Vec<&str>>();
                // Drop the file's single trailing newline so splicing does
                // not accumulate blank lines.
                if content.ends_with('\n') {
                    content_lines.pop();
                }
                out.extend(content_lines.iter().map(|l| l.to_string()));
            }
            None => out.push(line.to_string()),
        }
    }
    Ok(out.join("\n"))
}

/// Target path of a `< path` line. Requires whitespace after `<` so that
/// XML-ish content such as `<root>` is never mistaken for a reference.
fn file_ref_target(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix('<')?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let target = rest.trim();
    if target.is_empty() {
        None
    } else {
        Some(target)
    }
}

fn read_file_ref(
    target: &str,
    line: usize,
    http_path: &Path,
    file_access: Option<&FileAccessPolicy>,
) -> Result<String> {
    let base = http_path.parent().unwrap_or_else(|| Path::new("."));
    let resolved = base.join(target);
    if let Some(policy) = file_access
        && !crate::paths::is_within_any(&resolved, &policy.read_roots)
    {
        return Err(HttpcError::Parse {
            path: http_path.to_path_buf(),
            line,
            message: format!(
                "file reference is outside the workspace: {}",
                resolved.display()
            ),
        });
    }
    crate::fs_io::read_to_string_capped(&resolved, MAX_BODY_FILE_BYTES).map_err(|error| {
        HttpcError::Parse {
            path: http_path.to_path_buf(),
            line,
            message: format!("cannot read file reference {target:?}: {error}"),
        }
    })
}

/// Split a request line into method and URL, stripping a trailing
/// `HTTP/1.1` / `HTTP/2` / `HTTP/3` protocol token. A leading
/// all-alphabetic token followed by more content is treated as the
/// method; otherwise the whole line is the URL and the method defaults
/// to `GET`.
fn parse_request_line(line: &str) -> (String, String) {
    let line = strip_protocol_suffix(line.trim());
    match line.split_once(char::is_whitespace) {
        Some((first, rest))
            if !first.is_empty()
                && first.chars().all(|c| c.is_ascii_alphabetic())
                && !rest.trim().is_empty() =>
        {
            (first.to_ascii_uppercase(), rest.trim().to_string())
        }
        _ => ("GET".to_string(), line.to_string()),
    }
}

/// Remove a trailing ` HTTP/1.1`-style token (ASCII case-insensitive).
fn strip_protocol_suffix(line: &str) -> &str {
    for suffix in [" HTTP/1.1", " HTTP/1.0", " HTTP/2", " HTTP/3"] {
        if let Some(stripped) = strip_ascii_suffix(line, suffix) {
            return stripped.trim_end();
        }
    }
    line
}

fn strip_ascii_suffix<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let start = text.len().checked_sub(suffix.len())?;
    if !text.is_char_boundary(start) {
        return None;
    }
    if text[start..].eq_ignore_ascii_case(suffix) {
        Some(&text[..start])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn parse(content: &str) -> HttpFile {
        parse_str(content, "test.http").expect("parse should succeed")
    }

    #[test]
    fn parses_multiple_named_requests() {
        let file = parse(
            "### first one\n\
             POST http://a/x\n\
             Content-Type: application/json\n\
             \n\
             {\"a\":1}\n\
             \n\
             ### second\n\
             GET http://b/y\n",
        );
        assert_eq!(file.requests.len(), 2);
        assert_eq!(file.requests[0].name.as_deref(), Some("first one"));
        assert_eq!(file.requests[0].method, "POST");
        assert_eq!(file.requests[0].url, "http://a/x");
        assert_eq!(
            file.requests[0].headers,
            vec![("Content-Type".to_string(), "application/json".to_string())]
        );
        assert_eq!(file.requests[0].body.as_deref(), Some("{\"a\":1}"));
        assert_eq!(file.requests[1].name.as_deref(), Some("second"));
        assert_eq!(file.requests[1].method, "GET");
        assert_eq!(file.requests[1].body, None);
    }

    #[test]
    fn parses_leading_unnamed_request() {
        let file = parse("GET http://a/\n### named\nGET http://b/\n");
        assert_eq!(file.requests.len(), 2);
        assert_eq!(file.requests[0].name, None);
        assert_eq!(file.requests[1].name.as_deref(), Some("named"));
    }

    #[test]
    fn blocks_report_last_header_line() {
        let blocks = parse_str_blocks(
            "### one\n\
             POST http://a/x\n\
             # comment\n\
             X-A: 1\n\
             >> out.json\n\
             X-B: 2\n\
             \n\
             {\"a\":1}\n\
             ### two\n\
             GET http://b/\n",
            "test.http",
        )
        .unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].header_end_line, 6);
        assert_eq!(blocks[1].header_end_line, 10);
    }

    #[test]
    fn blocks_without_headers_anchor_at_request_line() {
        let blocks =
            parse_str_blocks("### one\n# before\nGET http://a/\n\nbody\n", "test.http").unwrap();
        assert_eq!(blocks[0].header_end_line, 3);
    }

    #[test]
    fn blocks_anchor_before_blank_line() {
        let blocks =
            parse_str_blocks("POST http://a/\nX-A: 1\nX-B: 2\n\nbody\n", "test.http").unwrap();
        assert_eq!(blocks[0].header_end_line, 3);
    }

    #[test]
    fn parse_str_blocks_skips_body_file_reads() {
        // A preview must not fail because a body `< file` reference cannot
        // be read: it never needs the body.
        let blocks = parse_str_blocks(
            "POST http://a/\nContent-Type: text/plain\n\n< ./definitely-missing.txt\n",
            "test.http",
        )
        .unwrap();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].request.body, None);
    }

    #[test]
    fn handles_crlf_and_bom() {
        let file = parse("\u{feff}### r\nPOST http://a/\r\nX-Test: 1\r\n\r\nbody\r\n");
        assert_eq!(file.requests.len(), 1);
        assert_eq!(file.requests[0].method, "POST");
        assert_eq!(file.requests[0].headers[0].1, "1");
        // Body keeps LF-only line endings; trailing structural blank lines
        // are dropped.
        assert_eq!(file.requests[0].body.as_deref(), Some("body"));
    }

    #[test]
    fn comments_before_body_stripped_but_inside_body_kept() {
        let file = parse(
            "### c\n\
             # hash comment\n\
             // slash comment\n\
             GET http://a/\n\
             # another\n\
             X-A: 1\n\
             \n\
             // leading comment stripped\n\
             body line\n\
             // kept inside body\n",
        );
        let req = &file.requests[0];
        assert_eq!(req.headers, vec![("X-A".to_string(), "1".to_string())]);
        assert_eq!(req.body.as_deref(), Some("body line\n// kept inside body"));
    }

    #[test]
    fn parses_save_directives_anywhere() {
        let file = parse(
            "GET http://a/\n\
             Accept: application/json\n\
             >> out.json\n\
             \n\
             // comment\n\
             >>! forced.json\n\
             <> alias-out.json\n",
        );
        let req = &file.requests[0];
        assert_eq!(
            req.save_targets,
            vec![
                SaveTarget {
                    path: "out.json".into(),
                    force: false
                },
                SaveTarget {
                    path: "forced.json".into(),
                    force: true
                },
            ],
            "a <> line is a response reference, never a save target"
        );
        assert_eq!(req.body, None, ">>/<> lines are never body content");
        assert_eq!(req.headers.len(), 1);
    }

    #[test]
    fn response_reference_lines_are_consumed_not_saved() {
        // `<>` before the request line, in the header section, at the
        // start of the body and mid-body: eaten everywhere, never a save
        // target, never body content.
        let file = parse(
            "<> before-req.json\n\
             GET http://a/\n\
             Accept: application/json\n\
             <> in-headers.json\n\
             \n\
             <> body-start.json\n\
             body line\n\
             <> mid-body.json\n",
        );
        let req = &file.requests[0];
        assert!(
            req.save_targets.is_empty(),
            "response references are not save targets: {:?}",
            req.save_targets
        );
        assert_eq!(req.body.as_deref(), Some("body line"));
        assert_eq!(req.headers.len(), 1);

        // A bare `<>` with no path keeps its old behaviour (not consumed).
        let bare = parse("GET http://a/\n\n<>\n");
        assert_eq!(bare.requests[0].body.as_deref(), Some("<>"));
    }

    #[test]
    fn response_reference_paths_lists_distinct_bare_paths() {
        let content = "<> before.json\n\
                       GET http://a/\n\
                       <>   spaced.json  \n\
                       <> before.json\n\
                       <>\n\
                       <>   \n\
                       > token = body\n\
                       >> save.json\n\
                       < body.json\n";
        assert_eq!(
            response_reference_paths(content),
            vec!["before.json", "spaced.json"],
            "trimmed, deduped, and independent from >> / < / > lines"
        );
        assert!(response_reference_paths("GET http://a/\n").is_empty());
    }

    #[test]
    fn parses_extract_directives() {
        let file = parse(
            "GET http://a/\n\
             > token = json.data.token\n\
             \n\
             body\n\
             > raw = body\n",
        );
        let req = &file.requests[0];
        assert_eq!(
            req.extract,
            vec![
                ExtractRule {
                    name: "token".into(),
                    source: "json.data.token".into()
                },
                ExtractRule {
                    name: "raw".into(),
                    source: "body".into()
                },
            ]
        );
        assert_eq!(req.body.as_deref(), Some("body"));
    }

    #[test]
    fn response_script_is_rejected_with_clear_error() {
        let err = parse_str("GET http://a/\n> {%\n", "t.http").unwrap_err();
        match err {
            HttpcError::Unsupported { feature, .. } => {
                assert!(feature.contains("response handler script"));
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn file_reference_in_header_section_is_rejected() {
        let err = parse_str("POST http://a/\n< ./data.txt\n", "t.http").unwrap_err();
        match err {
            HttpcError::Unsupported { feature, .. } => {
                assert!(feature.contains("file body reference"));
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn whole_body_file_reference_is_expanded() {
        let dir = TempDir::new("parser");
        dir.write("payload.json", "{\"from\":\"file\"}");
        let http = dir.write(
            "test.http",
            "POST http://a/\nContent-Type: application/json\n\n< ./payload.json\n",
        );
        let file = parse_file(&http).unwrap();
        assert_eq!(
            file.requests[0].body.as_deref(),
            Some("{\"from\":\"file\"}")
        );
    }

    #[test]
    fn line_level_file_reference_is_spliced() {
        let dir = TempDir::new("parser");
        dir.write("part.txt", "line-from-file\nsecond\n");
        let http = dir.write(
            "test.http",
            "POST http://a/\n\nbefore\n< ./part.txt\nafter\n",
        );
        let file = parse_file(&http).unwrap();
        assert_eq!(
            file.requests[0].body.as_deref(),
            Some("before\nline-from-file\nsecond\nafter")
        );
    }

    #[test]
    fn missing_file_reference_reports_line() {
        let dir = TempDir::new("parser");
        let http = dir.write("test.http", "POST http://a/\n\n< ./missing.txt\n");
        match parse_file(&http) {
            Err(HttpcError::Parse { line, message, .. }) => {
                assert_eq!(line, 3, "reference sits on line 3");
                assert!(message.contains("missing.txt"), "message: {message}");
            }
            other => panic!("unexpected result: {other:?}"),
        }
    }

    #[test]
    fn file_reference_inside_the_access_policy_is_allowed() {
        let dir = TempDir::new("parser");
        dir.write("payload.json", "{\"from\":\"file\"}");
        let http = dir.write(
            "test.http",
            "POST http://a/\nContent-Type: application/json\n\n< ./payload.json\n",
        );
        let policy = FileAccessPolicy {
            read_roots: vec![dir.0.clone()],
            write_roots: Vec::new(),
        };

        let file = parse_file_with(&http, Some(&policy)).unwrap();
        assert_eq!(
            file.requests[0].body.as_deref(),
            Some("{\"from\":\"file\"}")
        );
    }

    #[test]
    fn file_reference_outside_the_access_policy_is_rejected() {
        let dir = TempDir::new("parser");
        let outside = TempDir::new("parser");
        let secret = outside.write("secret.txt", "top-secret");
        let content = format!("POST http://a/\n\n< {}\n", secret.display());
        let http = dir.write("test.http", &content);
        let policy = FileAccessPolicy {
            read_roots: vec![dir.0.clone()],
            write_roots: Vec::new(),
        };

        match parse_file_with(&http, Some(&policy)) {
            Err(HttpcError::Parse { line, message, .. }) => {
                assert_eq!(line, 3, "reference sits on line 3");
                assert!(
                    message.contains("outside the workspace"),
                    "message: {message}"
                );
            }
            other => panic!("expected a policy error, got {other:?}"),
        }
    }

    #[test]
    fn xml_like_lines_are_not_file_references() {
        let dir = TempDir::new("parser");
        let http = dir.write(
            "test.http",
            "POST http://a/\nContent-Type: application/xml\n\n<root><child>x</child></root>\n",
        );
        let file = parse_file(&http).unwrap();
        assert_eq!(
            file.requests[0].body.as_deref(),
            Some("<root><child>x</child></root>")
        );
    }

    #[test]
    fn parses_hash_directive_flags() {
        let file = parse(
            "### disabled redirects\n\
             # @no-redirect\n\
             # @no-cookie-jar\n\
             // @no-auto-encoding\n\
             GET http://a/\n",
        );
        let flags = file.requests[0].flags;
        assert!(flags.no_redirect);
        assert!(flags.no_cookie_jar);
        assert!(flags.no_auto_encoding);
    }

    #[test]
    fn unknown_directives_are_ignored() {
        let file = parse("# @future-feature\nGET http://a/\n");
        assert_eq!(file.requests[0].flags, RequestFlags::default());
    }

    #[test]
    fn strips_protocol_suffix_from_request_line() {
        let file = parse(
            "### with protocol\n\
             GET http://a/get HTTP/2\n\
             ### bare url\n\
             http://b/get HTTP/1.1\n",
        );
        assert_eq!(file.requests[0].url, "http://a/get");
        assert_eq!(file.requests[1].method, "GET");
        assert_eq!(file.requests[1].url, "http://b/get");
    }

    #[test]
    fn protocol_suffix_inside_url_is_kept() {
        // Only a space-separated trailing token is stripped.
        let file = parse("GET http://a/HTTP%2F2\n");
        assert_eq!(file.requests[0].url, "http://a/HTTP%2F2");
    }

    #[test]
    fn header_value_keeps_colons() {
        let file = parse("GET http://a/\nCookie: sid=1; t=12:30:00\n");
        assert_eq!(
            file.requests[0].headers,
            vec![("Cookie".to_string(), "sid=1; t=12:30:00".to_string())]
        );
    }

    #[test]
    fn defaults_method_to_get_for_bare_url() {
        let file = parse("http://a/\n");
        assert_eq!(file.requests[0].method, "GET");
        assert_eq!(file.requests[0].url, "http://a/");
    }

    #[test]
    fn accepts_custom_alphabetic_method() {
        let file = parse("PURGE http://a/\n");
        assert_eq!(file.requests[0].method, "PURGE");
    }

    #[test]
    fn trailing_separator_without_request_is_ignored() {
        let file = parse("GET http://a/\n### trailing\n");
        assert_eq!(file.requests.len(), 1);
    }

    #[test]
    fn empty_file_reports_no_requests() {
        let err = parse_str("### only a name\n# comment\n", "t.http").unwrap_err();
        assert!(matches!(err, HttpcError::NoRequests(_)));
    }

    #[test]
    fn malformed_header_reports_line() {
        let err = parse_str("GET http://a/\nnot-a-header\n", "t.http").unwrap_err();
        match err {
            HttpcError::InvalidHeader { line, .. } => assert_eq!(line, 2),
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn select_by_name_index_and_default() {
        let file = parse("### one\nGET http://a/\n### two\nGET http://b/\n");
        assert_eq!(file.select(Some("two"), None).unwrap().url, "http://b/");
        assert_eq!(file.select(None, Some(0)).unwrap().url, "http://a/");
        assert_eq!(file.select(None, None).unwrap().url, "http://a/");
        assert!(file.select(Some("missing"), None).is_err());
        assert!(file.select(None, Some(9)).is_err());
    }

    #[test]
    fn body_may_contain_blank_lines() {
        let file = parse("POST http://a/\n\nline1\n\nline2\n");
        assert_eq!(file.requests[0].body.as_deref(), Some("line1\n\nline2"));
    }
}
