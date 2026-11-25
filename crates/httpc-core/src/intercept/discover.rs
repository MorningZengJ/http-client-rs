//! Discovery of `*.interceptor.js|ts` files in the `.http` file's own
//! directory. Interceptors are directory-scoped: an ancestor directory
//! never leaks interceptors into a subdirectory.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// Returns the interceptor files next to `http_path`, sorted by file
/// name (case-insensitive, then raw bytes) for a stable bootstrap
/// order. Final execution order is decided later by each file's
/// `order()` export — see [`compare_entries`].
///
/// A missing or unreadable directory yields an empty list (a `.http`
/// path without a real parent is not an error for discovery).
pub fn find_interceptors(http_path: &Path) -> Vec<PathBuf> {
    let dir = match http_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|entry| entry.path())
        .filter(|path| is_interceptor_path(path))
        .collect();
    found.sort_by(|a, b| cmp_file_name(a, b));
    found
}

/// `auth.interceptor.js` / `auth.INTERCEPTOR.TS` match
/// (case-insensitive); `auth.interceptor.js.bak` and a bare
/// `interceptor.js` do not.
pub fn is_interceptor_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".interceptor.js") || lower.ends_with(".interceptor.ts")
}

/// Total ordering for loaded interceptors: `order()` value ascending
/// (lower runs first), then file name case-insensitively, then raw
/// bytes as the final tie-break so equal inputs always sort the same.
///
/// Callers must validate that `order()` returned a finite number
/// before comparing (non-finite values are a blocking script error).
pub(crate) fn compare_entries(order_a: f64, name_a: &str, order_b: f64, name_b: &str) -> Ordering {
    order_a
        .total_cmp(&order_b)
        .then_with(|| name_a.to_ascii_lowercase().cmp(&name_b.to_ascii_lowercase()))
        .then_with(|| name_a.cmp(name_b))
}

/// File-name-only comparison used by [`find_interceptors`] (bootstrap
/// input order; runtime order comes from `order()` later).
fn cmp_file_name(a: &Path, b: &Path) -> Ordering {
    let name_a = a.file_name().unwrap_or_default().to_string_lossy();
    let name_b = b.file_name().unwrap_or_default().to_string_lossy();
    compare_entries(0.0, &name_a, 0.0, &name_b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "httpc-discover-test-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn find_interceptors_only_same_dir_pattern() {
        let root = temp_dir("find");
        let dir = root.join("inner");
        fs::create_dir_all(&dir).unwrap();
        let http_path = dir.join("api.http");
        fs::write(&http_path, "GET http://a/\n").unwrap();
        fs::write(dir.join("auth.interceptor.js"), "").unwrap();
        fs::write(dir.join("log.INTERCEPTOR.TS"), "").unwrap();
        // Pattern misses: wrong suffix, extra suffix, missing prefix.
        fs::write(dir.join("notes.interceptor.js.bak"), "").unwrap();
        fs::write(dir.join("interceptor.js"), "").unwrap();
        fs::write(dir.join("plain.js"), "").unwrap();
        // Parent-directory file must not leak in.
        fs::write(root.join("leak.interceptor.js"), "").unwrap();

        let found = find_interceptors(&http_path);
        let names: Vec<String> = found
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["auth.interceptor.js", "log.INTERCEPTOR.TS"]);

        // A path whose parent does not exist yields nothing, no panic.
        let missing = find_interceptors(Path::new("/definitely/not/here/x.http"));
        assert!(missing.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ordering_sorts_by_order_then_filename() {
        let mut entries = vec![
            (10.0, "b.interceptor.js"),
            (10.0, "A.interceptor.js"),
            (0.0, "z.interceptor.js"),
        ];
        entries.sort_by(|a, b| compare_entries(a.0, a.1, b.0, b.1));
        assert_eq!(
            entries,
            vec![
                (0.0, "z.interceptor.js"),
                (10.0, "A.interceptor.js"),
                (10.0, "b.interceptor.js"),
            ],
            "ascending order(), case-insensitive name tie-break"
        );
    }

    #[test]
    fn path_pattern_matching() {
        assert!(is_interceptor_path(Path::new("a.interceptor.js")));
        assert!(is_interceptor_path(Path::new("a.INTERCEPTOR.TS")));
        assert!(!is_interceptor_path(Path::new("a.interceptor.js.bak")));
        assert!(!is_interceptor_path(Path::new("interceptor.js")));
        assert!(!is_interceptor_path(Path::new("a.http")));
    }
}
