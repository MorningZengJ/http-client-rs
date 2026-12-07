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
use std::time::Duration;

use crate::FileAccessPolicy;
use crate::error::{HttpcError, Result};

/// The protocol version requested on the request line. A missing token
/// lets reqwest negotiate its default (HTTP/2 over TLS where available).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum HttpVersion {
    #[serde(rename = "HTTP/1.0")]
    Http10,
    #[serde(rename = "HTTP/1.1")]
    Http11,
    #[serde(rename = "HTTP/2")]
    Http2,
    /// `HTTP/2 (Prior Knowledge)` — cleartext h2c, no ALPN upgrade.
    #[serde(rename = "HTTP/2 (Prior Knowledge)")]
    Http2PriorKnowledge,
    #[serde(rename = "HTTP/3")]
    Http3,
}

/// Per-request flags parsed from `# @name` directive comments.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct RequestFlags {
    /// `# @no-redirect` — do not follow redirects for this request.
    pub no_redirect: bool,
    /// `# @no-cookie-jar` — do not reuse stored cookies.
    pub no_cookie_jar: bool,
    /// `# @no-auto-encoding` — send the body exactly as written.
    pub no_auto_encoding: bool,
    /// `# @no-log` — do not record this request in the GUI history.
    pub no_log: bool,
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

/// Which side of the request a handler script runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScriptKind {
    PreRequest,
    ResponseHandler,
}

/// One handler script attached to a request. Inline source keeps the
/// original `.http` line so JS stacks can be mapped back to the editor.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum ScriptSource {
    Inline {
        /// Text between `{%` and `%}`. The opener line's remainder is
        /// the first source line, so JS line numbers map 1:1 to `.http`
        /// lines once the wrapper offset is applied.
        source: String,
        /// 1-based line of the opening `<` / `>` line.
        line: usize,
    },
    /// External JavaScript handler: `< scripts/pre.js` / `> scripts/post.js`.
    File {
        /// Path relative to the `.http` file.
        path: String,
        /// 1-based line of the directive in the `.http` file.
        line: usize,
    },
}

/// Per-request proxy override from `# @proxy <url>` / `# @no-proxy`.
///
/// `None` on [`HttpRequest`] keeps the run-wide proxy setting. A manual
/// value is resolved after `{{variable}}` substitution and accepts
/// `http://`, `https://`, `socks5://`, or a bare `host:port`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RequestProxy {
    /// `# @no-proxy` or `# @proxy direct` — bypass every proxy setting.
    Direct,
    /// Use this proxy regardless of the run-wide setting.
    Manual(String),
}

/// Serialize for history/UI without leaking proxy credentials. The
/// execution path keeps the resolved URL in memory; only the serialized
/// request (and therefore `RunResult`/history) is redacted.
impl serde::Serialize for RequestProxy {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeStruct;
        match self {
            Self::Direct => {
                let mut state = serializer.serialize_struct("RequestProxy", 1)?;
                state.serialize_field("kind", "direct")?;
                state.end()
            }
            Self::Manual(url) => {
                let mut state = serializer.serialize_struct("RequestProxy", 2)?;
                state.serialize_field("kind", "manual")?;
                state.serialize_field("url", &redact_proxy_url(url))?;
                state.end()
            }
        }
    }
}

/// Strip userinfo from a proxy URL for display. An unparseable value is
/// replaced entirely — a malformed URL may still contain a password.
fn redact_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let normalized = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let Ok(mut url) = reqwest::Url::parse(&normalized) else {
        return "<invalid proxy URL>".to_string();
    };
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.to_string()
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
    /// Requested HTTP protocol version from the request line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<HttpVersion>,
    /// `@timeout` — read timeout for new packets on established
    /// connections. `None` keeps the run-wide option.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout: Option<Duration>,
    /// `@connection-timeout` — timeout for establishing a connection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection_timeout: Option<Duration>,
    /// `@proxy` / `@no-proxy` — per-request override of the run-wide
    /// proxy. `None` inherits the run setting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy: Option<RequestProxy>,
    /// `< {% ... %}` scripts, executed before variable substitution.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pre_scripts: Vec<ScriptSource>,
    /// `> {% ... %}` scripts, executed after the response arrives.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub response_scripts: Vec<ScriptSource>,
}

/// All requests parsed from one `.http` file.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct HttpFile {
    pub path: PathBuf,
    pub requests: Vec<HttpRequest>,
    /// In-place `@name = value` definitions; file-scoped and available
    /// to every request in this file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub file_variables: Vec<(String, String)>,
    /// File-level `={% ... %}` / `= path.js` common block. Its imports
    /// are shared with every pre-request/response script in the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub common_script: Option<ScriptSource>,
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
    /// In-place variables declared before this block's request line.
    pub(crate) file_variables: Vec<(String, String)>,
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

/// Pull a leading `={% ... %}` / `= path.js` common block out of the
/// buffer. The block's lines are blanked (preserving line numbers) so
/// the normal block parser never mistakes `={` for a request line.
fn extract_common_script(content: &str, path: &Path) -> Result<(String, Option<ScriptSource>)> {
    let normalized =
        crate::text::normalize_line_endings(crate::text::strip_bom(content)).into_owned();
    let mut lines: Vec<String> = normalized.split('\n').map(str::to_string).collect();
    let mut i = 0;
    while i < lines.len() && (lines[i].trim().is_empty() || comment_content(&lines[i]).is_some()) {
        i += 1;
    }
    if i >= lines.len() {
        return Ok((normalized, None));
    }
    let trimmed = lines[i].trim_start();
    let Some(rest) = trimmed.strip_prefix('=') else {
        return Ok((normalized, None));
    };
    let rest = rest.trim_start();
    if let Some(first_rest) = rest.strip_prefix("{%") {
        let opening = i + 1;
        let mut source_lines = Vec::new();
        let first_trimmed = first_rest.trim_end();
        let end = if let Some(content) = first_trimmed.strip_suffix("%}") {
            source_lines.push(content.to_string());
            i
        } else {
            source_lines.push(first_rest.to_string());
            let mut end = None;
            for (offset, line) in lines.iter().enumerate().skip(i + 1) {
                let trimmed = line.trim_end();
                if let Some(content) = trimmed.strip_suffix("%}") {
                    source_lines.push(content.to_string());
                    end = Some(offset);
                    break;
                }
                source_lines.push(line.clone());
            }
            end.ok_or_else(|| HttpcError::Parse {
                path: path.to_path_buf(),
                line: opening,
                message: "unterminated `{% ... %}` common block: missing `%}`".to_string(),
            })?
        };
        for line in lines.iter_mut().take(end + 1).skip(i) {
            line.clear();
        }
        return Ok((
            lines.join("\n"),
            Some(ScriptSource::Inline {
                source: source_lines.join("\n"),
                line: opening,
            }),
        ));
    }
    let candidate = rest.trim().to_string();
    let lower = candidate.to_ascii_lowercase();
    if lower.ends_with(".js") || lower.ends_with(".mjs") || lower.ends_with(".cjs") {
        lines[i].clear();
        return Ok((
            lines.join("\n"),
            Some(ScriptSource::File {
                path: candidate,
                line: i + 1,
            }),
        ));
    }
    Ok((normalized, None))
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
    // In-place variables declared before the first `###` belong to the
    // following request block; carry them across heading boundaries.
    let mut carry: Vec<(String, String)> = Vec::new();
    // Name set by the most recent `###` line; applies to the next block.
    let mut pending_name: Option<String> = None;
    // A `###` inside a `{% ... %}` block is JS, not a request separator.
    let mut in_script = false;

    for (idx, line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        if in_script {
            block.push((line_no, line));
            if line.trim_end().ends_with("%}") {
                in_script = false;
            }
            continue;
        }
        if let Some((_, rest)) = script_start(line) {
            block.push((line_no, line));
            if !rest.trim_end().ends_with("%}") {
                in_script = true;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("###") {
            if let Some(parsed) = parse_block(
                &block,
                pending_name.take(),
                path,
                file_access,
                expand_body_refs,
                &mut carry,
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
    if let Some(parsed) = parse_block(
        &block,
        pending_name,
        path,
        file_access,
        expand_body_refs,
        &mut carry,
    )? {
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
    /// Raw `@directive` text (after `@`) plus the source line, parsed
    /// once the block's path is available for error messages.
    directives: Vec<(usize, String)>,
    save_targets: Vec<SaveTarget>,
    extract: Vec<ExtractRule>,
    pre_scripts: Vec<ScriptSource>,
    response_scripts: Vec<ScriptSource>,
    file_variables: Vec<(String, String)>,
}

impl BlockParts {
    /// Classify a comment/directive line outside established body content;
    /// returns `true` when the line was consumed.
    fn consume_line(&mut self, line_no: usize, line: &str) -> bool {
        if let Some(comment) = comment_content(line) {
            if let Some(directive) = comment.strip_prefix('@') {
                self.directives.push((line_no, directive.to_string()));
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
    carry: &mut Vec<(String, String)>,
) -> Result<Option<RequestBlock>> {
    let mut parts = BlockParts {
        file_variables: std::mem::take(carry),
        ..BlockParts::default()
    };

    // Phase 1: locate the request line (skip blanks, comments, directives;
    // reject constructs that cannot work in this position).
    let mut i = 0;
    while i < lines.len() {
        let (line_no, line) = lines[i];
        if let Some((name, value)) = parse_in_place_variable(line) {
            parts.file_variables.push((name, value));
            i += 1;
            continue;
        }
        if let Some((kind, script_path)) = script_file_start(line) {
            match kind {
                ScriptKind::PreRequest => {
                    parts.pre_scripts.push(ScriptSource::File {
                        path: script_path,
                        line: line_no,
                    });
                    i += 1;
                    continue;
                }
                ScriptKind::ResponseHandler => {
                    return Err(HttpcError::Parse {
                        path: path.to_path_buf(),
                        line: line_no,
                        message: "response handler script must appear after the request line"
                            .to_string(),
                    });
                }
            }
        }
        if let Some((kind, _)) = script_start(line) {
            match kind {
                ScriptKind::PreRequest => {
                    let (script, end) = parse_script_block(lines, i, path)?;
                    parts.pre_scripts.push(script);
                    i = end + 1;
                    continue;
                }
                ScriptKind::ResponseHandler => {
                    return Err(HttpcError::Parse {
                        path: path.to_path_buf(),
                        line: line_no,
                        message: "response handler script must appear after the request line"
                            .to_string(),
                    });
                }
            }
        }
        if parts.consume_line(line_no, line) {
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
        carry.append(&mut parts.file_variables);
        return Ok(None);
    }
    let (req_line_no, req_line) = lines[i];
    let (method, url, version) =
        parse_request_line(req_line).map_err(|message| HttpcError::Parse {
            path: path.to_path_buf(),
            line: req_line_no,
            message,
        })?;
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
            // `< path` in the body is a body file reference, even when
            // the file name ends in `.js`; only `> path.js` is a
            // response handler here.
            if let Some((ScriptKind::ResponseHandler, script_path)) = script_file_start(line) {
                parts.response_scripts.push(ScriptSource::File {
                    path: script_path,
                    line: line_no,
                });
                i += 1;
                continue;
            }
            if let Some((kind, _)) = script_start(line) {
                match kind {
                    ScriptKind::ResponseHandler => {
                        let (script, end) = parse_script_block(lines, i, path)?;
                        parts.response_scripts.push(script);
                        i = end + 1;
                        continue;
                    }
                    ScriptKind::PreRequest => {
                        return Err(HttpcError::Parse {
                            path: path.to_path_buf(),
                            line: line_no,
                            message: "pre-request script must appear before the request line"
                                .to_string(),
                        });
                    }
                }
            }
            let body_started = !body_lines.is_empty();
            if !body_started && (line.trim().is_empty() || parts.consume_line(line_no, line)) {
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
        } else if let Some((ScriptKind::ResponseHandler, script_path)) = script_file_start(line) {
            parts.response_scripts.push(ScriptSource::File {
                path: script_path,
                line: line_no,
            });
            i += 1;
            continue;
        } else if let Some((kind, _)) = script_start(line) {
            match kind {
                ScriptKind::ResponseHandler => {
                    let (script, end) = parse_script_block(lines, i, path)?;
                    parts.response_scripts.push(script);
                    i = end + 1;
                    continue;
                }
                ScriptKind::PreRequest => {
                    return Err(HttpcError::Parse {
                        path: path.to_path_buf(),
                        line: line_no,
                        message: "pre-request script must appear before the request line"
                            .to_string(),
                    });
                }
            }
        } else if parts.consume_line(line_no, line) {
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

    let directives = apply_directives(&parts.directives, path)?;

    Ok(Some(RequestBlock {
        request: HttpRequest {
            name,
            method,
            url,
            headers,
            body,
            line: req_line_no,
            flags: directives.flags,
            save_targets: parts.save_targets,
            extract: parts.extract,
            version,
            timeout: directives.timeout,
            connection_timeout: directives.connection_timeout,
            proxy: directives.proxy,
            pre_scripts: parts.pre_scripts,
            response_scripts: parts.response_scripts,
        },
        header_end_line,
        file_variables: parts.file_variables,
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

/// One parsed `@directive`. Unknown names stay forward-compatible; a
/// malformed value on a known directive is a parse error.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Directive {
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
fn parse_directive(raw: &str) -> std::result::Result<Directive, String> {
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
fn parse_duration(raw: &str, name: &str) -> std::result::Result<Duration, String> {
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
struct AppliedDirectives {
    flags: RequestFlags,
    timeout: Option<Duration>,
    connection_timeout: Option<Duration>,
    proxy: Option<RequestProxy>,
}

/// Apply collected directives in file order. The last timeout/proxy
/// wins; booleans OR together.
fn apply_directives(directives: &[(usize, String)], path: &Path) -> Result<AppliedDirectives> {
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

/// In-place variable declaration: `@name = value`. Bare `@name` (no
/// `=`) is not a declaration; `# @directive` comments are handled as
/// comments before this check.
fn parse_in_place_variable(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix('@')?;
    let (name, value) = rest.split_once('=')?;
    let name = name.trim();
    if name.is_empty() || name.contains(char::is_whitespace) {
        return None;
    }
    Some((name.to_string(), value.trim().to_string()))
}

/// Recognize an external handler-script line: `< scripts/pre.js` /
/// `> scripts/post.js`. Only JavaScript extensions are accepted; a bare
/// `> name = source` extraction rule wins over the file form.
fn script_file_start(line: &str) -> Option<(ScriptKind, String)> {
    let trimmed = line.trim_start();
    let (kind, rest) = if let Some(rest) = trimmed.strip_prefix('<') {
        if rest.starts_with('>') {
            return None;
        }
        (ScriptKind::PreRequest, rest)
    } else {
        let rest = trimmed.strip_prefix('>')?;
        if rest.starts_with('>') {
            return None;
        }
        (ScriptKind::ResponseHandler, rest)
    };
    let path = rest.trim();
    if path.is_empty() || path.starts_with("{%") || path.contains('=') {
        return None;
    }
    let lower = path.to_ascii_lowercase();
    if !(lower.ends_with(".js") || lower.ends_with(".mjs") || lower.ends_with(".cjs")) {
        return None;
    }
    Some((kind, path.to_string()))
}

/// Recognize a handler-script opener. `>>` save directives and `<>`
/// response references are excluded; `< file` is not a script because
/// the text after `<` does not start with `{%`.
fn script_start(line: &str) -> Option<(ScriptKind, &str)> {
    let trimmed = line.trim_start();
    let (kind, rest) = if let Some(rest) = trimmed.strip_prefix('<') {
        if rest.starts_with('>') {
            return None;
        }
        (ScriptKind::PreRequest, rest)
    } else {
        let rest = trimmed.strip_prefix('>')?;
        if rest.starts_with('>') {
            return None;
        }
        (ScriptKind::ResponseHandler, rest)
    };
    let rest = rest.trim_start();
    let body = rest.strip_prefix("{%")?;
    Some((kind, body))
}

/// Parse one `{% ... %}` block starting at `start`. Returns the script
/// and the index of its closing line. The source preserves one line per
/// `.http` line: the opener's remainder is source line 1.
fn parse_script_block(
    lines: &[(usize, &str)],
    start: usize,
    path: &Path,
) -> Result<(ScriptSource, usize)> {
    let (opening_line, opening_text) = lines[start];
    let (_, first_rest) =
        script_start(opening_text).expect("parse_script_block is only called for script openers");
    let mut source_lines: Vec<&str> = Vec::new();
    let first_trimmed = first_rest.trim_end();
    if let Some(content) = first_trimmed.strip_suffix("%}") {
        source_lines.push(content);
        return Ok((
            ScriptSource::Inline {
                source: source_lines.join("\n"),
                line: opening_line,
            },
            start,
        ));
    }
    source_lines.push(first_rest);
    for (offset, (_, line)) in lines.iter().enumerate().skip(start + 1) {
        let trimmed = line.trim_end();
        if let Some(content) = trimmed.strip_suffix("%}") {
            source_lines.push(content);
            return Ok((
                ScriptSource::Inline {
                    source: source_lines.join("\n"),
                    line: opening_line,
                },
                offset,
            ));
        }
        source_lines.push(line);
    }
    Err(HttpcError::Parse {
        path: path.to_path_buf(),
        line: opening_line,
        message: "unterminated `{% ... %}` script: missing `%}`".to_string(),
    })
}

/// 0-based inclusive line ranges covered by handler scripts, tolerant of
/// an unterminated final block. Editors use this to skip scripts when
/// scanning for variables, file references, folding regions, etc.
pub(crate) fn script_line_ranges(content: &str) -> Vec<(usize, usize)> {
    let normalized = crate::text::normalize_line_endings(content);
    let lines: Vec<&str> = normalized.lines().collect();
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, line) in lines.iter().enumerate() {
        let opens = script_start(line).is_some() || common_script_start(line);
        match start {
            None => {
                if opens {
                    if line.trim_end().ends_with("%}") {
                        out.push((idx, idx));
                    } else {
                        start = Some(idx);
                    }
                }
            }
            Some(from) => {
                if line.trim_end().ends_with("%}") {
                    out.push((from, idx));
                    start = None;
                }
            }
        }
    }
    if let Some(from) = start {
        out.push((from, lines.len().saturating_sub(1)));
    }
    out
}

/// File-level `={% ... %}` opener (common block). The block is removed
/// before normal parsing, but editor scanners still need its range.
fn common_script_start(line: &str) -> bool {
    line.trim_start()
        .strip_prefix('=')
        .map(|rest| rest.trim_start().starts_with("{%"))
        .unwrap_or(false)
}

/// Whether a 0-based line falls inside any script range.
pub(crate) fn line_in_script_ranges(ranges: &[(usize, usize)], line: usize) -> bool {
    ranges
        .iter()
        .any(|(start, end)| line >= *start && line <= *end)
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

pub(crate) fn read_file_ref(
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

/// Split a request line into method, URL, and an optional protocol
/// version token. A leading all-alphabetic token followed by more
/// content is treated as the method; otherwise the whole line is the
/// URL and the method defaults to `GET`.
fn parse_request_line(
    line: &str,
) -> std::result::Result<(String, String, Option<HttpVersion>), String> {
    let (line, version) = split_protocol_suffix(line.trim())?;
    let parsed = match line.split_once(char::is_whitespace) {
        Some((first, rest))
            if !first.is_empty()
                && first.chars().all(|c| c.is_ascii_alphabetic())
                && !rest.trim().is_empty() =>
        {
            (first.to_ascii_uppercase(), rest.trim().to_string())
        }
        _ => ("GET".to_string(), line.to_string()),
    };
    Ok((parsed.0, parsed.1, version))
}

/// Split a trailing protocol token. Longest match first, so
/// `HTTP/2 (Prior Knowledge)` wins over `HTTP/2`. Only a space-separated
/// trailing token is considered; URL path segments are untouched.
fn split_protocol_suffix(line: &str) -> std::result::Result<(&str, Option<HttpVersion>), String> {
    const SUFFIXES: &[(&str, HttpVersion)] = &[
        (
            " HTTP/2 (Prior Knowledge)",
            HttpVersion::Http2PriorKnowledge,
        ),
        (" HTTP/3", HttpVersion::Http3),
        (" HTTP/2", HttpVersion::Http2),
        (" HTTP/1.1", HttpVersion::Http11),
        (" HTTP/1.0", HttpVersion::Http10),
    ];
    for (suffix, version) in SUFFIXES {
        if let Some(stripped) = strip_ascii_suffix(line, suffix) {
            return Ok((stripped.trim_end(), Some(*version)));
        }
    }
    // A trailing `HTTP/...`-looking token that we do not recognize is a
    // typo, not part of the URL. This matches the error users need.
    if let Some((_, token)) = line.rsplit_once(char::is_whitespace)
        && token.to_ascii_uppercase().starts_with("HTTP/")
    {
        return Err(format!("unsupported HTTP version token `{token}`"));
    }
    Ok((line, None))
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
    fn parses_inline_pre_and_response_scripts() {
        let file = parse(
            "< {% request.variables.set(\"pet\", \"Bella\") %}\n\
             POST http://a/pets/{{pet}}\n\
             Content-Type: application/json\n\
             > {%\n\
             client.test(\"ok\", () => client.assert(response.status === 200));\n\
             %}\n\
             \n\
             {\"name\":\"Bella\"}\n",
        );
        let request = &file.requests[0];
        assert_eq!(request.pre_scripts.len(), 1);
        assert_eq!(request.response_scripts.len(), 1);
        assert_eq!(request.body.as_deref(), Some("{\"name\":\"Bella\"}"));

        match &request.pre_scripts[0] {
            ScriptSource::Inline { source, line } => {
                assert_eq!(*line, 1);
                assert!(source.contains("request.variables.set"), "{source:?}");
            }
            other => panic!("expected inline pre-script, got {other:?}"),
        }
        match &request.response_scripts[0] {
            ScriptSource::Inline { source, line } => {
                assert_eq!(*line, 4);
                assert!(source.contains("client.test"), "{source:?}");
                assert!(!source.contains("%}"), "closing marker must be stripped");
            }
            other => panic!("expected inline response script, got {other:?}"),
        }
    }

    #[test]
    fn hash_separator_inside_script_does_not_split_the_block() {
        let file = parse(
            "GET http://a/\n\
             > {%\n\
             ### still javascript\n\
             const x = 1;\n\
             %}\n\
             ### next\n\
             GET http://b/\n",
        );
        assert_eq!(file.requests.len(), 2);
        assert_eq!(file.requests[0].response_scripts.len(), 1);
    }

    #[test]
    fn misplaced_scripts_are_rejected() {
        match parse_str("> {%\nclient.log(1);\n%}\nGET http://a/\n", "t.http").unwrap_err() {
            HttpcError::Parse { line, message, .. } => {
                assert_eq!(line, 1);
                assert!(message.contains("after the request line"), "{message}");
            }
            other => panic!("unexpected error: {other}"),
        }
        match parse_str("GET http://a/\n< {%\nclient.log(1);\n%}\n", "t.http").unwrap_err() {
            HttpcError::Parse { line, message, .. } => {
                assert_eq!(line, 2);
                assert!(message.contains("before the request line"), "{message}");
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn unterminated_script_reports_opening_line() {
        let err = parse_str("GET http://a/\n> {%\nclient.log(1);\n", "t.http").unwrap_err();
        match err {
            HttpcError::Parse { line, message, .. } => {
                assert_eq!(line, 2);
                assert!(message.contains("missing `%}`"), "{message}");
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn script_line_ranges_cover_openers_and_closers() {
        let content = "GET http://a/\n> {%\nclient.log(1);\n%}\n### next\nGET http://b/\n";
        assert_eq!(script_line_ranges(content), vec![(1, 3)]);

        let same_line = "GET http://a/\n> {% client.log(1); %}\n";
        assert_eq!(script_line_ranges(same_line), vec![(1, 1)]);

        // Unterminated: the range runs to EOF so scanners stay out of JS.
        let unterminated = "GET http://a/\n> {%\nclient.log(1);\n";
        assert_eq!(script_line_ranges(unterminated), vec![(1, 2)]);

        // File-level common block: its JS must also be excluded from
        // `.http` diagnostics/completions.
        let common = "={%\nimport { x } from './m.js';\n%}\nGET http://a/\n";
        assert_eq!(script_line_ranges(common), vec![(0, 2)]);
    }

    #[test]
    fn response_references_inside_scripts_are_ignored() {
        let content = "GET http://a/\n\
             > {%\n\
             const fake = \"<> inside.txt\";\n\
             %}\n\
             <> real.txt\n";
        assert_eq!(response_reference_paths(content), vec!["real.txt"]);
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
    fn js_body_file_reference_is_not_a_pre_script() {
        let dir = TempDir::new("parser-js-body");
        dir.write("payload.js", "console.log('body')");
        let http = dir.write("t.http", "POST http://a/\n\n< ./payload.js\n");
        let file = parse_file(&http).unwrap();
        assert!(file.requests[0].pre_scripts.is_empty());
        assert_eq!(
            file.requests[0].body.as_deref(),
            Some("console.log('body')")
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
             # @no-log\n\
             GET http://a/\n",
        );
        let flags = file.requests[0].flags;
        assert!(flags.no_redirect);
        assert!(flags.no_cookie_jar);
        assert!(flags.no_auto_encoding);
        assert!(flags.no_log);
    }

    #[test]
    fn parses_inline_and_file_common_blocks() {
        let file = parse("={%\nimport { x } from './m.js';\n%}\nGET http://a/\n");
        match file.common_script.as_ref().expect("common block") {
            ScriptSource::Inline { source, line } => {
                assert_eq!(*line, 1);
                assert!(source.contains("import { x }"), "{source:?}");
            }
            other => panic!("expected inline common block, got {other:?}"),
        }
        assert_eq!(file.requests.len(), 1);

        let file = parse("= common.js\nGET http://a/\n");
        match file.common_script.as_ref().expect("file common block") {
            ScriptSource::File { path, line } => {
                assert_eq!(path, "common.js");
                assert_eq!(*line, 1);
            }
            other => panic!("expected file common block, got {other:?}"),
        }
    }

    #[test]
    fn parses_external_script_files() {
        let file = parse(
            "< scripts/pre.js\n\
             GET http://a/\n\
             > scripts/post.js\n",
        );
        assert_eq!(file.requests[0].pre_scripts.len(), 1);
        assert_eq!(file.requests[0].response_scripts.len(), 1);
        assert!(matches!(
            &file.requests[0].pre_scripts[0],
            ScriptSource::File { path, line: 1 } if path == "scripts/pre.js"
        ));
        assert!(matches!(
            &file.requests[0].response_scripts[0],
            ScriptSource::File { path, line: 3 } if path == "scripts/post.js"
        ));
        // `> token = script.js` is an extraction rule, not a file script.
        let file = parse("GET http://a/\n> token = script.js\n");
        assert_eq!(file.requests[0].extract[0].source, "script.js");
    }

    #[test]
    fn parses_in_place_file_variables() {
        let file = parse(
            "@host = example.org\n\
             @token=abc\n\
             GET {{host}}/x\n\
             ###\n\
             GET {{host}}/y\n",
        );
        assert_eq!(
            file.file_variables,
            vec![
                ("host".to_string(), "example.org".to_string()),
                ("token".to_string(), "abc".to_string()),
            ]
        );
        assert_eq!(file.requests.len(), 2);
        assert_eq!(file.requests[0].url, "{{host}}/x");
    }

    #[test]
    fn in_place_variables_before_the_first_heading_survive() {
        let file = parse(
            "={%\nconst marker = 1;\n%}\n\
             \n\
             @items = [\"a\", \"b\"]\n\
             \n\
             ### first\n\
             GET http://a/{{items}}\n",
        );
        assert_eq!(
            file.file_variables,
            vec![("items".to_string(), "[\"a\", \"b\"]".to_string())]
        );
        assert_eq!(file.requests.len(), 1);
        assert_eq!(file.requests[0].url, "http://a/{{items}}");
    }

    #[test]
    fn parses_timeout_directives_with_units() {
        let file = parse(
            "GET http://a/\n\
             # @timeout 600\n\
             // @connection-timeout 2 m\n",
        );
        assert_eq!(file.requests[0].timeout, Some(Duration::from_secs(600)));
        assert_eq!(
            file.requests[0].connection_timeout,
            Some(Duration::from_secs(120))
        );

        let file = parse("GET http://a/\n# @timeout 100 ms\n");
        assert_eq!(file.requests[0].timeout, Some(Duration::from_millis(100)));

        let file = parse("GET http://a/\n# @timeout=5s\n");
        assert_eq!(file.requests[0].timeout, Some(Duration::from_secs(5)));
    }

    #[test]
    fn rejects_malformed_timeout_directives() {
        for (content, needle) in [
            ("GET http://a/\n# @timeout\n", "requires a duration"),
            ("GET http://a/\n# @timeout 0\n", "greater than zero"),
            ("GET http://a/\n# @timeout 1.5s\n", "unknown time unit"),
            ("GET http://a/\n# @timeout 2h\n", "unknown time unit"),
            ("GET http://a/\n# @no-redirect 1\n", "takes no value"),
        ] {
            match parse_str(content, "t.http").unwrap_err() {
                HttpcError::Parse { line, message, .. } => {
                    assert_eq!(line, 2, "{content:?}");
                    assert!(message.contains(needle), "{message:?}");
                }
                other => panic!("unexpected error for {content:?}: {other}"),
            }
        }
    }

    #[test]
    fn parses_proxy_directives() {
        let file = parse("GET http://a/\n# @proxy http://127.0.0.1:8080\n");
        assert_eq!(
            file.requests[0].proxy,
            Some(RequestProxy::Manual("http://127.0.0.1:8080".into()))
        );

        let file = parse("GET http://a/\n# @proxy=https://proxy.example:443\n");
        assert_eq!(
            file.requests[0].proxy,
            Some(RequestProxy::Manual("https://proxy.example:443".into()))
        );

        for content in [
            "GET http://a/\n# @proxy direct\n",
            "GET http://a/\n# @proxy none\n",
            "GET http://a/\n# @no-proxy\n",
        ] {
            assert_eq!(
                parse(content).requests[0].proxy,
                Some(RequestProxy::Direct),
                "{content:?}"
            );
        }

        // A variable for the whole URL stays unresolved until the run.
        let file = parse("GET http://a/\n# @proxy {{proxy_url}}\n");
        assert_eq!(
            file.requests[0].proxy,
            Some(RequestProxy::Manual("{{proxy_url}}".into()))
        );

        // Last directive wins, like timeouts.
        let file = parse(
            "GET http://a/\n\
             # @proxy http://one:1\n\
             # @proxy http://two:2\n",
        );
        assert_eq!(
            file.requests[0].proxy,
            Some(RequestProxy::Manual("http://two:2".into()))
        );
    }

    #[test]
    fn rejects_malformed_proxy_directives() {
        for (content, needle) in [
            ("GET http://a/\n# @proxy\n", "requires a URL"),
            ("GET http://a/\n# @proxy http://a:1 http://b:2\n", "one URL"),
            ("GET http://a/\n# @no-proxy 1\n", "takes no value"),
        ] {
            match parse_str(content, "t.http").unwrap_err() {
                HttpcError::Parse { line, message, .. } => {
                    assert_eq!(line, 2, "{content:?}");
                    assert!(message.contains(needle), "{message:?}");
                }
                other => panic!("unexpected error for {content:?}: {other}"),
            }
        }
    }

    #[test]
    fn serializes_proxy_without_credentials() {
        let file = parse("GET http://a/\n# @proxy https://user:hunter2@proxy.example:443\n");
        let value = serde_json::to_value(&file.requests[0]).expect("serialize request");
        assert_eq!(value["proxy"]["kind"], "manual");
        let url = value["proxy"]["url"].as_str().expect("proxy url");
        assert!(!url.contains("hunter2"), "{url}");
        assert!(!url.contains("user"), "{url}");
        assert!(url.contains("proxy.example"), "{url}");

        let file = parse("GET http://a/\n# @no-proxy\n");
        let value = serde_json::to_value(&file.requests[0]).expect("serialize request");
        assert_eq!(value["proxy"]["kind"], "direct");
        assert!(value["proxy"].get("url").is_none());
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
        assert_eq!(file.requests[0].version, Some(HttpVersion::Http2));
        assert_eq!(file.requests[1].method, "GET");
        assert_eq!(file.requests[1].url, "http://b/get");
        assert_eq!(file.requests[1].version, Some(HttpVersion::Http11));
    }

    #[test]
    fn parses_every_protocol_version_token() {
        for (suffix, expected) in [
            ("HTTP/1.0", HttpVersion::Http10),
            ("HTTP/1.1", HttpVersion::Http11),
            ("HTTP/2", HttpVersion::Http2),
            ("HTTP/2 (Prior Knowledge)", HttpVersion::Http2PriorKnowledge),
            ("HTTP/3", HttpVersion::Http3),
            ("http/2", HttpVersion::Http2),
        ] {
            let file = parse(&format!("GET http://a/ {suffix}\n"));
            assert_eq!(file.requests[0].version, Some(expected), "{suffix}");
        }
    }

    #[test]
    fn rejects_unknown_protocol_version_token() {
        match parse_str("GET http://a/ HTTP/4\n", "t.http").unwrap_err() {
            HttpcError::Parse { line, message, .. } => {
                assert_eq!(line, 1);
                assert!(message.contains("unsupported HTTP version"), "{message}");
            }
            other => panic!("unexpected error: {other}"),
        }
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
