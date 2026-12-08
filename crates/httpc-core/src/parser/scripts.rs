use std::path::Path;

use crate::error::{HttpcError, Result};

use super::*;

/// Recognize an external handler-script line: `< scripts/pre.js` /
/// `> scripts/post.js`. Only JavaScript extensions are accepted; a bare
/// `> name = source` extraction rule wins over the file form.
pub(crate) fn script_file_start(line: &str) -> Option<(ScriptKind, String)> {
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
pub(crate) fn script_start(line: &str) -> Option<(ScriptKind, &str)> {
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
pub(crate) fn parse_script_block(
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

/// One scan over a buffer: normalized text plus every script region.
///
/// Editor diagnostics, completions and navigation each need the same
/// "which lines are JavaScript?" answer. Scanning once per call and
/// sharing the index avoids re-normalizing and re-walking the buffer for
/// every consumer.
pub(crate) struct ScriptIndex<'a> {
    /// Line-ending-normalized buffer (borrowed when the input is already
    /// LF-only). A leading BOM is preserved because editor columns count
    /// it.
    pub(crate) text: std::borrow::Cow<'a, str>,
    /// 0-based inclusive line ranges covered by handler scripts, in file
    /// order. An unterminated final block ends at the last line.
    pub(crate) ranges: Vec<(usize, usize)>,
}

/// Scan `content` once for handler-script regions.
pub(crate) fn scan_scripts(content: &str) -> ScriptIndex<'_> {
    // Keep a leading BOM: editor columns count it, and callers such as
    // completions index into this text directly.
    let text = crate::text::normalize_line_endings(content);
    let mut ranges = Vec::new();
    let mut start: Option<usize> = None;
    let mut line_count = 0usize;
    for (idx, line) in text.lines().enumerate() {
        line_count = idx + 1;
        let opens = script_start(line).is_some() || common_script_start(line);
        match start {
            None => {
                if opens {
                    if line.trim_end().ends_with("%}") {
                        ranges.push((idx, idx));
                    } else {
                        start = Some(idx);
                    }
                }
            }
            Some(from) => {
                if line.trim_end().ends_with("%}") {
                    ranges.push((from, idx));
                    start = None;
                }
            }
        }
    }
    if let Some(from) = start {
        ranges.push((from, line_count.saturating_sub(1)));
    }
    ScriptIndex { text, ranges }
}

/// 0-based inclusive line ranges covered by handler scripts, tolerant of
/// an unterminated final block. Editors use this to skip scripts when
/// scanning for variables, file references, folding regions, etc.
pub(crate) fn script_line_ranges(content: &str) -> Vec<(usize, usize)> {
    scan_scripts(content).ranges
}

/// File-level `={% ... %}` opener (common block). The block is removed
/// before normal parsing, but editor scanners still need its range.
pub(crate) fn common_script_start(line: &str) -> bool {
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
