//! Editor jump targets: where a Ctrl+click on `{{var}}` or a file
//! reference should navigate. Pure functions — the Tauri layer only
//! forwards editor state.

use std::path::{Path, PathBuf};

use crate::env;
use crate::parser;
use crate::session;
use crate::text::json_block_end;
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
/// 2. an environment file key for the selected `environment` (skipped
///    when no environment is selected — the editor offers an
///    environment picker instead of guessing one),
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

    // 1. In-file extract rule `> name = source`. Reuse the parser's rule
    // semantics so `>>` save lines and `> {%` scripts are skipped exactly
    // as the executor skips them.
    let scripts = parser::scan_scripts(content);
    for (idx, line) in scripts.text.lines().enumerate() {
        if parser::line_in_script_ranges(&scripts.ranges, idx) {
            continue;
        }
        let Some(rule) = parser::parse_extract_directive(line) else {
            continue;
        };
        if rule.name != name {
            continue;
        }
        // Column of the name itself (UTF-16, Monaco-style).
        let trimmed = line.trim_start();
        let after_gt = trimmed.strip_prefix('>').unwrap_or(trimmed);
        let name_col =
            (line.len() - trimmed.len()) + 1 + (after_gt.len() - after_gt.trim_start().len());
        return Some(Definition {
            file: http_path.to_path_buf(),
            line: idx,
            column: crate::text::utf16_len(&line[..name_col]),
        });
    }

    // 2. Environment file, only for the environment the user selected.
    //    Without one, the editor lists the defining environments and lets
    //    the user pick — jumping to an arbitrary environment would lie.
    if let Some(environment) = environment
        && let Some(src) = env::find_variable_source(http_path, name, Some(environment))
    {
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

/// Where `{{name}}` is defined for one visible environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentDefinition {
    pub environment: String,
    pub file: PathBuf,
    /// 0-based line of the environment key.
    pub line: usize,
    /// 0-based column (UTF-16 units, matching Monaco).
    pub column: usize,
}

/// Every visible environment that defines `{{name}}`, sorted by
/// environment name. Used by the editor's Ctrl+Click menu whenever no
/// active environment applies: header-rule files have none, and `.http`
/// tabs without a selected environment let the user pick one instead of
/// jumping to an arbitrary environment.
///
/// Visibility and precedence match a normal run: the same
/// `load_environments` discovery, private-before-shared resolution.
/// Only environment-file keys are reported — header-rule files carry no
/// in-file extract rules or session state.
pub fn environment_definitions(path: &Path, name: &str) -> Vec<EnvironmentDefinition> {
    let name = name.trim();
    if name.is_empty() || name.starts_with('$') {
        return Vec::new();
    }
    // A malformed environment file is a silent no-op, matching the
    // unknown-variable behavior of `variable_definition`.
    let Ok(envs) = env::load_environments(path) else {
        return Vec::new();
    };
    envs.names()
        .into_iter()
        .filter_map(|environment| {
            let source = env::find_variable_source(path, name, Some(environment))?;
            Some(EnvironmentDefinition {
                environment: environment.to_string(),
                file: source.file,
                line: source.line,
                column: source.column,
            })
        })
        .collect()
}

/// Resolve a file reference (`< ./body.json`, `>> out/{{name}}.json`)
/// against the `.http` file's directory, substituting `{{…}}` from the
/// given variables. `None` when substitution fails or the file is
/// missing — no jump rather than a dead link.
pub fn resolve_file_reference(http_path: &Path, reference: &str, vars: &VarMap) -> Option<PathBuf> {
    let expanded = vars::substitute(reference, vars).ok()?;
    let base = http_path.parent().unwrap_or_else(|| Path::new("."));
    let path = base.join(expanded.trim());
    if path.is_file() { Some(path) } else { None }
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
    Some((line, crate::text::utf16_len(&text[line_start..offset])))
}

/// Names of every jumpable `{{…}}` placeholder in `content` (for the
/// editor's hover/click decorations). Dynamic `$…` names are excluded —
/// they have no definition to jump to.
pub fn jumpable_variables(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    let scripts = parser::scan_scripts(content);
    for caps in PLACEHOLDER.captures_iter(content) {
        let whole = caps.get(0).expect("capture 0 exists");
        let line = content[..whole.start()]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count();
        if parser::line_in_script_ranges(&scripts.ranges, line) {
            continue;
        }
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

        let def =
            variable_definition(&http, &content, "token", Some("dev")).expect("definition exists");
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
    fn no_environment_skips_env_files_but_keeps_in_file_rules_and_session() {
        let ws = TempWs::new();
        ws.write("http-client.env.json", r#"{"dev":{"token":"env"}}"#);
        let http = ws.write("a.http", "GET {{token}}/\n");
        assert!(
            variable_definition(&http, "GET {{token}}/\n", "token", None).is_none(),
            "no selected environment must not guess an environment"
        );

        let with_rule = ws.write(
            "b.http",
            "GET http://x/\n> token = json.data.token\nAuthorization: {{token}}\n",
        );
        let content = fs::read_to_string(&with_rule).unwrap();
        let def =
            variable_definition(&with_rule, &content, "token", None).expect("in-file rule exists");
        assert_eq!(
            def.file, with_rule,
            "in-file rules are environment-independent"
        );
        assert_eq!(def.line, 1);

        let session = ws.write("c.http", "GET http://x/\nAuthorization: {{sid}}\n");
        ws.write(
            ".httpc-session.json",
            "{\n  \"\": {\n    \"sid\": \"abc\"\n  }\n}\n",
        );
        let def =
            variable_definition(&session, "GET http://x/\n", "sid", None).expect("session exists");
        assert_eq!(def.file, ws.root.join(".httpc-session.json"));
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

    #[test]
    fn environment_definitions_lists_only_defining_envs() {
        let ws = TempWs::new();
        ws.write(
            "http-client.env.json",
            "{\n  \"dev\": {\n    \"token\": \"a\"\n  },\n  \"prod\": {\n    \"token\": \"b\"\n  },\n  \"staging\": {\n    \"other\": \"c\"\n  }\n}\n",
        );
        let headers = ws.write(
            "api/.headers.yaml",
            "rules:\n  - headers:\n      Authorization: 'Bearer {{token}}'\n",
        );

        let defs = environment_definitions(&headers, "token");
        let names: Vec<&str> = defs.iter().map(|def| def.environment.as_str()).collect();
        assert_eq!(
            names,
            vec!["dev", "prod"],
            "sorted; staging does not define it"
        );
        assert!(
            defs.iter()
                .all(|def| def.file == ws.root.join("http-client.env.json")),
            "all resolve to the shared env file"
        );
        assert_eq!(defs[0].line, 2, "0-based line of dev's token key");
        assert_eq!(defs[1].line, 5, "0-based line of prod's token key");
    }

    #[test]
    fn environment_definitions_prefers_private_override() {
        let ws = TempWs::new();
        ws.write(
            "api/http-client.env.json",
            "{\n  \"dev\": {\n    \"token\": \"shared\"\n  }\n}\n",
        );
        ws.write(
            "api/http-client.private.env.json",
            "{\n  \"dev\": {\n    \"token\": \"private\"\n  }\n}\n",
        );
        let headers = ws.write("api/.headers.json", "{}");

        let defs = environment_definitions(&headers, "token");
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].environment, "dev");
        assert_eq!(
            defs[0].file,
            ws.root.join("api/http-client.private.env.json"),
            "private file wins for the same environment"
        );
    }

    #[test]
    fn environment_definitions_ignores_empty_dynamic_and_unknown() {
        let ws = TempWs::new();
        let headers = ws.write("api/.headers.toml", "rules = []\n");
        assert!(environment_definitions(&headers, "").is_empty());
        assert!(environment_definitions(&headers, "$uuid").is_empty());
        assert!(environment_definitions(&headers, "nope").is_empty());
    }
}
