//! One-shot nested request execution for the `runRequest` script
//! global: parse the target file → select → substitute → execute.
//!
//! Deliberately bypasses `run_one`'s pipeline — no interceptor
//! loading (recursion-safe), no `>>` saves, no `>` extraction.
//! Variables come from the caller-provided [`VarMap`], which the
//! engine reads live from the current run's chain.
//!
//! Directory header rules (`.headers.yml|yaml|json|toml`) still apply,
//! resolved against the target file's own directory chain: they are
//! pure data with no recursion risk, and skipping them would make a
//! nested request behave differently from running the same file
//! directly.

use std::path::{Path, PathBuf};

use crate::FileAccessPolicy;
use crate::error::{HttpcError, Result};
use crate::exec::{ExecOptions, ExecResponse};
use crate::header_rules;
use crate::parser;
use crate::resolve;
use crate::vars::VarMap;

/// Which request of the target file to run, as spelled by the script.
pub(crate) enum Target {
    /// First request in the file (selector omitted).
    First,
    /// `### name` — first match wins ([`parser::HttpFile::select`]).
    Name(String),
    /// 0-based position in the file.
    Index(usize),
}

/// Resolve the script's file argument: absolute paths are used as-is;
/// relative paths join against the *current* `.http` file's parent
/// directory (the same rule as `>>` save targets).
pub(crate) fn resolve_path(base_http: &Path, file_arg: &str) -> PathBuf {
    let path = Path::new(file_arg);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base_http
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(path)
    }
}

/// Parse the target file from disk, select the request, resolve its
/// `{{variables}}` against `vars`, apply the target directory's header
/// rules, and send it. Side-effect free by construction: everything
/// after `exec::execute` (saves, extraction, interceptors) lives in
/// `run_one` and is not reached here.
pub(crate) async fn execute_nested(
    vars: &VarMap,
    exec: &ExecOptions,
    file_access: Option<&FileAccessPolicy>,
    base_http: &Path,
    file_arg: &str,
    target: Target,
) -> Result<ExecResponse> {
    let path = resolve_path(base_http, file_arg);
    // Reading/parsing the target file and its header rules are blocking
    // filesystem work; keep them off the async worker.
    let load_path = path.clone();
    let policy = file_access.cloned();
    let (file, headers) = tokio::task::spawn_blocking(
        move || -> Result<(parser::HttpFile, header_rules::HeaderRules)> {
            let file = parser::parse_file_with(&load_path, policy.as_ref())?;
            let headers = header_rules::load_without_positions(&load_path)?;
            Ok((file, headers))
        },
    )
    .await
    .map_err(|error| HttpcError::Io {
        path: path.clone(),
        source: std::io::Error::other(error),
    })??;
    let request = match target {
        Target::First => file.select(None, None)?.clone(),
        Target::Name(name) => file.select(Some(name.as_str()), None)?.clone(),
        Target::Index(index) => file.select(None, Some(index))?.clone(),
    };
    let resolved = resolve::resolve_request(&request, vars, &headers)?;
    crate::exec::execute(&resolved, exec).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_join_the_base_http_parent() {
        let base = Path::new("/ws/api/main.http");
        assert_eq!(
            resolve_path(base, "auth.http"),
            Path::new("/ws/api/auth.http")
        );
        assert_eq!(
            resolve_path(base, "sub/auth.http"),
            Path::new("/ws/api/sub/auth.http")
        );
    }

    #[test]
    fn absolute_paths_pass_through() {
        let base = Path::new("/ws/api/main.http");
        let target = if cfg!(windows) {
            r"C:\other\auth.http"
        } else {
            "/other/auth.http"
        };
        assert_eq!(resolve_path(base, target), Path::new(target));
    }

    #[test]
    fn base_without_parent_falls_back_to_current_dir() {
        // `Path::parent()` of a bare file name is `Some("")`, which
        // joins to a plain relative path — same as `>>` targets.
        assert_eq!(
            resolve_path(Path::new("main.http"), "auth.http"),
            Path::new("auth.http")
        );
        // Only a true root (no parent at all) falls back to ".".
        let root = Path::new(if cfg!(windows) { r"C:\" } else { "/" });
        assert_eq!(
            resolve_path(root, "auth.http"),
            Path::new(".").join("auth.http")
        );
    }
}
