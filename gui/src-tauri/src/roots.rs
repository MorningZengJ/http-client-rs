//! Shared workspace-root ownership helpers.
//!
//! Path policy, recycle-bin deletion, output-directory resolution and the
//! watcher all need the same "which root owns this path?" semantics.
//! Keeping them here avoids drifting canonicalization/dedupe rules.

use std::path::{Path, PathBuf};

use httpc_core::facade::workspace::{is_within_root, path_key, path_within};

/// Whether `path` is inside any of `roots` (component-aware, canonical).
pub(crate) fn is_within_any(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| is_within_root(path, root))
}

/// Append `candidate` unless a path with the same comparison key exists.
pub(crate) fn push_unique(paths: &mut Vec<PathBuf>, candidate: PathBuf) {
    if !paths
        .iter()
        .any(|existing| path_key(existing) == path_key(&candidate))
    {
        paths.push(candidate);
    }
}

/// Canonicalize the existing parent and keep the final component unresolved.
///
/// A mounted root may itself be a symlink/junction. Its children
/// canonicalize through it, but deleting the root row itself is validated
/// against this parent+name form.
pub(crate) fn canonical_entry(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?;
    let parent = path.parent()?;
    let parent = parent.canonicalize().ok()?;
    Some(parent.join(name))
}

/// Canonicalize mounted roots, skipping stale/non-directory entries.
pub(crate) fn canonical_roots(roots: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut out: Vec<PathBuf> = Vec::new();
    for root in roots {
        let Ok(canonical) = PathBuf::from(root).canonicalize() else {
            continue;
        };
        if !canonical.is_dir() {
            continue;
        }
        push_unique(&mut out, canonical);
        if let Some(entry) = canonical_entry(Path::new(root)) {
            push_unique(&mut out, entry);
        }
    }
    if out.is_empty() {
        return Err("no workspace folder is mounted".to_string());
    }
    Ok(out)
}

/// Collapse ancestor/descendant selections to the topmost paths.
pub(crate) fn dedupe_topmost(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut ordered = paths;
    ordered.sort_by_key(|path| path.components().count());
    let mut kept: Vec<PathBuf> = Vec::new();
    for path in ordered {
        if kept.iter().any(|parent| path_within(&path, parent)) {
            continue;
        }
        kept.push(path);
    }
    kept
}

/// Deepest mounted root containing `path` (component-aware).
pub(crate) fn deepest_root_containing(path: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    roots
        .iter()
        .filter(|root| path_within(path, root.as_path()))
        .max_by_key(|root| (root.components().count(), path_key(root.as_path()).len()))
        .cloned()
}

/// Roots that were deleted (or whose subtree was deleted).
pub(crate) fn removed_roots(roots: &[String], deleted: &[PathBuf]) -> Vec<String> {
    roots
        .iter()
        .filter(|root| {
            deleted
                .iter()
                .any(|path| path_within(Path::new(root), path))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "httpc-roots-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        dir
    }

    #[test]
    fn dedupe_keeps_the_topmost_and_drops_separator_twins() {
        let dir = temp("dedupe");
        let a = dir.join("a");
        let b = a.join("b");
        let kept = dedupe_topmost(vec![b.clone(), a.clone(), dir.join("a")]);
        assert_eq!(kept.len(), 1);
        assert_eq!(path_key(&kept[0]), path_key(&a));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deepest_root_wins_for_nested_roots() {
        let dir = temp("deepest");
        let a = dir.join("a");
        let b = a.join("b");
        assert_eq!(
            deepest_root_containing(&b.join("file.http"), &[dir.clone(), a.clone()])
                .map(|p| path_key(&p)),
            Some(path_key(&a))
        );
        assert!(deepest_root_containing(&dir.join("other"), &[a]).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn removed_roots_use_component_boundaries() {
        let dir = temp("removed");
        let roots = vec![dir.join("a").to_string_lossy().into_owned()];
        assert_eq!(
            removed_roots(&roots, &[dir.join("a")]).len(),
            1,
            "deleting the mount itself removes the row"
        );
        assert!(
            removed_roots(&roots, &[dir.join("a/b")]).is_empty(),
            "deleting a child keeps the mount row"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
