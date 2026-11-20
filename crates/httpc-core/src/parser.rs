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
//!   leading comment (`#`, `//`) and directive (`>>`, `>>!`) lines are
//!   stripped before the body starts.
//! - Comments (`#`, `//`) are recognized in the request-line/header
//!   section and at the start of the body, never inside body content.
//! - `# @directive` comments become [`RequestFlags`].
//! - Response-save directives (`>>`, `>>!`) are recognized and ignored
//!   (saving is not implemented yet).
//! - File body references (`< file`) and response handler scripts
//!   (`> ...`) are rejected with [`HttpcError::Unsupported`].

use std::path::{Path, PathBuf};

use crate::error::{HttpcError, Result};

/// Per-request flags parsed from `# @name` directive comments.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RequestFlags {
    /// `# @no-redirect` — do not follow redirects for this request.
    pub no_redirect: bool,
    /// `# @no-cookie-jar` — do not reuse stored cookies.
    pub no_cookie_jar: bool,
    /// `# @no-auto-encoding` — send the body exactly as written.
    pub no_auto_encoding: bool,
}

/// A single request parsed from a `.http` file. Values may still contain
/// unresolved `{{variable}}` placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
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
}

/// All requests parsed from one `.http` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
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

/// Read and parse a `.http` file from disk.
pub fn parse_file(path: impl AsRef<Path>) -> Result<HttpFile> {
    let path = path.as_ref();
    let content = std::fs::read_to_string(path).map_err(|source| HttpcError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    parse_str(&content, path)
}

/// Parse `.http` content already in memory.
pub fn parse_str(content: &str, path: impl AsRef<Path>) -> Result<HttpFile> {
    let path = path.as_ref().to_path_buf();
    // Strip UTF-8 BOM (Windows editors add it) and normalize all line endings.
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();

    let mut requests = Vec::new();
    let mut block: Vec<(usize, &str)> = Vec::new();
    // Name set by the most recent `###` line; applies to the next block.
    let mut pending_name: Option<String> = None;

    for (idx, line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        if let Some(rest) = line.strip_prefix("###") {
            if let Some(req) = parse_block(&block, pending_name.take(), &path)? {
                requests.push(req);
            }
            block.clear();
            let name = rest.trim();
            pending_name = Some(name.to_string()).filter(|n| !n.is_empty());
            continue;
        }
        block.push((line_no, line));
    }
    if let Some(req) = parse_block(&block, pending_name, &path)? {
        requests.push(req);
    }

    if requests.is_empty() {
        return Err(HttpcError::NoRequests(path));
    }
    Ok(HttpFile { path, requests })
}

/// Parse one block of lines into a request. Returns `None` for blocks that
/// contain no request line (e.g. a trailing `###` or comment-only block).
fn parse_block(
    lines: &[(usize, &str)],
    name: Option<String>,
    path: &Path,
) -> Result<Option<HttpRequest>> {
    let mut directives: Vec<&str> = Vec::new();

    // Phase 1: locate the request line (skip blanks, comments, directives;
    // reject unsupported constructs with a clear error).
    let mut i = 0;
    while i < lines.len() {
        let (line_no, line) = lines[i];
        if let Some(comment) = comment_content(line) {
            if let Some(directive) = directive_name(comment) {
                directives.push(directive);
            }
            i += 1;
            continue;
        }
        if line.trim().is_empty() || is_save_directive(line) {
            i += 1;
            continue;
        }
        if let Some(feature) = unsupported_feature(line) {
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
    i += 1;

    // Phase 2: headers until the first blank line, then body. Comments and
    // save directives are stripped while the body has not started yet.
    let mut headers = Vec::new();
    let mut body_lines: Vec<&str> = Vec::new();
    let mut in_body = false;
    while i < lines.len() {
        let (line_no, line) = lines[i];
        if in_body {
            let body_started = !body_lines.is_empty();
            if !body_started
                && (line.trim().is_empty()
                    || comment_content(line).is_some()
                    || is_save_directive(line))
            {
                // Leading comments/directives/blanks are not body content.
            } else if !body_started && let Some(feature) = unsupported_feature(line) {
                return Err(HttpcError::Unsupported {
                    path: path.to_path_buf(),
                    line: line_no,
                    feature: feature.to_string(),
                });
            } else {
                body_lines.push(line);
            }
        } else if line.trim().is_empty() {
            in_body = true;
        } else if let Some(comment) = comment_content(line) {
            if let Some(directive) = directive_name(comment) {
                directives.push(directive);
            }
        } else if is_save_directive(line) {
            // `>>` / `>>!` response-save: recognized, not yet implemented.
        } else if let Some(feature) = unsupported_feature(line) {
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
        }
        i += 1;
    }
    // Trailing blank lines are structural (file ending, blank line before
    // the next `###`), not body content — drop them. Internal blank lines
    // are preserved.
    while body_lines.last().is_some_and(|line| line.trim().is_empty()) {
        body_lines.pop();
    }
    let body = if in_body && !body_lines.is_empty() {
        Some(body_lines.join("\n"))
    } else {
        None
    };

    Ok(Some(HttpRequest {
        name,
        method,
        url,
        headers,
        body,
        line: req_line_no,
        flags: flags_from_directives(&directives),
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

/// `>>` / `>>!` response-save directives.
fn is_save_directive(line: &str) -> bool {
    line.trim_start().starts_with(">>")
}

/// Constructs we recognize but cannot execute yet, with a display name
/// for the error message. `None` for ordinary lines.
fn unsupported_feature(line: &str) -> Option<&'static str> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('<') {
        return Some("file body reference (`< file`)");
    }
    if trimmed.starts_with('>') {
        // Single `>` (script) only; `>>` save directives are handled
        // separately and ignored.
        return Some("response handler script (`> ...`)");
    }
    None
}

/// Build flags from collected `@directive` names. Unknown directives are
/// ignored (forward compatibility).
fn flags_from_directives(directives: &[&str]) -> RequestFlags {
    let mut flags = RequestFlags::default();
    for directive in directives {
        match *directive {
            "no-redirect" => flags.no_redirect = true,
            "no-cookie-jar" => flags.no_cookie_jar = true,
            "no-auto-encoding" => flags.no_auto_encoding = true,
            _ => {}
        }
    }
    flags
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
        assert_eq!(
            req.body.as_deref(),
            Some("body line\n// kept inside body")
        );
    }

    #[test]
    fn leading_body_comments_and_save_directives_are_stripped() {
        let file = parse(
            "GET http://a/\n\
             \n\
             // file will be named my-response.json\n\
             >> my-response.json\n",
        );
        let req = &file.requests[0];
        assert_eq!(req.body, None, "comments/>> before body are not content");
    }

    #[test]
    fn save_directive_in_header_section_is_ignored() {
        let file = parse(
            "GET http://a/\n\
             Accept: application/json\n\
             >>! forced.json\n",
        );
        let req = &file.requests[0];
        assert_eq!(req.headers.len(), 1);
        assert_eq!(req.body, None);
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
    fn file_reference_is_rejected_with_clear_error() {
        let err = parse_str(
            "POST http://a/\nContent-Type: text/plain\n\n< ./data.txt\n",
            "t.http",
        )
        .unwrap_err();
        match err {
            HttpcError::Unsupported { line, feature, .. } => {
                assert_eq!(line, 4);
                assert!(feature.contains("file body reference"));
            }
            other => panic!("unexpected error: {other}"),
        }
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
    fn header_value_keeps_colons() {
        let file = parse("GET http://a/\nCookie: sid=1; t=12:30:00\n");
        assert_eq!(
            file.requests[0].headers,
            vec![(
                "Cookie".to_string(),
                "sid=1; t=12:30:00".to_string()
            )]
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
        assert_eq!(
            file.select(Some("two"), None).unwrap().url,
            "http://b/"
        );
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
