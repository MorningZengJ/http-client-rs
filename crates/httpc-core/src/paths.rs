//! Path normalization and comparison helpers shared by core and the GUI.
//!
//! Most helpers are pure and do not touch the filesystem: they normalize
//! path strings for comparisons (separators, Windows verbatim prefixes,
//! case) and answer component-boundary containment questions. The scanner
//! and the OS remain the source of truth for what actually exists.
//!
//! [`absolute_for_compare`] is the exception: it canonicalizes when the
//! path exists, so symlink- and `..`-based comparisons agree.

use std::path::{Component, Path, PathBuf};

/// Normalized comparison key.
///
/// - `\` → `/`;
/// - strips the Windows verbatim prefix (`\\?\`, `\\?\UNC\`);
/// - drops trailing separators (keeping `/` for the POSIX/Windows root);
/// - lowercases drive-letter and UNC paths (Windows semantics).
pub fn path_key(path: &Path) -> String {
    let mut text = path.to_string_lossy().replace('\\', "/");
    if let Some(rest) = text.strip_prefix("//?/UNC/") {
        text = format!("//{rest}");
    } else if let Some(rest) = text.strip_prefix("//?/") {
        text = rest.to_string();
    }
    while text.len() > 1 && text.ends_with('/') {
        text.pop();
    }
    if text.is_empty() {
        text.push('/');
    }
    let windows_style = text.as_bytes().get(1) == Some(&b':') || text.starts_with("//");
    if windows_style {
        text = text.to_lowercase();
    }
    text
}

/// `child` is `parent` or lives below it — component-aware, so
/// `C:/ab` is not inside `C:/a`.
pub fn path_within(child: &Path, parent: &Path) -> bool {
    let child = path_key(child);
    let parent = path_key(parent);
    if child == parent {
        return true;
    }
    if parent == "/" {
        return child.starts_with('/');
    }
    child
        .strip_prefix(&parent)
        .map(|rest| rest.starts_with('/'))
        .unwrap_or(false)
}

/// Lexically normalize a path without touching the filesystem: drop
/// `.` components, collapse repeated separators, and apply `..` by
/// popping the previous normal component. `..` never pops past a root
/// or drive prefix, and leading `..` in a relative path is preserved.
/// Symlinks are intentionally not resolved (output directories may not
/// exist yet).
pub fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    let mut at_root = false;
    let mut depth = 0usize;
    for component in path.components() {
        match component {
            Component::Prefix(_) => out.push(component.as_os_str()),
            Component::RootDir => {
                out.push(component.as_os_str());
                at_root = true;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if depth > 0 {
                    out.pop();
                    depth -= 1;
                } else if !at_root {
                    out.push("..");
                }
            }
            Component::Normal(name) => {
                out.push(name);
                depth += 1;
            }
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// Path of `path` relative to `root`, preserving the original component
/// spelling/case (used for ignored-dir name matching).
pub fn strip_root(path: &Path, root: &Path) -> Option<PathBuf> {
    let path_components: Vec<Component<'_>> = path.components().collect();
    let root_components: Vec<Component<'_>> = root.components().collect();
    if path_components.len() < root_components.len() {
        return None;
    }
    for (path_component, root_component) in path_components.iter().zip(root_components.iter()) {
        match (path_component, root_component) {
            // Structure components carry no path text to compare.
            (Component::RootDir, Component::RootDir)
            | (Component::CurDir, Component::CurDir)
            | (Component::ParentDir, Component::ParentDir) => {}
            (Component::Prefix(path_prefix), Component::Prefix(root_prefix)) => {
                let path_text = path_prefix.as_os_str().to_string_lossy();
                let root_text = root_prefix.as_os_str().to_string_lossy();
                let equal = if cfg!(windows) {
                    path_text.eq_ignore_ascii_case(&root_text)
                } else {
                    path_text == root_text
                };
                if !equal {
                    return None;
                }
            }
            (Component::Normal(path_name), Component::Normal(root_name)) => {
                let path_text = path_name.to_string_lossy();
                let root_text = root_name.to_string_lossy();
                let equal = if cfg!(windows) {
                    path_text.eq_ignore_ascii_case(&root_text)
                } else {
                    path_text == root_text
                };
                if !equal {
                    return None;
                }
            }
            _ => return None,
        }
    }
    let mut relative = PathBuf::new();
    for component in &path_components[root_components.len()..] {
        relative.push(component.as_os_str());
    }
    Some(relative)
}

/// Resolve a path for comparison: canonicalize when possible, otherwise
/// canonicalize the nearest existing ancestor and reattach the remaining
/// components lexically.
///
/// Walking to the nearest existing ancestor matters for paths whose leaf
/// or intermediate directories do not exist yet: a plain lexical absolute
/// keeps Windows 8.3 short names and symlinked prefixes (for example the
/// runner's `RUNNER~1` temp directory), which then disagree with the
/// canonicalized comparison root.
pub(crate) fn absolute_for_compare(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    let absolute = match std::path::absolute(path) {
        Ok(absolute) => absolute,
        Err(_) => {
            let base = std::env::current_dir().unwrap_or_default();
            base.join(path)
        }
    };
    let normalized = normalize_lexical(&absolute);
    let mut ancestor = normalized.as_path();
    let mut remainder: Vec<&std::ffi::OsStr> = Vec::new();
    loop {
        if let Ok(canonical) = std::fs::canonicalize(ancestor) {
            let mut resolved = canonical;
            for name in remainder.iter().rev() {
                resolved.push(name);
            }
            return normalize_lexical(&resolved);
        }
        let Some(name) = ancestor.file_name() else {
            break;
        };
        remainder.push(name);
        let Some(parent) = ancestor.parent() else {
            break;
        };
        ancestor = parent;
    }
    normalized
}

/// Whether two paths denote the same file for comparison purposes.
///
/// Uses [`path_key`], so separators are normalized and case is folded
/// only for Windows-style paths. On POSIX systems the comparison stays
/// case-sensitive, matching the filesystem.
pub(crate) fn paths_equal(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

/// Whether `path` lives under at least one **existing** root.
///
/// Missing/stale roots grant nothing, so a deleted workspace folder can
/// never re-authorize writes by being recreated implicitly. Comparison is
/// component-aware and canonicalizes the path when possible.
pub(crate) fn is_within_any(path: &Path, roots: &[PathBuf]) -> bool {
    if roots.is_empty() {
        return false;
    }
    let target = absolute_for_compare(path);
    roots.iter().any(|root| {
        std::fs::canonicalize(root)
            .map(|root| path_within(&target, &root))
            .unwrap_or(false)
    })
}

/// Whether `path` is `root` or lives below it, resolving symlinks and
/// lexical `..` when possible.
///
/// Unlike `is_within_any`, the leaf does not have to exist yet: new
/// save targets are compared through their nearest existing parent, so
/// `root/out/new.json` is still inside `root`. Roots that do not exist
/// are compared lexically (a configured output directory may be created
/// on the first write).
pub fn is_within_root(path: &Path, root: &Path) -> bool {
    let target = absolute_for_compare(path);
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| absolute_for_compare(root));
    path_within(&target, &root)
}

/// Directories to inspect for one `.http` file: its own directory first,
/// then each ancestor up to the filesystem root (nearer first).
pub(crate) fn ancestor_dirs(file_dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut current = Some(file_dir.to_path_buf());
    while let Some(dir) = current {
        dirs.push(dir.clone());
        match dir.parent() {
            Some(parent) if parent != dir => current = Some(parent.to_path_buf()),
            _ => break,
        }
    }
    dirs
}

/// Absolute `.http` location plus the directory chain used for
/// directory-scoped discovery (environment files, private `expose-to`,
/// header rules).
///
/// The directory walk is derived from the **absolute** path, never from
/// a possibly-relative input: a relative `api/list.http` must still see
/// environment files above the current working directory.
pub(crate) struct DiscoveryBase {
    /// Absolute (and canonicalized when possible) path used for
    /// `expose-to` comparisons.
    pub(crate) http_abs: PathBuf,
    /// Absolute directory containing the `.http` file.
    pub(crate) file_dir: PathBuf,
    /// `file_dir` and every ancestor, nearest first.
    pub(crate) dirs: Vec<PathBuf>,
}

pub(crate) fn discovery_base(http_path: &Path) -> DiscoveryBase {
    // Lexically absolute first: this preserves the user-visible path
    // (symlinks included) for the directory walk.
    let lexical_abs = match std::path::absolute(http_path) {
        Ok(absolute) => normalize_lexical(&absolute),
        Err(_) => {
            let base = std::env::current_dir().unwrap_or_default();
            normalize_lexical(&base.join(http_path))
        }
    };
    let http_abs = absolute_for_compare(&lexical_abs);
    let file_dir = lexical_abs
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let dirs = ancestor_dirs(&file_dir);
    DiscoveryBase {
        http_abs,
        file_dir,
        dirs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn key_normalizes_separators_and_verbatim_prefix() {
        assert_eq!(
            path_key(Path::new("C:\\ws\\sub\\a.http")),
            "c:/ws/sub/a.http"
        );
        assert_eq!(path_key(Path::new("C:/ws/")), "c:/ws");
        assert_eq!(path_key(Path::new("C:/")), "c:");
        assert_eq!(path_key(Path::new(r"\\?\C:\ws\a.http")), "c:/ws/a.http");
        assert_eq!(
            path_key(Path::new(r"\\?\UNC\server\share\a.http")),
            "//server/share/a.http"
        );
        assert_eq!(path_key(Path::new("/")), "/");
    }

    #[test]
    fn within_respects_component_boundaries() {
        assert!(path_within(Path::new("C:/ws/a.http"), Path::new("C:/ws")));
        assert!(path_within(Path::new("C:/ws"), Path::new("C:/ws")));
        assert!(!path_within(
            Path::new("C:/workspace/a.http"),
            Path::new("C:/ws")
        ));
        assert!(!path_within(Path::new("C:/ws2/a.http"), Path::new("C:/ws")));
        assert!(path_within(Path::new("/tmp/a.http"), Path::new("/")));
    }

    #[test]
    fn is_within_root_handles_missing_leaves_and_parent_components() {
        let root = std::env::temp_dir().join(format!(
            "httpc-paths-root-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("sub")).unwrap();

        assert!(is_within_root(&root.join("sub/new.json"), &root));
        assert!(is_within_root(&root.join("sub/../new.json"), &root));
        assert!(is_within_root(&root.join("no-such-dir/new.json"), &root));
        assert!(is_within_root(&root, &root));
        assert!(!is_within_root(&root.join("../outside.json"), &root));
        assert!(!is_within_root(
            &root.with_file_name("httpc-paths-sibling"),
            &root
        ));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn key_is_case_insensitive_on_windows() {
        assert!(path_within(
            Path::new("c:\\WS\\A.HTTP"),
            Path::new("C:\\ws")
        ));
        assert_eq!(path_key(Path::new("c:\\WS")), "c:/ws");
    }

    #[cfg(unix)]
    #[test]
    fn key_is_case_sensitive_on_posix() {
        assert!(!path_within(
            Path::new("/tmp/WS/a.http"),
            Path::new("/tmp/ws")
        ));
        assert_ne!(
            path_key(Path::new("/tmp/WS")),
            path_key(Path::new("/tmp/ws"))
        );
    }

    #[test]
    fn strip_root_preserves_relative_components() {
        assert_eq!(
            strip_root(Path::new("C:/ws/sub/a.http"), Path::new("C:/ws")),
            Some(PathBuf::from("sub").join("a.http"))
        );
        assert_eq!(
            strip_root(Path::new("C:/ws"), Path::new("C:/ws")),
            Some(PathBuf::new())
        );
        assert_eq!(
            strip_root(Path::new("C:/ws2/a.http"), Path::new("C:/ws")),
            None
        );
        assert_eq!(
            strip_root(Path::new("C:/ws/sub"), Path::new("C:/ws/sub/deeper")),
            None
        );
    }

    #[cfg(windows)]
    #[test]
    fn strip_root_is_case_insensitive_on_windows() {
        assert_eq!(
            strip_root(Path::new("c:\\WS\\Sub\\a.http"), Path::new("C:\\ws")),
            Some(PathBuf::from("Sub").join("a.http"))
        );
    }

    #[test]
    fn lexical_normalization_collapses_dot_and_parent() {
        assert_eq!(
            normalize_lexical(Path::new("a/./b/../c")),
            PathBuf::from("a/c")
        );
        assert_eq!(
            normalize_lexical(Path::new("a//b///c")),
            PathBuf::from("a/b/c")
        );
        assert_eq!(normalize_lexical(Path::new("../a/..")), PathBuf::from(".."));
        assert_eq!(normalize_lexical(Path::new("..")), PathBuf::from(".."));
        assert_eq!(normalize_lexical(Path::new("./")), PathBuf::from("."));
        assert_eq!(normalize_lexical(Path::new("")), PathBuf::from("."));
    }

    #[test]
    fn lexical_normalization_never_pops_past_the_root() {
        assert_eq!(
            normalize_lexical(Path::new("/a/../../b")),
            PathBuf::from("/b")
        );
        assert_eq!(normalize_lexical(Path::new("/..")), PathBuf::from("/"));
    }

    #[cfg(windows)]
    #[test]
    fn lexical_normalization_keeps_drive_prefixes() {
        assert_eq!(
            normalize_lexical(Path::new("C:\\ws\\A\\..\\B")),
            PathBuf::from("C:\\ws\\B")
        );
        assert_eq!(
            normalize_lexical(Path::new("C:\\..\\ws")),
            PathBuf::from("C:\\ws")
        );
    }

    #[test]
    fn relative_input_discovers_ancestors_above_the_cwd() {
        // The old `http_path.parent()` walk stopped at the current
        // directory (or even at an empty path). The absolute base must
        // reach every ancestor regardless of how the input is spelled.
        let base = discovery_base(Path::new("api/list.http"));
        let cwd = std::env::current_dir().unwrap();
        assert!(base.file_dir.is_absolute(), "{:?}", base.file_dir);
        assert_eq!(
            base.file_dir,
            normalize_lexical(&cwd.join("api")),
            "file_dir is absolute"
        );
        assert!(
            base.dirs.iter().any(|dir| paths_equal(dir, &cwd)),
            "ancestor chain includes the CWD: {:?}",
            base.dirs
        );
        if cwd.parent().is_some() {
            assert!(
                base.dirs.len() > 2,
                "ancestor chain continues above the CWD: {:?}",
                base.dirs
            );
        }
    }

    #[test]
    fn paths_equal_folds_case_only_for_windows_style_paths() {
        assert!(paths_equal(Path::new("C:/ws/a"), Path::new("c:\\WS\\a")));
        if cfg!(unix) {
            assert!(!paths_equal(Path::new("/tmp/A"), Path::new("/tmp/a")));
        }
    }

    #[test]
    fn within_any_requires_an_existing_root() {
        let root = TempDir::new("paths");
        let other = TempDir::new("paths");

        // A not-yet-created file below the root is allowed.
        assert!(is_within_any(
            &root.0.join("sub").join("a.txt"),
            std::slice::from_ref(&root.0)
        ));
        // A sibling tree is not.
        assert!(!is_within_any(
            &other.0.join("a.txt"),
            std::slice::from_ref(&root.0)
        ));
        // A stale/missing root grants nothing.
        assert!(!is_within_any(
            &root.0.join("a.txt"),
            &[root.0.join("missing-root")]
        ));
        // No policy roots grants nothing.
        assert!(!is_within_any(&root.0.join("a.txt"), &[]));
    }
}
