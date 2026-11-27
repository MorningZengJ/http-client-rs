//! Path-key helpers shared by the workspace watcher and trash operations.
//!
//! These do NOT touch the filesystem: they normalize path strings for
//! comparisons (separators, Windows verbatim prefixes, case) and answer
//! component-boundary containment questions. The scanner and the OS
//! remain the source of truth for what actually exists.

use std::path::{Component, Path, PathBuf};

/// Normalized comparison key.
///
/// - `\` → `/`;
/// - strips the Windows verbatim prefix (`\\?\`, `\\?\UNC\`);
/// - drops trailing separators (keeping `/` for the POSIX/Windows root);
/// - lowercases drive-letter and UNC paths (Windows semantics).
pub(crate) fn path_key(path: &Path) -> String {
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
pub(crate) fn path_within(child: &Path, parent: &Path) -> bool {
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
pub(crate) fn normalize_lexical(path: &Path) -> PathBuf {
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
pub(crate) fn strip_root(path: &Path, root: &Path) -> Option<PathBuf> {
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

#[cfg(test)]
mod tests {
    use super::*;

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

    #[cfg(windows)]
    #[test]
    fn key_is_case_insensitive_on_windows() {
        assert!(path_within(
            Path::new("c:\\WS\\A.HTTP"),
            Path::new("C:\\ws")
        ));
        assert_eq!(path_key(Path::new("c:\\WS")), "c:/ws");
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
}
