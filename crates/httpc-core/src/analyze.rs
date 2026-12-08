//! Static analysis for editors: diagnostics (syntax errors, undefined
//! variables) and context-aware completions.
//!
//! All positions are **0-based line/column**, matching the Monaco/VS
//! Code convention. The same functions power the Tauri GUI today and can
//! back an LSP server later.

use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

use crate::error::HttpcError;
use crate::parser::{ScriptIndex, parse_str, scan_scripts};
use crate::vars::{DYNAMIC_COMPLETIONS, PLACEHOLDER, SubstError, VarMap, resolve_dynamic};

/// Variables a handler script defines with `request.variables.set` /
/// `client.global.set`. Handlers are opaque to Monaco's `.http` grammar,
/// but these names are valid `{{placeholders}}` in the request they
/// configure or in later requests, so diagnostics and completions must
/// know about them.
fn script_set_variables(scripts: &ScriptIndex<'_>) -> HashSet<String> {
    static SET_RE: OnceLock<Regex> = OnceLock::new();
    if scripts.ranges.is_empty() {
        return HashSet::new();
    }
    let set_re = SET_RE.get_or_init(|| {
        Regex::new(
            r#"(?:request\.variables|client\.variables\.request|client\.global|client\.variables\.global)\.set\(\s*["']([^"']+)["']"#,
        )
        .expect("static script-set regex is valid")
    });
    let lines: Vec<&str> = scripts.text.split('\n').collect();
    let mut out = HashSet::new();
    for &(start, end) in &scripts.ranges {
        let Some(slice) = lines.get(start..=end.min(lines.len().saturating_sub(1))) else {
            continue;
        };
        let script = slice.join("\n");
        for captures in set_re.captures_iter(&script) {
            out.insert(captures[1].to_string());
        }
    }
    out
}

/// Marker severity, editor-agnostic (map to Monaco `MarkerSeverity` /
/// LSP `DiagnosticSeverity` at the boundary).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// One diagnostic marker. Lines and columns are 0-based; `end_*` is
/// exclusive, as Monaco expects.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Diagnostic {
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
    pub severity: Severity,
    pub message: String,
}

/// Completion kind, editor-agnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CompletionKind {
    Method,
    Header,
    Variable,
    Directive,
}

/// One completion candidate.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CompletionItem {
    pub label: String,
    pub kind: CompletionKind,
    /// Short description shown next to the label.
    pub detail: Option<String>,
    /// Text actually inserted; defaults to `label`.
    pub insert_text: String,
}

/// Analyze editor content for `path`.
///
/// - Parse errors become [`Severity::Error`] markers (file-reference
///   failures included).
/// - Every `{{placeholder}}` that is neither a known variable nor a
///   dynamic variable becomes a [`Severity::Warning`]; malformed dynamic
///   variables are warned about too.
///
/// The two checks are independent: a syntax error does not suppress
/// variable feedback and vice versa.
pub fn diagnostics(content: &str, path: &Path, vars: &VarMap) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    match parse_str(content, path) {
        Ok(_) => {}
        Err(HttpcError::NoRequests(_)) => {}
        Err(error) => {
            if let Some(diagnostic) = parse_error_diagnostic(&error, content) {
                out.push(diagnostic);
            }
        }
    }
    // One script scan shared by the placeholder filter and the
    // script-defined variable set.
    let scripts = scan_scripts(content);
    out.extend(undefined_variable_diagnostics(content, vars, &scripts));
    out
}

/// Map a parser error onto a marker. Errors without a source location
/// (e.g. an unreadable included file reported as [`HttpcError::Io`]) are
/// skipped here; they still surface when the request runs.
fn parse_error_diagnostic(error: &HttpcError, content: &str) -> Option<Diagnostic> {
    let (line_1_based, message) = match error {
        HttpcError::Parse { line, message, .. }
        | HttpcError::InvalidHeader { line, message, .. } => (*line, message.clone()),
        HttpcError::Unsupported { line, feature, .. } => (*line, format!("unsupported: {feature}")),
        _ => return None,
    };
    let line = line_1_based.saturating_sub(1);
    let end_column = line_end_column(content, line);
    Some(Diagnostic {
        line,
        column: 0,
        end_line: line,
        end_column,
        severity: Severity::Error,
        message,
    })
}

/// Warnings for placeholders that cannot be resolved.
fn undefined_variable_diagnostics(
    content: &str,
    vars: &VarMap,
    scripts: &ScriptIndex<'_>,
) -> Vec<Diagnostic> {
    let line_starts = line_start_offsets(content);
    let script_vars = script_set_variables(scripts);
    let mut out = Vec::new();
    for caps in PLACEHOLDER.captures_iter(content) {
        let whole = caps.get(0).expect("capture 0 exists");
        let (line, _) = offset_to_position(&line_starts, content, whole.start());
        if crate::parser::line_in_script_ranges(&scripts.ranges, line) {
            continue;
        }
        let name = caps[1].trim();
        if vars.contains_key(name) || script_vars.contains(name) {
            continue;
        }
        let message = match resolve_dynamic(name) {
            Ok(_) => continue,
            Err(SubstError::Undefined(_)) if name.starts_with('$') => {
                format!("unsupported dynamic variable {{{{{name}}}}}")
            }
            Err(SubstError::Undefined(_)) => format!("undefined variable {{{{{name}}}}}"),
            Err(SubstError::InvalidDynamic { message, .. }) => {
                format!("invalid dynamic variable {{{{{name}}}}}: {message}")
            }
        };
        let (start_line, start_column) = offset_to_position(&line_starts, content, whole.start());
        let (end_line, end_column) = offset_to_position(&line_starts, content, whole.end());
        out.push(Diagnostic {
            line: start_line,
            column: start_column,
            end_line,
            end_column,
            severity: Severity::Warning,
            message,
        });
    }
    out
}

/// Completions for the cursor at 0-based `(line, column)`.
///
/// Context detection is line-based and intentionally tolerant of broken
/// syntax — completions must work while the user is still typing:
/// - inside an unclosed `{{` → variables (environment, session, dynamic)
/// - `>` set-directive line → extraction sources
/// - first content line of a `###` block → HTTP methods
/// - header region (no blank line yet) → common header names
/// - otherwise (body, `###`, comments) → nothing
pub fn completions(
    content: &str,
    line: usize,
    column: usize,
    vars: &VarMap,
    ignore_case: bool,
) -> Vec<CompletionItem> {
    let scripts = scan_scripts(content);
    let lines: Vec<&str> = scripts.text.split('\n').collect();
    let Some(current) = lines.get(line) else {
        return Vec::new();
    };
    // Script bodies are JavaScript: no `.http` completions inside them.
    if crate::parser::line_in_script_ranges(&scripts.ranges, line) {
        return Vec::new();
    }
    let script_vars = script_set_variables(&scripts);
    let before = safe_prefix(current, column);

    // Inside an unclosed `{{ …` on this line.
    if let Some(open) = before.rfind("{{")
        && !before[open + 2..].contains("}}")
    {
        let partial = before[open + 2..].trim_start();
        let mut known = vars.clone();
        for name in &script_vars {
            known.insert(name.clone(), String::new());
        }
        return variable_completions(partial, &known, ignore_case);
    }

    let trimmed = before.trim_start();
    if trimmed.starts_with("###") {
        return Vec::new();
    }

    // `> name = …` extraction sources: suggest only in the source position
    // (after `=`); before `=` the user is typing the variable name.
    if trimmed.starts_with('>') && !trimmed.starts_with(">>") {
        let after_arrow = trimmed.strip_prefix('>').unwrap_or("");
        return match after_arrow.split_once('=') {
            None => Vec::new(),
            Some((_, source_partial)) => {
                let partial = source_partial.trim_start();
                vec![
                    item(
                        "body",
                        CompletionKind::Variable,
                        Some("raw response body"),
                        "body",
                    ),
                    item(
                        "json.",
                        CompletionKind::Variable,
                        Some("path into the response JSON"),
                        "json.",
                    ),
                    item(
                        "header.",
                        CompletionKind::Variable,
                        Some("response header name"),
                        "header.",
                    ),
                    item(
                        "xpath.",
                        CompletionKind::Variable,
                        Some("XPath 1.0 expression against the XML response body"),
                        "xpath.",
                    ),
                ]
                .into_iter()
                .filter(|candidate| prefix_matches(&candidate.label, partial, ignore_case))
                .collect()
            }
        };
    }

    // A comment line gets no completions, except for `@directive` names.
    if let Some(partial) = directive_partial(trimmed) {
        return directive_completions(partial, ignore_case);
    }
    if trimmed.starts_with('#') || trimmed.starts_with("//") {
        return Vec::new();
    }

    // Locate the block start: nearest `###` line above, else file start.
    let block_start = lines[..line]
        .iter()
        .rposition(|l| l.starts_with("###"))
        .map(|idx| idx + 1)
        .unwrap_or(0);

    // Blank line already appeared in this block → body region.
    let blank_before = lines[block_start..line].iter().any(|l| l.trim().is_empty());
    if blank_before {
        return Vec::new();
    }

    // Count content lines (non-blank, non-comment) before the current one.
    let content_before = lines[block_start..line]
        .iter()
        .filter(|l| {
            let t = l.trim_start();
            !t.is_empty() && !t.starts_with('#') && !t.starts_with("//")
        })
        .count();

    if content_before == 0 {
        // Request-line position: suggest methods (prefix-filtered).
        return method_completions(trimmed, ignore_case);
    }
    if trimmed.is_empty() || !trimmed.contains(':') {
        // Header region: the request line exists, no blank line yet.
        return header_completions(trimmed, ignore_case);
    }
    Vec::new()
}

fn item(
    label: &str,
    kind: CompletionKind,
    detail: Option<&str>,
    insert_text: &str,
) -> CompletionItem {
    CompletionItem {
        label: label.to_string(),
        kind,
        detail: detail.map(str::to_string),
        insert_text: insert_text.to_string(),
    }
}

fn method_completions(prefix: &str, ignore_case: bool) -> Vec<CompletionItem> {
    const METHODS: &[&str] = &[
        "GET",
        "POST",
        "PUT",
        "DELETE",
        "PATCH",
        "HEAD",
        "OPTIONS",
        "TRACE",
        "PURGE",
        "WEBSOCKET",
        "GRAPHQL",
    ];
    METHODS
        .iter()
        .filter(|method| prefix_matches(method, prefix, ignore_case))
        .map(|method| item(method, CompletionKind::Method, Some("HTTP method"), method))
        .collect()
}

/// Text after `@` when the cursor is on a `# @directive` /
/// `// @directive` line.
fn directive_partial(line: &str) -> Option<&str> {
    let comment = line
        .strip_prefix("//")
        .or_else(|| line.strip_prefix('#'))?
        .trim_start();
    comment.strip_prefix('@')
}

fn directive_completions(partial: &str, ignore_case: bool) -> Vec<CompletionItem> {
    // (name without `@`, takes a value)
    const DIRECTIVES: &[(&str, bool)] = &[
        ("no-redirect", false),
        ("no-cookie-jar", false),
        ("no-auto-encoding", false),
        ("no-log", false),
        ("no-proxy", false),
        ("proxy", true),
        ("timeout", true),
        ("connection-timeout", true),
    ];
    DIRECTIVES
        .iter()
        .filter(|(name, _)| prefix_matches(name, partial, ignore_case))
        .map(|(name, takes_value)| {
            let label = format!("@{name}");
            let insert = if *takes_value {
                format!("{label} ")
            } else {
                label.clone()
            };
            item(
                &label,
                CompletionKind::Directive,
                Some("request directive"),
                &insert,
            )
        })
        .collect()
}

fn header_completions(prefix: &str, ignore_case: bool) -> Vec<CompletionItem> {
    const HEADERS: &[&str] = &[
        "Accept",
        "Accept-Encoding",
        "Accept-Language",
        "Authorization",
        "Cache-Control",
        "Connection",
        "Content-Encoding",
        "Content-Length",
        "Content-Type",
        "Cookie",
        "Host",
        "If-Match",
        "If-None-Match",
        "Origin",
        "Pragma",
        "Proxy-Authorization",
        "Range",
        "Referer",
        "Retry-After",
        "User-Agent",
        "X-Forwarded-For",
        "X-Request-Id",
    ];
    HEADERS
        .iter()
        .filter(|header| prefix_matches(header, prefix, ignore_case))
        .map(|header| item(header, CompletionKind::Header, Some("HTTP header"), header))
        .collect()
}

fn variable_completions(partial: &str, vars: &VarMap, ignore_case: bool) -> Vec<CompletionItem> {
    let mut out: Vec<CompletionItem> = vars
        .keys()
        .filter(|name| prefix_matches(name, partial, ignore_case))
        .map(|name| item(name, CompletionKind::Variable, Some("variable"), name))
        .collect();
    out.extend(
        DYNAMIC_COMPLETIONS
            .iter()
            .filter(|(label, _, _)| prefix_matches(label, partial, ignore_case))
            .map(|(label, insert, detail)| {
                item(label, CompletionKind::Variable, Some(detail), insert)
            }),
    );
    out.extend(
        crate::faker::FAKER_METHODS
            .iter()
            .filter(|(path, _, _)| prefix_matches(&format!("$random.{path}"), partial, ignore_case))
            .map(|(path, detail, _)| {
                let label = format!("$random.{path}");
                item(&label, CompletionKind::Variable, Some(detail), &label)
            }),
    );
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out.dedup_by(|a, b| a.label == b.label);
    out
}

/// Completion prefix match honoring the `completion_ignore_case`
/// setting (case-insensitive by default).
fn prefix_matches(haystack: &str, prefix: &str, ignore_case: bool) -> bool {
    if ignore_case {
        starts_with_ci(haystack, prefix)
    } else {
        haystack.starts_with(prefix)
    }
}

/// Case-insensitive prefix match.
fn starts_with_ci(haystack: &str, prefix: &str) -> bool {
    haystack.to_lowercase().starts_with(&prefix.to_lowercase())
}

/// Byte offsets where each line starts, for offset → line/column lookup.
fn line_start_offsets(content: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (idx, byte) in content.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(idx + 1);
        }
    }
    starts
}

fn offset_to_position(line_starts: &[usize], content: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(content.len());
    let line = match line_starts.binary_search(&offset) {
        Ok(exact) => exact,
        Err(insert) => insert.saturating_sub(1),
    };
    let line_start = line_starts[line];
    (
        line,
        crate::text::utf16_column(&content[line_start..], offset - line_start),
    )
}

/// Column of the last character on `line` (0-based, end-exclusive, UTF-16
/// code units), or 0.
fn line_end_column(content: &str, line: usize) -> usize {
    content
        .lines()
        .nth(line)
        .map(crate::text::utf16_len)
        .unwrap_or(0)
}

/// Cut `text` before UTF-16 column `column` (Monaco-style), clamping to a
/// char boundary so astral characters never panic.
fn safe_prefix(text: &str, column: usize) -> &str {
    &text[..crate::text::utf16_prefix_end(text, column)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn vars(pairs: &[(&str, &str)]) -> VarMap {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// Test default: case-insensitive matching (the GUI setting's
    /// default value); `completions(.., false)` covers the other mode.
    fn comp(content: &str, line: usize, column: usize, vars: &VarMap) -> Vec<CompletionItem> {
        completions(content, line, column, vars, true)
    }

    fn diag(content: &str, vars: &VarMap) -> Vec<Diagnostic> {
        diagnostics(content, Path::new("test.http"), vars)
    }

    #[test]
    fn parse_errors_become_error_markers() {
        let out = diag("GET http://a/\nnot-a-header\n", &VarMap::new());
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].severity, Severity::Error);
        assert_eq!(out[0].line, 1, "0-based line of the bad header");
        assert!(out[0].message.contains("Name: Value"));
    }

    #[test]
    fn undefined_variable_is_a_warning_with_position() {
        let content = "GET http://a/\nX-Api: {{missing}}\n";
        let out = diag(content, &vars(&[("known", "1")]));
        assert_eq!(out.len(), 1);
        let marker = &out[0];
        assert_eq!(marker.severity, Severity::Warning);
        assert_eq!(marker.line, 1);
        assert_eq!(marker.column, 7, "{{ starts after 'X-Api: '");
        assert_eq!(marker.end_column, 7 + "{{missing}}".len());
        assert!(marker.message.contains("{{missing}}"));
    }

    #[test]
    fn diagnostic_columns_are_utf16_after_non_ascii() {
        // Byte columns would report 22 (中文 is 3 bytes each); Monaco
        // expects UTF-16 code units.
        let content = "GET http://a/中文?x={{missing}}\n";
        let out = diag(content, &VarMap::new());
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].line, 0);
        assert_eq!(out[0].column, 18);
        assert_eq!(out[0].end_column, 18 + "{{missing}}".len());

        // Astral characters occupy two UTF-16 code units (four UTF-8 bytes).
        let content = "GET http://a/😀?x={{missing}}\n";
        let out = diag(content, &VarMap::new());
        assert_eq!(out[0].column, 18);
    }

    #[test]
    fn completion_prefix_counts_utf16_units() {
        let content = "GET http://a/\nX-T: 😀{{ho";
        // 5 units for "X-T: ", 2 for the emoji, 2 for "{{", 2 for "ho".
        let out = comp(content, 1, 11, &vars(&[("host", "http://h")]));
        assert!(out.iter().any(|c| c.label == "host"), "{out:?}");
    }

    #[test]
    fn safe_prefix_clamps_inside_surrogate_pairs() {
        assert_eq!(safe_prefix("😀ab", 2), "😀");
        assert_eq!(safe_prefix("😀ab", 3), "😀a");
    }

    #[test]
    fn offset_to_position_reports_utf16_columns() {
        let content = "😀x\n中文y";
        let starts = line_start_offsets(content);
        assert_eq!(offset_to_position(&starts, content, 4), (0, 2));
        assert_eq!(offset_to_position(&starts, content, content.len()), (1, 3));
        assert_eq!(line_end_column(content, 0), 3);
        assert_eq!(line_end_column(content, 1), 3);
    }

    #[test]
    fn known_and_dynamic_variables_produce_no_warnings() {
        let content = "GET {{host}}/x?ts={{$timestamp}}&k={{known}}\n";
        let out = diag(content, &vars(&[("host", "http://h"), ("known", "1")]));
        assert!(out.is_empty(), "unexpected: {out:?}");
    }

    #[test]
    fn malformed_dynamic_variable_is_warned() {
        let out = diag("GET http://a/?x={{$random.integer(1)}}\n", &VarMap::new());
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].severity, Severity::Warning);
        assert!(out[0].message.contains("invalid dynamic"));
    }

    #[test]
    fn parse_error_and_variable_warnings_coexist() {
        // Bad header line AND an undefined variable on the request line.
        let out = diag("GET {{nope}}/\nbad-header\n", &VarMap::new());
        let has_error = out.iter().any(|d| d.severity == Severity::Error);
        let has_warning = out.iter().any(|d| d.severity == Severity::Warning);
        assert!(has_error && has_warning, "got: {out:?}");
    }

    #[test]
    fn empty_file_has_no_diagnostics() {
        assert!(diag("", &VarMap::new()).is_empty());
        assert!(diag("### just a name\n", &VarMap::new()).is_empty());
    }

    #[test]
    fn method_completion_at_request_line() {
        let out = comp("GE", 0, 2, &VarMap::new());
        assert!(out.iter().any(|c| c.label == "GET"), "{out:?}");
        assert!(out.iter().all(|c| c.kind == CompletionKind::Method));
    }

    #[test]
    fn header_completion_after_request_line() {
        let content = "GET http://a/\nAcc";
        let out = comp(content, 1, 3, &VarMap::new());
        assert!(out.iter().any(|c| c.label == "Accept"), "{out:?}");
        assert!(out.iter().all(|c| c.kind == CompletionKind::Header));
    }

    #[test]
    fn variable_completion_inside_braces() {
        let content = "GET http://a/\nX-Api: {{ho";
        let out = comp(content, 1, 14, &vars(&[("host", "h"), ("other", "o")]));
        assert!(out.iter().any(|c| c.label == "host"), "{out:?}");
        assert!(!out.iter().any(|c| c.label == "other"));
        assert!(out.iter().all(|c| c.kind == CompletionKind::Variable));
    }

    #[test]
    fn dynamic_variable_completion_inside_braces() {
        let content = "GET http://a/?x={{$time";
        let out = comp(content, 0, 22, &VarMap::new());
        assert!(out.iter().any(|c| c.label == "$timestamp"), "{out:?}");
    }

    #[test]
    fn no_completions_in_body_or_on_separator() {
        let body = "GET http://a/\n\n{\"k\": ";
        assert!(comp(body, 2, 5, &VarMap::new()).is_empty());
        assert!(comp("### ", 0, 4, &VarMap::new()).is_empty());
        assert!(comp("# comm", 0, 6, &VarMap::new()).is_empty());
    }

    #[test]
    fn extraction_source_completion_after_equals() {
        let content = "GET http://a/\n> token = js";
        let out = comp(content, 1, 20, &VarMap::new());
        let labels: Vec<&str> = out.iter().map(|c| c.label.as_str()).collect();
        assert!(labels.contains(&"json."), "got: {labels:?}");
        assert!(!labels.contains(&"body"), "prefix filter must apply");

        let content = "GET http://a/\n> token = ";
        let out = comp(content, 1, 21, &VarMap::new());
        let labels: Vec<&str> = out.iter().map(|c| c.label.as_str()).collect();
        assert!(labels.contains(&"body") && labels.contains(&"header."));
        assert!(labels.contains(&"xpath."));

        // Before `=` the user is typing the variable name: nothing to offer.
        let content = "GET http://a/\n> tok";
        assert!(comp(content, 1, 4, &VarMap::new()).is_empty());
    }

    #[test]
    fn script_set_variables_are_known_to_diagnostics_and_completions() {
        let content =
            "< {%\nrequest.variables.set(\"pet\", \"Bella\");\n%}\nGET http://a/{{pet}}\n";
        assert!(diag(content, &VarMap::new()).is_empty());

        let content = "< {%\nrequest.variables.set(\"pet\", \"Bella\");\n%}\nGET http://a/{{pe";
        let out = comp(content, 3, 17, &VarMap::new());
        assert!(out.iter().any(|item| item.label == "pet"), "{out:?}");

        let content = "GET http://a/\n> {%\nclient.global.set(\"token\", \"t\");\n%}\nGET http://a/{{token}}\n";
        assert!(diag(content, &VarMap::new()).is_empty());
    }

    #[test]
    fn script_bodies_are_opaque_to_variable_diagnostics_and_completions() {
        let content = "GET http://a/\n> {%\nclient.log(\"{{missing}}\");\n%}\n";
        assert!(diag(content, &VarMap::new()).is_empty());
        assert!(comp(content, 2, 5, &VarMap::new()).is_empty());
    }

    #[test]
    fn directive_completion_in_comments() {
        let out = comp("GET http://a/\n# @no-", 1, 7, &VarMap::new());
        let labels: Vec<&str> = out.iter().map(|c| c.label.as_str()).collect();
        assert!(labels.contains(&"@no-redirect"), "{labels:?}");
        assert!(labels.contains(&"@no-log"), "{labels:?}");
        assert!(labels.contains(&"@no-proxy"), "{labels:?}");
        assert!(out.iter().all(|c| c.kind == CompletionKind::Directive));

        let out = comp("GET http://a/\n# @pro", 1, 6, &VarMap::new());
        let labels: Vec<&str> = out.iter().map(|c| c.label.as_str()).collect();
        assert!(labels.contains(&"@proxy"), "{labels:?}");
        let proxy = out.iter().find(|c| c.label == "@proxy").unwrap();
        assert_eq!(proxy.insert_text, "@proxy ");

        let out = comp("GET http://a/\n// @time", 1, 10, &VarMap::new());
        let labels: Vec<&str> = out.iter().map(|c| c.label.as_str()).collect();
        assert!(labels.contains(&"@timeout"), "{labels:?}");
        let timeout = out.iter().find(|c| c.label == "@timeout").unwrap();
        assert_eq!(timeout.insert_text, "@timeout ");

        let out = comp("GET http://a/\n# @conn", 1, 8, &VarMap::new());
        let labels: Vec<&str> = out.iter().map(|c| c.label.as_str()).collect();
        assert!(labels.contains(&"@connection-timeout"), "{labels:?}");

        // A bare comment is not a directive.
        assert!(comp("GET http://a/\n# comment", 1, 9, &VarMap::new()).is_empty());
    }

    #[test]
    fn completions_tolerate_crlf_content() {
        let content = "GET http://a/\r\nAcc";
        let out = comp(content, 1, 3, &VarMap::new());
        assert!(out.iter().any(|c| c.label == "Accept"), "{out:?}");
    }

    #[test]
    fn completions_survive_missing_file_and_bad_utf8_cut() {
        // Cursor beyond the end of the file → empty, no panic.
        assert!(comp("GET http://a/\n", 99, 0, &VarMap::new()).is_empty());
        // Multi-byte char before the cursor must not panic.
        let content = "GET http://a/\nX-Ü: {{";
        let _ = comp(content, 1, 20, &VarMap::new());
    }

    #[test]
    fn diagnostics_report_missing_file_reference() {
        let dir = std::env::temp_dir().join(format!("httpc-analyze-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let http = dir.join("t.http");
        let content = "POST http://a/\n\n< ./no-such-file.txt\n";
        let out = diagnostics(content, &http, &VarMap::new());
        // File-reference failure surfaces as an error marker.
        assert!(
            out.iter().any(|d| d.severity == Severity::Error),
            "expected an error marker, got: {out:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _: PathBuf = http;
    }

    #[test]
    fn unsupported_dynamic_variable_is_worded_as_unsupported() {
        let out = diag("GET http://a/\nX: {{$random.beer.name}}\n", &VarMap::new());
        assert_eq!(out.len(), 1);
        assert!(
            out[0].message.contains("unsupported dynamic variable"),
            "got: {}",
            out[0].message
        );
        // Plain miss keeps the "undefined" wording.
        let out = diag("GET http://a/\nX: {{nope}}\n", &VarMap::new());
        assert!(
            out[0].message.contains("undefined variable"),
            "got: {}",
            out[0].message
        );
    }

    #[test]
    fn faker_paths_produce_no_warning() {
        let content = "GET http://a/\nX: {{$random.name.lastName}}&e={{$random.email}}\n";
        assert!(diag(content, &VarMap::new()).is_empty());
    }

    #[test]
    fn completions_ignore_input_case() {
        // Lowercase input still suggests uppercase method/header.
        let out = comp("ge", 0, 2, &VarMap::new());
        assert!(out.iter().any(|c| c.label == "GET"), "{out:?}");
        let content = "GET http://a/\nacc";
        let out = comp(content, 1, 3, &VarMap::new());
        assert!(out.iter().any(|c| c.label == "Accept"), "{out:?}");
        // Mixed-case partial matches environment variables.
        let content = "GET http://a/\nX: {{HO";
        let out = comp(content, 1, 14, &vars(&[("host", "h")]));
        assert!(out.iter().any(|c| c.label == "host"), "{out:?}");
    }

    #[test]
    fn completion_case_sensitivity_can_be_switched_off() {
        // ignore_case = false: cross-case input matches nothing …
        let out = completions("ge", 0, 2, &VarMap::new(), false);
        assert!(
            !out.iter().any(|c| c.label == "GET"),
            "case-sensitive mode must not match ge→GET: {out:?}"
        );
        // … while exact case still matches.
        let out = completions("GE", 0, 2, &VarMap::new(), false);
        assert!(out.iter().any(|c| c.label == "GET"), "{out:?}");
        // Variables too.
        let content = "GET http://a/\nX: {{HO";
        let out = completions(content, 1, 14, &vars(&[("host", "h")]), false);
        assert!(
            out.is_empty(),
            "cross-case variable must not match: {out:?}"
        );
        let content = "GET http://a/\nX: {{ho";
        let out = completions(content, 1, 14, &vars(&[("host", "h")]), false);
        assert!(out.iter().any(|c| c.label == "host"), "{out:?}");
    }

    #[test]
    fn faker_paths_are_offered_as_completions() {
        let content = "GET http://a/\nX: {{$random.name.";
        let out = comp(content, 1, 26, &VarMap::new());
        let labels: Vec<&str> = out.iter().map(|c| c.label.as_str()).collect();
        assert!(
            labels.contains(&"$random.name.lastName"),
            "faker labels missing, got: {labels:?}"
        );
        // Case-insensitive too.
        let content = "GET http://a/\nX: {{$RANDOM.NAME.LAST";
        let out = comp(content, 1, 32, &VarMap::new());
        assert!(
            out.iter().any(|c| c.label == "$random.name.lastName"),
            "case-insensitive faker match failed"
        );
    }
}
