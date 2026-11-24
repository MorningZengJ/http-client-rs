//! Editor jump targets: where a Ctrl+click on `{{var}}` or a file
//! reference should navigate. Pure functions — the Tauri layer only
//! forwards editor state.

use std::path::{Path, PathBuf};

use crate::env;
use crate::session;
use crate::vars::{self, PLACEHOLDER, VarMap};

/// Destination of a variable-definition jump: the file that defines the
/// variable plus a 0-based cursor position inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    pub file: PathBuf,
    /// 0-based line.
    pub line: usize,
    /// 0-based column (UTF-16 units, matching Monaco).
    pub column: usize,
}

/// Resolve the definition of `{{name}}` for the `.http` file at
/// `http_path` with editor buffer `content`:
///
/// 1. an in-file `> name = …` extract rule (line of the rule),
/// 2. an environment file key (see [`env::find_variable_source`]),
/// 3. a `.httpc-session.json` key (persisted extract from an earlier run).
///
/// `None` for dynamic variables (`$…`), unknown names, or missing files.
pub fn variable_definition(
    http_path: &Path,
    content: &str,
    name: &str,
    environment: Option<&str>,
) -> Option<Definition> {
    let name = name.trim();
    if name.is_empty() || name.starts_with('$') {
        return None;
    }

    // 1. In-file extract rule `> name = source` (skip `>>` save lines).
    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with('>') || trimmed.starts_with(">>") {
            continue;
        }
        let Some((lhs, _)) = trimmed[1..].split_once('=') else {
            continue;
        };
        if lhs.trim() == name {
            // Column of the name itself (UTF-16, Monaco-style).
            let prefix = line.len() - trimmed.len(); // leading indent
            let after_gt = &trimmed[1..];
            let name_col = prefix + 1 + (after_gt.len() - after_gt.trim_start().len());
            return Some(Definition {
                file: http_path.to_path_buf(),
                line: idx,
                column: line[..name_col].encode_utf16().count(),
            });
        }
    }

    // 2. Environment file.
    if let Some(src) = env::find_variable_source(http_path, name, environment) {
        return Some(Definition {
            file: src.file,
            line: src.line,
            column: src.column,
        });
    }

    // 3. Session file (value extracted by an earlier run).
    let session_path = session::Session::path_for(http_path);
    if session_path.is_file() {
        let text = std::fs::read_to_string(&session_path).ok()?;
        let env_block = environment.unwrap_or("");
        let (line, column) = find_session_key(&text, env_block, name)?;
        return Some(Definition {
            file: session_path,
            line,
            column,
        });
    }
    None
}

/// Resolve a file reference (`< ./body.json`, `>> out/{{name}}.json`)
/// against the `.http` file's directory, substituting `{{…}}` from the
/// given variables. `None` when substitution fails or the file is
/// missing — no jump rather than a dead link.
pub fn resolve_file_reference(
    http_path: &Path,
    reference: &str,
    vars: &VarMap,
) -> Option<PathBuf> {
    let expanded = vars::substitute(reference, vars).ok()?;
    let base = http_path.parent().unwrap_or_else(|| Path::new("."));
    let path = base.join(expanded.trim());
    if path.is_file() {
        Some(path)
    } else {
        None
    }
}

/// Line/column of `"name"` as a key inside one block of the session
/// JSON (`{ "<env>": { "name": … } }`; empty env key when none selected).
fn find_session_key(text: &str, env_block: &str, name: &str) -> Option<(usize, usize)> {
    let header = format!("\"{env_block}\"");
    let start = text.find(&header)?;
    let open = text[start + header.len()..].find('{')? + start + header.len();
    let end = json_block_end(text, open + 1);
    let pattern = format!("\"{name}\"");
    let rel = text[open + 1..end].find(&pattern)?;
    let offset = open + 1 + rel;
    let after = offset + pattern.len();
    if !text[after..end].trim_start().starts_with(':') {
        return None;
    }
    let line = text[..offset].matches('\n').count();
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    Some((line, text[line_start..offset].encode_utf16().count()))
}

/// Index just past the `}` matching the `{` before `open` (string- and
/// escape-aware); end of text when unbalanced.
fn json_block_end(text: &str, open: usize) -> usize {
    let mut depth = 1usize;
    let mut in_string = false;
    let mut escaped = false;
    for (i, ch) in text[open..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return open + i;
                }
            }
            _ => {}
        }
    }
    text.len()
}

/// Names of every jumpable `{{…}}` placeholder in `content` (for the
/// editor's hover/click decorations). Dynamic `$…` names are excluded —
/// they have no definition to jump to.
pub fn jumpable_variables(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for caps in PLACEHOLDER.captures_iter(content) {
        let name = caps[1].trim();
        if name.is_empty() || name.starts_with('$') {
            continue;
        }
        if !out.iter().any(|existing| existing == name) {
            out.push(name.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct TempWs {
        root: PathBuf,
    }

    impl TempWs {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "httpc-navigate-test-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&root).unwrap();
            Self { root }
        }

        fn write(&self, rel: &str, content: &str) -> PathBuf {
            let path = self.root.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, content).unwrap();
            path
        }
    }

    impl Drop for TempWs {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn extract_rule_wins_over_env_file() {
        let ws = TempWs::new();
        ws.write("http-client.env.json", r#"{"dev":{"token":"env"}}"#);
        let http = ws.write(
            "a.http",
            "GET http://x/\n> token = json.data.token\nAuthorization: {{token}}\n",
        );
        let content = fs::read_to_string(&http).unwrap();

        let def = variable_definition(&http, &content, "token", Some("dev"))
            .expect("definition exists");
        assert_eq!(def.file, http, "in-file rule beats the env file");
        assert_eq!(def.line, 1, "0-based line of the `> token` rule");
        assert!(def.column > 0);
    }

    #[test]
    fn env_variable_jumps_to_env_file() {
        let ws = TempWs::new();
        ws.write(
            "http-client.env.json",
            "{\n  \"dev\": {\n    \"host\": \"http://h\"\n  }\n}\n",
        );
        let http = ws.write("a.http", "GET {{host}}/\n");

        let def = variable_definition(&http, "GET {{host}}/\n", "host", Some("dev"))
            .expect("definition exists");
        assert_eq!(def.file, ws.root.join("http-client.env.json"));
        assert_eq!(def.line, 2, "line of the \"host\" key");
    }

    #[test]
    fn session_variable_jumps_to_session_file() {
        let ws = TempWs::new();
        let http = ws.write("a.http", "GET http://x/\nAuthorization: {{sid}}\n");
        ws.write(
            ".httpc-session.json",
            "{\n  \"dev\": {\n    \"sid\": \"abc\"\n  }\n}\n",
        );

        let def = variable_definition(&http, "GET http://x/\n", "sid", Some("dev"))
            .expect("session has the key");
        assert_eq!(def.file, ws.root.join(".httpc-session.json"));
        assert_eq!(def.line, 2);
    }

    #[test]
    fn dynamic_and_unknown_variables_have_no_target() {
        let ws = TempWs::new();
        let http = ws.write("a.http", "GET http://x/\n");
        assert!(variable_definition(&http, "", "$random.uuid", None).is_none());
        assert!(variable_definition(&http, "", "$timestamp", None).is_none());
        assert!(variable_definition(&http, "", "nope", None).is_none());
        assert!(variable_definition(&http, "", "", None).is_none());
    }

    #[test]
    fn file_reference_resolves_relative_and_substitutes() {
        let ws = TempWs::new();
        let http = ws.write("a.http", "POST http://x/\n\n< ./body.json\n");
        ws.write("body.json", r#"{"k":1}"#);

        let mut vars = VarMap::new();
        vars.insert("name".into(), "out".into());

        let hit = resolve_file_reference(&http, "./body.json", &vars).expect("exists");
        assert_eq!(hit, ws.root.join("body.json"));

        ws.write("out.json", "{}");
        let hit = resolve_file_reference(&http, "./{{name}}.json", &vars).expect("substituted");
        assert_eq!(hit, ws.root.join("out.json"));

        // Missing file → no jump instead of a dead link.
        assert!(resolve_file_reference(&http, "./missing.json", &vars).is_none());
        // Unresolvable variable → no jump.
        assert!(resolve_file_reference(&http, "./{{nope}}.json", &vars).is_none());
    }

    #[test]
    fn jumpable_variables_skip_dynamics_and_dedupe() {
        let content = "{{host}} {{host}} {{$uuid}} {{  token  }} {{}}";
        assert_eq!(jumpable_variables(content), vec!["host", "token"]);
    }
}
