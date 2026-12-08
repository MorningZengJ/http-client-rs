use std::path::Path;

use crate::FileAccessPolicy;
use crate::error::{HttpcError, Result};

/// Expand `< path` file references in the body. A body that is exactly
/// one reference line is replaced by the file's full content; otherwise
/// matching lines are replaced in place (multipart-style usage). Read
/// failures are reported with the reference's line number so editors can
/// place a marker.
/// Body files are text; refuse anything larger than an editor buffer
/// instead of materializing an arbitrary file into memory.
pub(crate) const MAX_BODY_FILE_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) fn expand_body_file_refs(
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
pub(crate) fn file_ref_target(line: &str) -> Option<&str> {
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
