use std::borrow::Cow;
use std::path::Path;

use crate::error::{HttpcError, Result};

use super::*;

/// Pull a leading `={% ... %}` / `= path.js` common block out of the
/// buffer. The block's lines are blanked (preserving line numbers) so
/// the normal block parser never mistakes `={` for a request line.
///
/// The common fast path borrows the input and never splits it into
/// lines: most buffers have no common block, and this runs on every
/// editor refresh.
pub(crate) fn extract_common_script<'a>(
    content: &'a str,
    path: &Path,
) -> Result<(Cow<'a, str>, Option<ScriptSource>)> {
    let text = crate::text::normalize_line_endings(crate::text::strip_bom(content));

    // Only the first significant line decides whether a common block
    // exists; scan lazily instead of materializing every line.
    let mut first = None;
    for (idx, line) in text.split('\n').enumerate() {
        if line.trim().is_empty() || comment_content(line).is_some() {
            continue;
        }
        first = Some((idx, line));
        break;
    }
    let Some((i, line)) = first else {
        return Ok((text, None));
    };
    let trimmed = line.trim_start();
    let Some(rest) = trimmed.strip_prefix('=') else {
        return Ok((text, None));
    };
    let rest = rest.trim_start();

    if let Some(first_rest) = rest.strip_prefix("{%") {
        let opening = i + 1;
        let lines: Vec<&str> = text.split('\n').collect();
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
                source_lines.push(line.to_string());
            }
            end.ok_or_else(|| HttpcError::Parse {
                path: path.to_path_buf(),
                line: opening,
                message: "unterminated `{% ... %}` common block: missing `%}`".to_string(),
            })?
        };
        return Ok((
            Cow::Owned(blank_lines(&text, i, end)),
            Some(ScriptSource::Inline {
                source: source_lines.join("\n"),
                line: opening,
            }),
        ));
    }

    let candidate = rest.trim().to_string();
    let lower = candidate.to_ascii_lowercase();
    if lower.ends_with(".js") || lower.ends_with(".mjs") || lower.ends_with(".cjs") {
        return Ok((
            Cow::Owned(blank_lines(&text, i, i)),
            Some(ScriptSource::File {
                path: candidate,
                line: i + 1,
            }),
        ));
    }
    Ok((text, None))
}

/// Copy `text`, replacing lines `from..=to` (0-based) with empty lines.
/// Line count and separators are preserved exactly.
fn blank_lines(text: &str, from: usize, to: usize) -> String {
    let mut out = String::with_capacity(text.len());
    for (idx, line) in text.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if idx < from || idx > to {
            out.push_str(line);
        }
    }
    out
}
