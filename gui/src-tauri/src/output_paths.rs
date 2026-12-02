//! Response-output directory resolution for the GUI.
//!
//! Settings values are interpreted without touching the filesystem:
//! absolute paths are used as-is; relative paths resolve against the
//! workspace root that matched (directory rules) or that contains the
//! `.http` file (default output). Matching is component-aware and
//! case-insensitive on Windows — see [`httpc_core::facade::workspace`].

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use crate::settings::{OutputRule, ResponseOutputSettings};
use httpc_core::facade::workspace::{normalize_lexical, path_key, path_within};

/// Trim a config value and drop one surrounding quote pair (Windows
/// Explorer's "Copy as path" wraps it in quotes).
fn config_value(raw: &str) -> Option<&str> {
    let mut text = raw.trim();
    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') {
        text = &text[1..text.len() - 1];
    }
    let text = text.trim();
    (!text.is_empty()).then_some(text)
}

/// Parse a non-empty configured path. Windows drive-relative paths
/// (`C:foo`) are rejected: they are neither absolute nor relative to a
/// workspace root.
fn parse_config_path(raw: &str) -> Result<Option<PathBuf>, String> {
    let Some(text) = config_value(raw) else {
        return Ok(None);
    };
    let path = PathBuf::from(text);
    let prefixed = matches!(path.components().next(), Some(Component::Prefix(_)));
    if prefixed && !path.is_absolute() {
        return Err(format!(
            "invalid output path {text:?}: drive-relative paths are not supported"
        ));
    }
    Ok(Some(normalize_lexical(&path)))
}

/// Mounted workspace roots usable for relative resolution: absolute,
/// trimmed, lexically normalized, deduped. Malformed entries are
/// ignored — roots come from the folder picker and are only hints.
pub(crate) fn parse_roots(raw: &[String]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for entry in raw {
        let Ok(Some(path)) = parse_config_path(entry) else {
            continue;
        };
        if !path.is_absolute() || !seen.insert(path_key(&path)) {
            continue;
        }
        out.push(path);
    }
    out
}

/// Fully-resolved output directory for one `.http` file.
///
/// - `Ok(None)`: nothing configured → save beside the file.
/// - `Ok(Some(dir))`: save into `dir` (created on demand).
/// - `Err`: a relative value that cannot be resolved (e.g. the file is
///   outside every mounted root); the caller warns and skips the save.
pub(crate) fn resolve_output_dir(
    output: &ResponseOutputSettings,
    http_path: &Path,
    roots: &[PathBuf],
) -> Result<Option<PathBuf>, String> {
    let http_path = normalize_lexical(http_path);
    let http_parent = http_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    if let Some(matched) = matching_rule(output, http_parent, roots) {
        let base = matched
            .root
            .clone()
            .or_else(|| deepest_root_containing(&matched.candidate, roots));
        return resolve_output_path(&matched.rule.path, &http_path, base.as_deref());
    }

    let base = deepest_root_containing(&http_path, roots);
    resolve_output_path(&output.dir, &http_path, base.as_deref())
}

/// A rule whose directory contains the `.http` file's directory.
struct MatchedRule<'a> {
    rule: &'a OutputRule,
    /// Root that made a relative `dir` match; `None` for an absolute dir.
    root: Option<PathBuf>,
    /// The absolute rule directory that matched.
    candidate: PathBuf,
}

fn matching_rule<'a>(
    output: &'a ResponseOutputSettings,
    http_parent: &Path,
    roots: &[PathBuf],
) -> Option<MatchedRule<'a>> {
    let mut best: Option<(MatchedRule<'a>, (usize, usize))> = None;
    for rule in &output.rules {
        // An empty path means "inherit from the nearest ancestor (or the
        // default)": it must not shadow a less specific rule. The tree
        // UI never stores such rows; this also keeps hand-edited files
        // predictable.
        if config_value(&rule.path).is_none() {
            continue;
        }
        let Ok(Some(dir)) = parse_config_path(&rule.dir) else {
            continue;
        };
        let candidates: Vec<(PathBuf, Option<PathBuf>)> = if dir.is_absolute() {
            vec![(dir, None)]
        } else {
            roots
                .iter()
                .map(|root| (normalize_lexical(&root.join(&dir)), Some(root.clone())))
                .collect()
        };
        for (candidate, root) in candidates {
            if !path_within(http_parent, &candidate) {
                continue;
            }
            // Deeper directories are more specific; on a tie the earlier
            // rule (and earlier root) wins because only strictly greater
            // scores replace the incumbent.
            let score = (candidate.components().count(), path_key(&candidate).len());
            if best
                .as_ref()
                .is_none_or(|(_, best_score)| score > *best_score)
            {
                best = Some((
                    MatchedRule {
                        rule,
                        root,
                        candidate,
                    },
                    score,
                ));
            }
        }
    }
    best.map(|(matched, _)| matched)
}

/// Resolve one configured output value; empty = `None` (beside file).
fn resolve_output_path(
    raw: &str,
    http_path: &Path,
    base_root: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    let Some(path) = parse_config_path(raw)? else {
        return Ok(None);
    };
    if path.is_absolute() {
        return Ok(Some(path));
    }
    let Some(root) = base_root else {
        let value = config_value(raw).unwrap_or(raw);
        return Err(format!(
            "response output path {value:?} is relative, but {} is not under any mounted workspace root",
            http_path.display()
        ));
    };
    Ok(Some(normalize_lexical(&root.join(path))))
}

/// Deepest mounted root containing `path` (component-aware).
fn deepest_root_containing(path: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    roots
        .iter()
        .filter(|root| path_within(path, root.as_path()))
        .max_by_key(|root| (root.components().count(), path_key(root.as_path()).len()))
        .cloned()
}

/// Candidate directories for the `<>` filename index and the jump
/// fallback. Independent of `output.enabled` — old references must
/// stay jumpable. Ordered by preference: the file's resolved output,
/// the default, then every rule output; deduped and existing-only.
pub(crate) fn configured_dirs(
    output: &ResponseOutputSettings,
    http_path: &Path,
    roots: &[PathBuf],
) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(Some(dir)) = resolve_output_dir(output, http_path, roots) {
        candidates.push(dir);
    }
    let http_path = normalize_lexical(http_path);
    let file_root = deepest_root_containing(&http_path, roots);
    if let Ok(Some(dir)) = resolve_output_path(&output.dir, &http_path, file_root.as_deref()) {
        candidates.push(dir);
    }
    for rule in &output.rules {
        match parse_config_path(&rule.path) {
            Ok(Some(path)) if path.is_absolute() => candidates.push(path),
            Ok(Some(path)) => {
                // A relative rule path that does not match this file is
                // ambiguous across roots; index every root's resolution
                // (a deterministic superset).
                for root in roots {
                    candidates.push(normalize_lexical(&root.join(&path)));
                }
            }
            _ => {}
        }
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for dir in candidates {
        if !dir.is_dir() || !seen.insert(path_key(&dir)) {
            continue;
        }
        out.push(dir);
    }
    out
}

/// Whether `name` is a single ordinary filename (no directory parts).
pub(crate) fn is_bare_filename(name: &str) -> bool {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    if name.contains(['/', '\\', ':']) {
        return false;
    }
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

/// First existing `dir/name` for a bare filename. Candidate order
/// (see [`configured_dirs`]) decides duplicate names.
pub(crate) fn find_output_file(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    if !is_bare_filename(name) {
        return None;
    }
    let name = name.trim();
    dirs.iter()
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "httpc-output-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn output(dir: &str, rules: &[(&str, &str)]) -> ResponseOutputSettings {
        ResponseOutputSettings {
            enabled: true,
            dir: dir.to_string(),
            rules: rules
                .iter()
                .map(|(dir, path)| OutputRule {
                    dir: dir.to_string(),
                    path: path.to_string(),
                })
                .collect(),
        }
    }

    #[test]
    fn empty_default_saves_beside_the_file() {
        let root = temp_dir("empty-default");
        let output = output("", &[]);
        let http = root.join("A/AA/a1.http");
        assert_eq!(
            resolve_output_dir(&output, &http, std::slice::from_ref(&root)).unwrap(),
            None
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn default_absolute_and_relative_paths_resolve() {
        let root = temp_dir("default");
        let absolute_dir = temp_dir("default-absolute");
        let http = root.join("A/AA/a1.http");
        let roots = std::slice::from_ref(&root);

        let absolute = output(absolute_dir.to_string_lossy().as_ref(), &[]);
        assert_eq!(
            resolve_output_dir(&absolute, &http, roots).unwrap(),
            Some(absolute_dir.clone())
        );

        let relative = output("out", &[]);
        assert_eq!(
            resolve_output_dir(&relative, &http, roots).unwrap(),
            Some(root.join("out"))
        );

        // Outside every mounted root → a relative default is an error.
        let external = temp_dir("external-file").join("x.http");
        let error = resolve_output_dir(&relative, &external, roots).unwrap_err();
        assert!(error.contains("relative"), "{error}");

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&absolute_dir);
        let _ = std::fs::remove_dir_all(external.parent().unwrap());
    }

    #[test]
    fn absolute_rules_match_recursively_and_longest_wins() {
        let root = temp_dir("abs-rules");
        let deep = root.join("A/AA");
        let out_default = root.join("out-default");
        let out_a = root.join("out-a");
        let out_aa = root.join("out-aa");
        let output = output(
            out_default.to_string_lossy().as_ref(),
            &[
                (
                    root.join("A").to_string_lossy().as_ref(),
                    out_a.to_string_lossy().as_ref(),
                ),
                (
                    deep.to_string_lossy().as_ref(),
                    out_aa.to_string_lossy().as_ref(),
                ),
            ],
        );
        let roots = std::slice::from_ref(&root);

        assert_eq!(
            resolve_output_dir(&output, &deep.join("a1.http"), roots).unwrap(),
            Some(out_aa.clone()),
            "deeper rule wins"
        );
        assert_eq!(
            resolve_output_dir(&output, &root.join("A/other.http"), roots).unwrap(),
            Some(out_a.clone()),
            "parent rule applies recursively"
        );
        assert_eq!(
            resolve_output_dir(&output, &root.join("B/b.http"), roots).unwrap(),
            Some(out_default),
            "unmatched files use the default"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn relative_rule_matches_any_root_and_uses_the_matched_root_for_output() {
        let root_a = temp_dir("root-a");
        let root_b = temp_dir("root-b");
        let roots = vec![root_a.clone(), root_b.clone()];
        let output = output("", &[("A/AA", "out")]);

        assert_eq!(
            resolve_output_dir(&output, &root_b.join("A/AA/a1.http"), &roots).unwrap(),
            Some(root_b.join("out")),
            "the file's matching root is the relative output base"
        );

        let _ = std::fs::remove_dir_all(&root_a);
        let _ = std::fs::remove_dir_all(&root_b);
    }

    #[test]
    fn nested_roots_resolve_a_rule_with_its_matched_root() {
        let outer = temp_dir("nested-outer");
        let inner = outer.join("A");
        std::fs::create_dir_all(&inner).unwrap();
        let roots = vec![outer.clone(), inner.clone()];
        // `A` matches via the outer root; `A` under the inner root would
        // be outer/A/A (which does not contain the file).
        let output = output("", &[("A", "out")]);

        let resolved = resolve_output_dir(&output, &inner.join("AA/a1.http"), &roots).unwrap();
        assert_eq!(
            resolved,
            Some(outer.join("out")),
            "relative output follows the root that matched the rule"
        );

        let _ = std::fs::remove_dir_all(&outer);
    }

    #[test]
    fn empty_rule_dir_is_ignored_and_empty_rule_path_inherits() {
        let root = temp_dir("empty-rule");
        let http = root.join("A/a.http");
        let roots = std::slice::from_ref(&root);
        let out_default = root.join("out-default");

        let ignored = output(
            out_default.to_string_lossy().as_ref(),
            &[("", root.join("out-nope").to_string_lossy().as_ref())],
        );
        assert_eq!(
            resolve_output_dir(&ignored, &http, roots).unwrap(),
            Some(out_default.clone())
        );

        let fallback = output(out_default.to_string_lossy().as_ref(), &[("A", "")]);
        assert_eq!(
            resolve_output_dir(&fallback, &http, roots).unwrap(),
            Some(out_default),
            "an empty rule path falls through to the default"
        );

        // An empty child override must not shadow a parent rule; the
        // nearest non-empty ancestor wins and the default is last.
        let nested = output(
            root.join("out-default").to_string_lossy().as_ref(),
            &[("A", "a-out"), ("A/AA", "")],
        );
        assert_eq!(
            resolve_output_dir(&nested, &root.join("A/AA/x.http"), roots).unwrap(),
            Some(root.join("a-out")),
            "empty child path inherits the nearest non-empty ancestor"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn quoted_and_dotdot_paths_are_normalized() {
        let root = temp_dir("normalize");
        let http = root.join("ws/A/a.http");
        let roots = vec![root.join("ws")];
        let abs_out = root.join("abs-out");

        let quoted = output(format!("\"{}\"", abs_out.to_string_lossy()).as_str(), &[]);
        assert_eq!(
            resolve_output_dir(&quoted, &http, &roots).unwrap(),
            Some(abs_out)
        );

        let dotdot = output("out/../results", &[]);
        assert_eq!(
            resolve_output_dir(&dotdot, &http, &roots).unwrap(),
            Some(root.join("ws/results"))
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn drive_relative_output_is_an_error() {
        let root = temp_dir("drive-relative");
        let output = output("C:foo", &[]);
        let error = resolve_output_dir(&output, &root.join("a.http"), std::slice::from_ref(&root))
            .unwrap_err();
        assert!(error.contains("drive-relative"), "{error}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn configured_dirs_orders_dedupes_and_keeps_existing_only() {
        let root = temp_dir("candidates");
        let out_a = root.join("out-a");
        let out_b = root.join("out-b");
        std::fs::create_dir_all(&out_a).unwrap();
        std::fs::create_dir_all(&out_b).unwrap();
        let missing = root.join("missing");

        let output = output(
            out_b.to_string_lossy().as_ref(),
            &[
                ("A", out_a.to_string_lossy().as_ref()),
                ("B", out_b.to_string_lossy().as_ref()),
                ("C", missing.to_string_lossy().as_ref()),
            ],
        );
        let dirs = configured_dirs(&output, &root.join("A/a.http"), &[]);
        assert_eq!(
            dirs,
            vec![out_b.clone(), out_a.clone()],
            "resolved default first, rules next, duplicates/missing dropped"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn relative_rule_outputs_are_indexed_under_every_root() {
        let root_a = temp_dir("index-root-a");
        let root_b = temp_dir("index-root-b");
        let out_a = root_a.join("out");
        let out_b = root_b.join("out");
        std::fs::create_dir_all(&out_a).unwrap();
        std::fs::create_dir_all(&out_b).unwrap();

        let output = output("", &[("A", "out")]);
        let dirs = configured_dirs(
            &output,
            &root_a.join("A/a.http"),
            &[root_a.clone(), root_b.clone()],
        );
        assert_eq!(dirs, vec![out_a, out_b]);

        let _ = std::fs::remove_dir_all(&root_a);
        let _ = std::fs::remove_dir_all(&root_b);
    }

    #[test]
    fn bare_filenames_and_lookup() {
        assert!(is_bare_filename("2026-11-27T120000.200.json"));
        assert!(is_bare_filename("  body.json  "));
        assert!(!is_bare_filename(""));
        assert!(!is_bare_filename("."));
        assert!(!is_bare_filename(".."));
        assert!(!is_bare_filename("dir/body.json"));
        assert!(!is_bare_filename(r"dir\body.json"));
        assert!(!is_bare_filename("C:body.json"));

        let root = temp_dir("lookup");
        let a = root.join("a");
        let b = root.join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(b.join("x.json"), "{}").unwrap();
        assert_eq!(
            find_output_file("x.json", &[a, b.clone()]),
            Some(b.join("x.json")),
            "first directory containing the file wins"
        );
        assert_eq!(find_output_file("../x.json", &[b]), None);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn matching_is_case_insensitive_on_windows() {
        let root = temp_dir("case");
        let output = output("", &[(root.join("A/AA").to_string_lossy().as_ref(), "out")]);
        let resolved = resolve_output_dir(
            &output,
            &root.join("a/aa/x.http"),
            std::slice::from_ref(&root),
        )
        .unwrap();
        assert_eq!(resolved, Some(root.join("out")));
        let _ = std::fs::remove_dir_all(&root);
    }
}
