use std::path::Path;

use crate::FileAccessPolicy;
use crate::error::{HttpcError, Result};

use super::*;

pub(crate) fn parse_blocks(
    content: &str,
    path: &Path,
    file_access: Option<&FileAccessPolicy>,
    expand_body_refs: bool,
) -> Result<Vec<RequestBlock>> {
    // Callers pass BOM-stripped, LF-normalized text (see
    // `extract_common_script`); normalizing again would copy the whole
    // buffer a second time on every parse.
    let lines: Vec<&str> = content.split('\n').collect();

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
pub(crate) struct BlockParts {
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
pub(crate) fn parse_block(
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
pub(crate) fn comment_content(line: &str) -> Option<&str> {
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

/// Constructs that cannot work in the request-line/header section:
/// a file reference before the blank line, or a script/malformed set
/// directive. `None` for ordinary lines (including XML-like `<root>`).
pub(crate) fn misplaced_in_header(line: &str) -> Option<&'static str> {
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

pub(crate) fn script_error_message() -> &'static str {
    "response handler script (`> {% … %}`) or malformed set directive; \
     expected `> name = source`"
}

/// In-place variable declaration: `@name = value`. Bare `@name` (no
/// `=`) is not a declaration; `# @directive` comments are handled as
/// comments before this check.
pub(crate) fn parse_in_place_variable(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix('@')?;
    let (name, value) = rest.split_once('=')?;
    let name = name.trim();
    if name.is_empty() || name.contains(char::is_whitespace) {
        return None;
    }
    Some((name.to_string(), value.trim().to_string()))
}
