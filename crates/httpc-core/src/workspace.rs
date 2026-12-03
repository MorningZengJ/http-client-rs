//! Workspace tree scanning: which files are relevant to an httpc
//! workspace and the pruned directory tree that shows them.
//!
//! Pure policy + directory walk, no Tauri dependency — the GUI wraps the
//! result for IPC, and the CLI could reuse the same view later.

use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 12;
const MAX_NODES: usize = 5_000;
/// Secondary budget for optional code/text files so a large source tree
/// can never crowd the primary `.http`/env/interceptor files out of the
/// scan.
const MAX_EXTERNAL_NODES: usize = 1_500;

/// One node of a scanned workspace tree. Serialized straight to the
/// frontend (the shape is the public IPC contract).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ScanNode {
    /// Absolute path (files and directories alike).
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    /// Present on directories only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<ScanNode>>,
}

/// Recursively scan mounted workspace folders and return a tree of
/// relevant files: `.http` / `.rest` request files, environment
/// configuration JSON, directory interceptors, and common code/text
/// files. Directories without a relevant descendant are pruned; hidden
/// directories are skipped.
///
/// Skipped directory names are passed in — the library carries no
/// hardcoded ignore policy.
pub fn scan_workspace(folders: &[PathBuf], ignored_dirs: &[String]) -> Vec<ScanNode> {
    let mut budget = MAX_NODES;
    let mut external_budget = MAX_EXTERNAL_NODES;
    let mut trees = Vec::with_capacity(folders.len());
    for folder in folders {
        if !folder.is_dir() {
            continue;
        }
        let name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| folder.to_string_lossy().into_owned());
        if let Some(children) = scan_dir(folder, 1, &mut budget, &mut external_budget, ignored_dirs)
        {
            trees.push(ScanNode {
                path: folder.clone(),
                name,
                is_dir: true,
                children: Some(children),
            });
        }
    }
    trees
}

/// Shared directory-ignore policy: hidden directories (leading `.`) and
/// names configured in Settings → Workspace are skipped. The watcher uses
/// the same predicate so its event filtering cannot drift from the scan.
pub fn is_ignored_dir_name(name: &str, ignored_dirs: &[String]) -> bool {
    name.starts_with('.') || ignored_dirs.iter().any(|ignored| ignored == name)
}

fn scan_dir(
    dir: &Path,
    depth: usize,
    budget: &mut usize,
    external_budget: &mut usize,
    ignored_dirs: &[String],
) -> Option<Vec<ScanNode>> {
    if depth > MAX_DEPTH || (*budget == 0 && *external_budget == 0) {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    let mut children: Vec<ScanNode> = Vec::new();
    for entry in entries.flatten() {
        if *budget == 0 && *external_budget == 0 {
            break;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if is_ignored_dir_name(&name, ignored_dirs) {
                continue;
            }
            if let Some(sub) = scan_dir(&path, depth + 1, budget, external_budget, ignored_dirs) {
                // Prune directories with no relevant files beneath them.
                if !sub.is_empty() {
                    children.push(ScanNode {
                        path,
                        name,
                        is_dir: true,
                        children: Some(sub),
                    });
                }
            }
        } else if file_type.is_file() {
            let primary = is_primary_file(&name);
            let include = if primary {
                if *budget == 0 {
                    false
                } else {
                    *budget -= 1;
                    true
                }
            } else if is_external_text_file(&name) {
                if *external_budget == 0 {
                    false
                } else {
                    *external_budget -= 1;
                    true
                }
            } else {
                false
            };
            if include {
                children.push(ScanNode {
                    path,
                    name,
                    is_dir: false,
                    children: None,
                });
            }
        }
    }
    children.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Some(children)
}

/// Recursively list **every** directory under the mounted folders
/// (roots included), for directory-scoped settings such as response
/// output. Unlike [`scan_workspace`], directories are not pruned to
/// relevant files — empty folders are kept so they can be configured
/// before a `.http` file lands there. Hidden and `ignored_dirs` names
/// are skipped and the same depth/node budget bounds runaway trees.
pub fn list_directories(folders: &[PathBuf], ignored_dirs: &[String]) -> Vec<ScanNode> {
    let mut budget = MAX_NODES;
    let mut trees = Vec::with_capacity(folders.len());
    for folder in folders {
        if !folder.is_dir() {
            continue;
        }
        let name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| folder.to_string_lossy().into_owned());
        let children = list_subdirs(folder, 1, &mut budget, ignored_dirs);
        trees.push(ScanNode {
            path: folder.clone(),
            name,
            is_dir: true,
            children: Some(children),
        });
    }
    trees
}

fn list_subdirs(
    dir: &Path,
    depth: usize,
    budget: &mut usize,
    ignored_dirs: &[String],
) -> Vec<ScanNode> {
    let mut children = Vec::new();
    if depth > MAX_DEPTH || *budget == 0 {
        return children;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return children;
    };
    for entry in entries.flatten() {
        if *budget == 0 {
            break;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_ignored_dir_name(&name, ignored_dirs) {
            continue;
        }
        *budget -= 1;
        let path = entry.path();
        let subs = list_subdirs(&path, depth + 1, budget, ignored_dirs);
        children.push(ScanNode {
            path,
            name,
            is_dir: true,
            children: Some(subs),
        });
    }
    children.sort_by_key(|a| a.name.to_lowercase());
    children
}

/// Files that are always shown and never compete with the external-file
/// budget: request files, environment configs, directory interceptors,
/// and directory header-rule files.
pub fn is_primary_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".http") || lower.ends_with(".rest") {
        return true;
    }
    // Directory interceptors (`auth.interceptor.js|ts`).
    if lower.ends_with(".interceptor.js") || lower.ends_with(".interceptor.ts") {
        return true;
    }
    // Directory header rules (`.headers.yml|yaml|json|toml`). Without
    // this the files would be invisible in the tree: `.toml` is not an
    // external text extension at all, and yml/yaml/json would compete
    // for the external-file budget.
    if crate::header_rules::is_headers_file(&lower) {
        return true;
    }
    // Environment / session configuration JSON only (not every JSON blob).
    lower == "http-client.env.json"
        || lower == "http-client.private.env.json"
        || lower == ".httpc-session.json"
        || lower.ends_with(".env.json")
}

/// Common code/text files opened for formatting. Kept in sync with
/// `SUPPORTED_OPEN_EXTENSIONS` in `gui/src/editor/fileLanguage.ts`.
pub fn is_external_text_file(name: &str) -> bool {
    if is_primary_file(name) {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    let Some((_, extension)) = lower.rsplit_once('.') else {
        return false;
    };
    matches!(
        extension,
        "js" | "mjs"
            | "cjs"
            | "jsx"
            | "ts"
            | "mts"
            | "cts"
            | "tsx"
            | "json"
            | "jsonc"
            | "html"
            | "htm"
            | "css"
            | "scss"
            | "less"
            | "xml"
            | "svg"
            | "md"
            | "markdown"
            | "yaml"
            | "yml"
    )
}

/// Files the workspace shows (primary plus optional code/text files).
pub fn is_relevant_file(name: &str) -> bool {
    is_primary_file(name) || is_external_text_file(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_workspace(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "httpc-scan-test-{label}-{}-{}",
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
    fn scan_filters_prunes_and_ignores() {
        let root = temp_workspace("scan");
        fs::write(root.join("api.http"), "GET http://a/\n").unwrap();
        fs::write(root.join("http-client.env.json"), "{}").unwrap();
        fs::write(root.join("readme.txt"), "irrelevant").unwrap();
        fs::write(root.join("auth.interceptor.js"), "export {};").unwrap();
        fs::write(root.join("interceptor.js"), "// plain js file").unwrap();
        fs::write(root.join("notes.md"), "# notes").unwrap();
        fs::write(root.join("style.css"), "a {}").unwrap();
        fs::write(root.join("data.xml"), "<a/>").unwrap();
        fs::write(root.join("main.ts"), "export {};").unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        fs::create_dir_all(root.join("nested/deep")).unwrap();
        fs::write(root.join("nested/deep/inner.http"), "GET http://b/\n").unwrap();
        // Directory holding ONLY an interceptor must not be pruned.
        fs::create_dir_all(root.join("only-interceptor")).unwrap();
        fs::write(root.join("only-interceptor/log.ts"), "").unwrap();
        fs::write(
            root.join("only-interceptor/trace.interceptor.ts"),
            "export {};",
        )
        .unwrap();
        // Empty directory: must be pruned.
        fs::create_dir_all(root.join("empty-dir")).unwrap();
        // Ignored directory: never traversed even with relevant files.
        fs::create_dir_all(root.join("node_modules")).unwrap();
        fs::write(root.join("node_modules/leak.http"), "GET http://c/\n").unwrap();

        let mut budget = MAX_NODES;
        let mut external_budget = MAX_EXTERNAL_NODES;
        let children = scan_dir(
            &root,
            1,
            &mut budget,
            &mut external_budget,
            &["node_modules".to_string()],
        )
        .expect("root should scan");

        let names: Vec<&str> = children.iter().map(|n| n.name.as_str()).collect();
        assert!(names.contains(&"api.http"));
        assert!(names.contains(&"http-client.env.json"));
        assert!(names.contains(&"auth.interceptor.js"));
        assert!(names.contains(&"only-interceptor"));
        assert!(
            names.contains(&"interceptor.js"),
            "plain js is an external text file"
        );
        assert!(names.contains(&"notes.md"));
        assert!(names.contains(&"style.css"));
        assert!(names.contains(&"data.xml"));
        assert!(names.contains(&"main.ts"));
        assert!(names.contains(&"package.json"));
        assert!(!names.contains(&"readme.txt"), "irrelevant files hidden");
        assert!(!names.contains(&"empty-dir"), "empty dirs pruned");
        assert!(!names.contains(&"node_modules"), "ignored dirs skipped");

        // Directories sort before files.
        let first_dir_pos = children.iter().position(|n| n.is_dir).unwrap();
        let last_file_pos = children.iter().position(|n| !n.is_dir).unwrap();
        assert!(first_dir_pos < last_file_pos);

        // The nested dir carries its descendant.
        let nested = children
            .iter()
            .find(|n| n.name == "nested")
            .expect("nested present");
        let nested_children = nested.children.as_ref().expect("dir has children");
        assert!(nested_children.iter().any(|n| n.name == "deep"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn primary_files_survive_external_budget_exhaustion() {
        let root = temp_workspace("two-tier");
        for i in 0..5 {
            fs::write(root.join(format!("code-{i}.js")), "export {};").unwrap();
        }
        fs::write(root.join("api.http"), "GET http://a/\n").unwrap();
        fs::write(root.join("other.rest"), "GET http://b/\n").unwrap();

        let mut budget = MAX_NODES;
        let mut external_budget = 2;
        let children = scan_dir(&root, 1, &mut budget, &mut external_budget, &[]).unwrap();
        let names: Vec<&str> = children.iter().map(|n| n.name.as_str()).collect();
        assert!(names.contains(&"api.http"));
        assert!(names.contains(&"other.rest"));
        let external = children.iter().filter(|n| n.name.ends_with(".js")).count();
        assert_eq!(external, 2, "external files respect their own budget");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn header_rule_files_are_primary() {
        let root = temp_workspace("headers-primary");
        for name in [
            ".headers.yml",
            ".headers.yaml",
            ".headers.json",
            ".headers.toml",
        ] {
            fs::write(root.join(name), "").unwrap();
        }
        // An ordinary TOML/YAML file stays external: only the reserved
        // `.headers.*` names are primary.
        fs::write(root.join("Cargo.toml"), "").unwrap();
        fs::write(root.join("config.yaml"), "").unwrap();
        fs::write(root.join("api.http"), "GET http://a/\n").unwrap();

        let mut budget = MAX_NODES;
        // External budget 0: every external file is dropped, so only
        // primary files can survive.
        let mut external_budget = 0;
        let children = scan_dir(&root, 1, &mut budget, &mut external_budget, &[]).unwrap();
        let names: Vec<&str> = children.iter().map(|n| n.name.as_str()).collect();
        for name in [
            ".headers.yml",
            ".headers.yaml",
            ".headers.json",
            ".headers.toml",
        ] {
            assert!(names.contains(&name), "{name} must be primary: {names:?}");
        }
        assert!(
            !names.contains(&"Cargo.toml"),
            "plain toml is not a workspace file"
        );
        assert!(
            !names.contains(&"config.yaml"),
            "plain yaml needs external budget"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_budget_stops_early() {
        let root = temp_workspace("budget");
        for i in 0..10 {
            fs::write(root.join(format!("req-{i}.http")), "GET http://a/\n").unwrap();
        }
        let mut budget = 3;
        let mut external_budget = 0;
        let children = scan_dir(&root, 1, &mut budget, &mut external_budget, &[]).unwrap();
        assert!(children.len() <= 3, "budget caps nodes");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn list_directories_keeps_empty_folders_and_skips_ignored() {
        let root = temp_workspace("dirs");
        fs::create_dir_all(root.join("A/AA")).unwrap();
        fs::create_dir_all(root.join("B")).unwrap();
        fs::create_dir_all(root.join("empty")).unwrap();
        fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        fs::create_dir_all(root.join(".hidden")).unwrap();
        fs::write(root.join("A/AA/a1.http"), "GET http://a/\n").unwrap();

        let ignored = vec!["node_modules".to_string()];
        let trees = list_directories(std::slice::from_ref(&root), &ignored);
        assert_eq!(trees.len(), 1, "one root node");
        let tree = &trees[0];
        assert_eq!(tree.path, root);
        assert!(tree.is_dir);
        let children = tree.children.as_ref().unwrap();
        let names: Vec<&str> = children.iter().map(|node| node.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["A", "B", "empty"],
            "empty folders stay, hidden/ignored folders are skipped, names sort"
        );
        let aa = children[0].children.as_ref().unwrap().first().unwrap();
        assert_eq!(aa.name, "AA");
        assert!(
            aa.children.as_ref().unwrap().is_empty(),
            "deep empty folder is included"
        );

        let _ = fs::remove_dir_all(&root);
    }
}
