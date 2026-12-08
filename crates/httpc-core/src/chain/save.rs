use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::exec::ExecResponse;
use crate::fs_io;
use crate::parser::HttpRequest;
use crate::{FileAccessPolicy, HttpcError, SavedFile};

/// Write `>>` / `>>!` save targets. Relative paths resolve against the
/// `.http` file's directory; `>>` keeps an existing file unless `!` is
/// given.
pub(crate) async fn save_targets(
    request: &HttpRequest,
    http_path: &Path,
    response: &ExecResponse,
    file_access: Option<&FileAccessPolicy>,
) -> Result<Vec<SavedFile>> {
    if request.save_targets.is_empty() {
        return Ok(Vec::new());
    }
    let base = http_path.parent().unwrap_or_else(|| Path::new("."));
    let mut saved = Vec::with_capacity(request.save_targets.len());
    for target in &request.save_targets {
        let mut path = PathBuf::from(&target.path);
        if path.is_relative() {
            path = base.join(path);
        }
        // Policy first: even a skipped `>>` (existing file) must not
        // reveal whether an outside path exists.
        if let Some(policy) = file_access
            && !crate::paths::is_within_any(&path, &policy.write_roots)
        {
            return Err(HttpcError::FileAccessDenied {
                action: "write",
                path,
            });
        }
        if tokio::fs::metadata(&path).await.is_ok() && !target.force {
            saved.push(SavedFile {
                path,
                written: false,
            });
            continue;
        }
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|source| HttpcError::IoWrite {
                    path: parent.to_path_buf(),
                    source,
                })?;
        }
        fs_io::write_atomic_async(&path, &response.body)
            .await
            .map_err(|source| HttpcError::IoWrite {
                path: path.clone(),
                source,
            })?;
        saved.push(SavedFile {
            path,
            written: true,
        });
    }
    Ok(saved)
}

/// Write the response body as `YYYY-MM-DDTHHMMSS.<status>.<ext>` using
/// the local wall clock. `output_dir` selects the target directory
/// (`None` = beside `http_path`; a relative value also resolves beside
/// it); a missing target directory is created. The extension comes from
/// [`extension_for`]; a same-named file (same-second re-runs) is
/// overwritten.
pub(crate) async fn auto_save_body(
    http_path: &Path,
    response: &ExecResponse,
    output_dir: Option<&Path>,
) -> Result<SavedFile> {
    let http_dir = http_path.parent().unwrap_or_else(|| Path::new("."));
    // A relative configured directory resolves beside the `.http` file
    // (the GUI resolves settings-relative paths to absolute before this
    // point; this is a defensive fallback).
    let owned;
    let (base, create): (&Path, bool) = match output_dir {
        Some(dir) if dir.is_absolute() => (dir, true),
        Some(dir) if !dir.as_os_str().is_empty() => {
            owned = http_dir.join(dir);
            (&owned, true)
        }
        _ => (http_dir, false),
    };
    if create {
        tokio::fs::create_dir_all(base)
            .await
            .map_err(|source| HttpcError::IoWrite {
                path: base.to_path_buf(),
                source,
            })?;
    }
    let stamp = chrono::Local::now().format("%Y-%m-%dT%H%M%S");
    let ext = extension_for(response.header("Content-Type"));
    let path = base.join(format!("{stamp}.{}.{}", response.status, ext));
    fs_io::write_atomic_async(&path, &response.body)
        .await
        .map_err(|source| HttpcError::IoWrite {
            path: path.clone(),
            source,
        })?;
    Ok(SavedFile {
        path,
        written: true,
    })
}

/// Extension for an auto-saved body from a `Content-Type` value:
/// json / html / xml / txt. Parameters and case are ignored.
pub(crate) fn extension_for(content_type: Option<&str>) -> &'static str {
    let Some(raw) = content_type else {
        return "txt";
    };
    let mime = raw
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if mime == "application/json" || mime.ends_with("+json") {
        "json"
    } else if mime == "text/html" || mime == "application/xhtml+xml" {
        "html"
    } else if mime == "application/xml" || mime == "text/xml" || mime.ends_with("+xml") {
        "xml"
    } else {
        "txt"
    }
}
