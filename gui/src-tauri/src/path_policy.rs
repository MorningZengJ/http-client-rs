//! Backend-owned path allowlist for GUI IPC commands.
//!
//! Allowed paths are the configured workspace roots (settings, backend
//! owned) plus **session grants** created by native dialogs. Grants are
//! only ever added by backend picker commands, so a compromised renderer
//! cannot extend the allowlist by passing arbitrary paths to a command.

use std::path::{Path, PathBuf};
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Session-scoped paths the user picked through a native dialog.
///
/// A grant covers the path and, when it is a directory, its subtree. A
/// granted file allows only that file (comparison is component-aware).
#[derive(Default)]
pub struct PathPolicy {
    grants: RwLock<Vec<PathBuf>>,
}

impl PathPolicy {
    fn read(&self) -> RwLockReadGuard<'_, Vec<PathBuf>> {
        self.grants
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write(&self) -> RwLockWriteGuard<'_, Vec<PathBuf>> {
        self.grants
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Remember a path the user just picked. Duplicates are ignored.
    pub fn grant(&self, path: &Path) {
        let key = httpc_core::facade::workspace::path_key(path);
        let mut grants = self.write();
        if grants
            .iter()
            .any(|existing| httpc_core::facade::workspace::path_key(existing) == key)
        {
            return;
        }
        grants.push(path.to_path_buf());
    }

    /// Whether `path` may be accessed: inside a configured root or any
    /// session grant. Roots and grants are canonicalized when they exist,
    /// so symlinked and `..` paths agree with the picker's result.
    pub fn allows(&self, path: &Path, roots: &[PathBuf]) -> bool {
        if roots
            .iter()
            .any(|root| httpc_core::facade::workspace::is_within_root(path, root))
        {
            return true;
        }
        self.read()
            .iter()
            .any(|grant| httpc_core::facade::workspace::is_within_root(path, grant))
    }

    /// Fail with a stable message when `path` is outside the allowlist.
    pub fn ensure(&self, path: &Path, roots: &[PathBuf], action: &str) -> Result<(), String> {
        if self.allows(path, roots) {
            return Ok(());
        }
        log::warn!(
            "refusing to {action} {}: outside the workspace roots",
            path.display()
        );
        Err(format!(
            "refusing to {action} {}: outside the workspace roots",
            path.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "httpc-policy-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        dir
    }

    #[test]
    fn roots_allow_inside_but_not_siblings_or_parents() {
        let dir = temp_dir("roots");
        let policy = PathPolicy::default();
        let root = dir.join("ws");
        std::fs::create_dir_all(&root).unwrap();

        let roots = vec![root.clone()];
        assert!(policy.allows(&root.join("a.http"), &roots));
        assert!(policy.allows(&root.join("sub/new.json"), &roots));
        assert!(!policy.allows(&dir.join("outside.json"), &roots));
        assert!(!policy.allows(&root.join("../outside.json"), &roots));
        assert!(!policy.allows(&dir.join("ws-sibling/a.http"), &roots));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn grants_cover_a_file_or_a_directory_subtree() {
        let dir = temp_dir("grants");
        let policy = PathPolicy::default();
        let file = dir.join("picked.http");
        std::fs::write(&file, "GET https://example.com/\n").unwrap();
        let picked_dir = dir.join("sub");
        policy.grant(&file);
        policy.grant(&picked_dir);

        let none: Vec<PathBuf> = Vec::new();
        assert!(policy.allows(&file, &none));
        assert!(!policy.allows(&dir.join("sibling.http"), &none));
        assert!(policy.allows(&picked_dir.join("nested.json"), &none));
        assert!(!policy.allows(&dir.join("elsewhere/http"), &none));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_rejects_with_action_and_path() {
        let dir = temp_dir("ensure");
        let policy = PathPolicy::default();
        let roots = vec![dir.join("sub")];
        let error = policy
            .ensure(&dir.join("outside.http"), &roots, "read")
            .unwrap_err();
        assert!(error.contains("refusing to read"), "{error}");
        assert!(error.contains("outside the workspace roots"), "{error}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
