//! Editor support: request lists, diagnostics, completions, copy
//! resolution, and navigation.

use std::path::{Path, PathBuf};

use httpc_core::facade::editor::{self as core_editor, CompletionItem, Diagnostic};
use httpc_core::parser;

use crate::context_cache::ContextCache;
use crate::output_paths;
use crate::path_policy::PathPolicy;
use crate::settings::SettingsStore;

use super::file_io::{RequestSummary, summarize};
use super::ipc::{IpcError, context_warning, ensure_allowed, file_access_for, validated_roots};

/// Re-parse the editor buffer to refresh the request list. Returns an
/// error when the buffer does not parse; the frontend keeps the last
/// good list in that case.
#[tauri::command]
pub async fn list_requests(
    path: String,
    content: String,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<RequestSummary>, IpcError> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    tokio::task::spawn_blocking(move || {
        let file = parser::parse_str(&content, Path::new(&path))?;
        Ok(summarize(&file))
    })
    .await?
}

/// Requests of a `.http` file **on disk** — powers `runRequest("…")`
/// name completions inside interceptor scripts, where the target file
/// is usually not open in a tab (no buffer to re-parse).
#[tauri::command]
pub async fn requests_in_file(
    path: String,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<RequestSummary>, IpcError> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    tokio::task::spawn_blocking(move || {
        let file = parser::parse_file(Path::new(&path))?;
        Ok(summarize(&file))
    })
    .await?
}

/// Diagnostics for the editor buffer (0-based positions).
#[tauri::command]
pub async fn diagnostics(
    path: String,
    content: String,
    environment: Option<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
    cache: tauri::State<'_, ContextCache>,
) -> Result<Vec<Diagnostic>, IpcError> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    let cache = cache.inner().clone();
    let items = tokio::task::spawn_blocking(move || {
        let vars = cache.vars(Path::new(&path), environment.as_deref());
        core_editor::diagnostics(&content, Path::new(&path), &vars)
    })
    .await?;
    Ok(items)
}

/// Completions for the cursor. `line`/`column` are 0-based (the
/// frontend subtracts 1 from Monaco's 1-based position). Prefix
/// case-sensitivity comes from the `completion_ignore_case` setting.
// Tauri exposes every parameter as an IPC field; bundling them into a
// struct would change the frontend payload shape.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn completions(
    path: String,
    content: String,
    line: usize,
    column: usize,
    environment: Option<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
    cache: tauri::State<'_, ContextCache>,
) -> Result<Vec<CompletionItem>, IpcError> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    let ignore_case = settings.snapshot().completion_ignore_case;
    let cache = cache.inner().clone();
    let items = tokio::task::spawn_blocking(move || {
        let vars = cache.vars(Path::new(&path), environment.as_deref());
        core_editor::completions(&content, line, column, &vars, ignore_case)
    })
    .await?;
    Ok(items)
}

/// Payload returned by [`resolve_request`]: the request whose request
/// line is exactly `line`, resolved the way a real run would resolve it
/// (environment file vars + session values + directory header rules), or
/// kept raw with `{{placeholders}}` verbatim when substitution could not
/// complete.
#[derive(Debug, serde::Serialize)]
pub struct ResolvedRequest {
    /// `None` is defensive — the frontend only opens the intention menu
    /// when the cursor sits on a known request line.
    pub request: Option<parser::HttpRequest>,
    /// `false` when variable substitution failed: `request` is the raw
    /// parsed request. An undefined variable mid-edit is expected, not
    /// an error — IDEA copies the placeholders verbatim.
    pub resolved: bool,
    /// Non-fatal degradation (unreadable/ambiguous environment, header
    /// rule failure): the copy still proceeds; the frontend surfaces a
    /// warning after it succeeds.
    pub warning: Option<String>,
}

/// Resolve the request whose request line is exactly `line` (1-based)
/// for the Alt+Enter intention menu's "convert to cURL" action.
///
/// The editor buffer is parsed in-memory (unsaved edits visible);
/// environment files, session values and directory header rules load
/// from disk — the same sources `diagnostics` reads. Resolution order
/// mirrors the run path in `httpc_core::facade::run`: substitute variables,
/// then apply header rules against the resolved method/URL. Interceptor
/// hooks are skipped — no network call happens here.
#[tauri::command]
pub async fn resolve_request(
    path: String,
    content: String,
    line: usize,
    environment: Option<String>,
    roots: Vec<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<ResolvedRequest, IpcError> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    let roots = validated_roots(&roots, &settings, &policy)?;
    resolve_request_inner(path, content, line, environment, roots).await
}

/// Validation-free core of [`resolve_request`] (unit tests call this).
async fn resolve_request_inner(
    path: String,
    content: String,
    line: usize,
    environment: Option<String>,
    roots: Vec<PathBuf>,
) -> Result<ResolvedRequest, IpcError> {
    tokio::task::spawn_blocking(move || -> Result<ResolvedRequest, IpcError> {
        let file_path = PathBuf::from(&path);
        let file_access = file_access_for(&file_path, &roots);
        // The one failure with nothing to copy: the buffer does not
        // parse (the menu may have been built from the last good
        // request list before the edit that broke it).
        let file = parser::parse_str_with(&content, &file_path, Some(&file_access))?;
        let raw = file
            .requests
            .iter()
            .find(|request| request.line == line)
            .ok_or_else(|| {
                IpcError::new("request_not_found", format!("no request on line {line}"))
            })?
            .clone();

        // A broken environment file or header rules must not block the
        // copy: degrade to no variables / raw placeholders plus a
        // warning. Shared with every other resolution call site.
        let outcome =
            httpc_core::facade::editor::resolve_soft(&raw, &file_path, environment.as_deref());
        Ok(ResolvedRequest {
            request: Some(outcome.request),
            resolved: outcome.resolved,
            warning: outcome.warning.map(context_warning),
        })
    })
    .await?
}

/// Payload returned by [`preview_inherited_headers`]: the headers
/// directory rules contribute to each request block, with the line after
/// which the editor renders them.
#[derive(Debug, serde::Serialize)]
pub struct InheritedHeadersPreviewDto {
    pub blocks: Vec<httpc_core::facade::editor::InheritedHeadersBlock>,
    /// Non-fatal `.headers.*` load failure; `blocks` is empty then.
    pub warning: Option<String>,
}

/// Preview the headers `.headers.*` rules would add to every request
/// block in the editor buffer. Values keep their templates unless an
/// environment is selected, in which case known variables are displayed
/// resolved. Never sends a request.
#[tauri::command]
pub async fn preview_inherited_headers(
    path: String,
    content: String,
    environment: Option<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
    cache: tauri::State<'_, ContextCache>,
) -> Result<InheritedHeadersPreviewDto, IpcError> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    let cache = cache.inner().clone();
    preview_inherited_headers_inner(path, content, environment, cache).await
}

/// Validation-free core of [`preview_inherited_headers`] (unit tests call this).
async fn preview_inherited_headers_inner(
    path: String,
    content: String,
    environment: Option<String>,
    cache: ContextCache,
) -> Result<InheritedHeadersPreviewDto, IpcError> {
    tokio::task::spawn_blocking(move || -> Result<InheritedHeadersPreviewDto, IpcError> {
        let file_path = PathBuf::from(&path);
        let vars = cache.vars(&file_path, environment.as_deref());
        // Templates stay raw until the user picks a "Run with" environment.
        let display_vars = environment.is_some().then_some(vars.as_ref());
        let preview = httpc_core::facade::editor::preview_inherited_headers(
            &content,
            &file_path,
            &vars,
            display_vars,
        )?;
        Ok(InheritedHeadersPreviewDto {
            blocks: preview.blocks,
            warning: preview.warning.map(context_warning),
        })
    })
    .await?
}

/// Where a Ctrl+click on `{{name}}` should navigate: the defining file
/// plus a 0-based cursor position (UTF-16 columns, Monaco-style).
#[derive(serde::Serialize)]
pub struct VariableDefinition {
    pub file: String,
    pub line: usize,
    pub column: usize,
}

/// Resolve the definition of `{{name}}` for the buffer at `path`:
/// in-file `> name =` rule, then an environment file key, then the
/// session file. `null` for dynamic (`$…`) or unknown names.
#[tauri::command]
pub async fn jump_variable(
    path: String,
    content: String,
    name: String,
    environment: Option<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Option<VariableDefinition>, IpcError> {
    if ensure_allowed(&path, "read", &settings, &policy).is_err() {
        return Ok(None);
    }
    let target = tokio::task::spawn_blocking(move || {
        httpc_core::facade::editor::variable_definition(
            Path::new(&path),
            &content,
            &name,
            environment.as_deref(),
        )
    })
    .await
    .ok()
    .flatten();
    Ok(target.map(|target| VariableDefinition {
        file: target.file.to_string_lossy().into_owned(),
        line: target.line,
        column: target.column,
    }))
}

/// One visible environment that defines `{{name}}`, plus its jump target.
#[derive(serde::Serialize)]
pub struct VariableEnvironment {
    pub environment: String,
    pub file: String,
    pub line: usize,
    pub column: usize,
}

/// Every visible environment that defines `{{name}}` for the file at
/// `path`. Header-rule files have no active environment, so their
/// Ctrl+Click menu lets the user pick one. Empty for dynamic/unknown
/// names or a denied path (navigation is best-effort).
#[tauri::command]
pub async fn variable_environments(
    path: String,
    name: String,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Vec<VariableEnvironment>, IpcError> {
    if ensure_allowed(&path, "read", &settings, &policy).is_err() {
        return Ok(Vec::new());
    }
    let rows = tokio::task::spawn_blocking(move || {
        core_editor::environment_definitions(Path::new(&path), &name)
    })
    .await
    .unwrap_or_default();
    // Environment discovery walks above the workspace root; never offer
    // a definition in a file the editor could not open.
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let file = row.file.to_string_lossy().into_owned();
            ensure_allowed(&file, "read", &settings, &policy).ok()?;
            Some(VariableEnvironment {
                environment: row.environment,
                file,
                line: row.line,
                column: row.column,
            })
        })
        .collect())
}

/// Resolve a file reference (`< ./body.json`, `>> out.json`,
/// `<> 2026-….json`) for Ctrl+Click. `.http`-relative resolution is
/// unchanged. For response references (`response_ref`), a bare
/// filename is first searched in the configured output directories —
/// the activation-time index cache is only a fast path and may be
/// cold after a run or an edit.
// Tauri exposes every parameter as an IPC field; bundling them into a
// struct would change the frontend payload shape.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn jump_file_reference(
    path: String,
    reference: String,
    environment: Option<String>,
    roots: Vec<String>,
    response_ref: bool,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
    cache: tauri::State<'_, ContextCache>,
) -> Result<Option<String>, IpcError> {
    if ensure_allowed(&path, "read", &settings, &policy).is_err() {
        return Ok(None);
    }
    // A forged root list must not make the output-directory lookup search
    // outside the workspace; navigation is best-effort, so return `None`.
    let Ok(roots) = validated_roots(&roots, &settings, &policy) else {
        return Ok(None);
    };
    let output = settings.snapshot().response_output.clone();
    let cache = cache.inner().clone();
    let found = tokio::task::spawn_blocking(move || {
        let http_path = Path::new(&path);
        let vars = cache.vars(http_path, environment.as_deref());
        if response_ref {
            let expanded = httpc_core::facade::editor::substitute(&reference, &vars)
                .unwrap_or_else(|_| reference.clone());
            let name = expanded.trim();
            if output_paths::is_bare_filename(name) {
                let dirs = output_paths::configured_dirs(&output, http_path, &roots);
                if let Some(found) = output_paths::find_output_file(name, &dirs) {
                    return Some(found.to_string_lossy().into_owned());
                }
            }
        }
        httpc_core::facade::editor::resolve_file_reference(http_path, &reference, &vars)
            .map(|file| file.to_string_lossy().into_owned())
    })
    .await
    .ok()
    .flatten();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::test_support::temp_workspace;
    use httpc_core::facade::run::SHARED_ENV_FILE;
    use std::fs;

    #[tokio::test]
    async fn resolve_request_substitutes_environment_variables() {
        let root = temp_workspace("resolve-env");
        fs::write(
            root.join(SHARED_ENV_FILE),
            r#"{"dev": {"host": "example.com", "token": "t1"}}"#,
        )
        .unwrap();
        let content =
            "### a\nGET https://{{host}}/api\nX-Token: {{token}}\n\n{\"k\":\"{{token}}\"}\n";
        let http = root.join("req.http");
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            2, // request line (`### a` is line 1)
            Some("dev".to_string()),
            Vec::new(),
        )
        .await
        .expect("resolve succeeds");
        let request = outcome.request.expect("request present");
        assert!(outcome.resolved);
        assert_eq!(request.url, "https://example.com/api");
        assert_eq!(
            request.headers,
            vec![("X-Token".to_string(), "t1".to_string())]
        );
        assert_eq!(request.body.as_deref(), Some("{\"k\":\"t1\"}"));
        assert!(outcome.warning.is_none());

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_keeps_placeholders_for_undefined_variables() {
        let root = temp_workspace("resolve-undefined");
        let http = root.join("req.http");
        let content = "GET https://{{host}}/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect("resolve succeeds");
        let request = outcome.request.expect("request present");
        assert!(!outcome.resolved, "substitution failed → raw request");
        assert_eq!(request.url, "https://{{host}}/api");
        assert!(
            outcome.warning.is_none(),
            "an undefined variable mid-edit is expected, not a warning"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_rejects_body_refs_outside_the_roots() {
        let root = temp_workspace("resolve-policy-root");
        let outside = temp_workspace("resolve-policy-outside");
        let secret = outside.join("secret.txt");
        fs::write(&secret, "top-secret").unwrap();
        let content = format!("POST http://a/\n\n< {}\n", secret.display());
        let http = root.join("req.http");
        fs::write(&http, &content).unwrap();

        let error = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content,
            3,
            None,
            vec![root.clone()],
        )
        .await
        .expect_err("an outside body reference is rejected");
        assert!(
            error.message.contains("outside the workspace"),
            "clear policy error: {error}"
        );

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[tokio::test]
    async fn resolve_request_applies_directory_header_rules() {
        let root = temp_workspace("resolve-rules");
        fs::write(
            root.join(".headers.json"),
            r#"{"headers": {"X-From-Rules": "fill"}, "rules": [{"url": "api", "override": true, "headers": {"X-Override": "yes"}}]}"#,
        )
        .unwrap();
        let http = root.join("req.http");
        let content = "### a\nGET http://localhost/api\nX-Override: mine\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            2,
            None,
            Vec::new(),
        )
        .await
        .expect("resolve succeeds");
        let request = outcome.request.expect("request present");
        assert!(outcome.resolved);
        // Top-level headers fill gaps the request leaves open.
        assert!(
            request
                .headers
                .iter()
                .any(|(name, value)| name == "X-From-Rules" && value == "fill")
        );
        // `override: true` replaces the request's own same-named header.
        let overridden: Vec<&str> = request
            .headers
            .iter()
            .filter(|(name, _)| name == "X-Override")
            .map(|(_, value)| value.as_str())
            .collect();
        assert_eq!(overridden, vec!["yes"]);

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_matches_only_the_request_line() {
        let root = temp_workspace("resolve-line");
        let http = root.join("req.http");
        // 1 `### a` · 2 request · 3 blank · 4 body · 5 blank ·
        // 6 `### b` · 7 request
        let content = "### a\nGET http://one/\n\nbody line\n\n### b\nGET http://two/\n";
        fs::write(&http, content).unwrap();
        let path = http.to_string_lossy().into_owned();

        let second = resolve_request_inner(path.clone(), content.to_string(), 7, None, Vec::new())
            .await
            .expect("request 2's line resolves to request 2");
        assert_eq!(second.request.expect("present").url, "http://two/");

        let body_err =
            resolve_request_inner(path.clone(), content.to_string(), 4, None, Vec::new())
                .await
                .expect_err("a body line is not a request line — no walk-back");
        assert!(
            body_err.message.contains("no request on line 4"),
            "{body_err}"
        );

        let separator_err = resolve_request_inner(path, content.to_string(), 6, None, Vec::new())
            .await
            .expect_err("a separator line is not a request line");
        assert!(
            separator_err.message.contains("no request on line 6"),
            "{separator_err}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_reports_unparsable_buffer() {
        let root = temp_workspace("resolve-parse");
        let http = root.join("req.http");
        fs::write(&http, "GET http://ok/\n").unwrap();
        let path = http.to_string_lossy().into_owned();

        // A buffer without any request has nothing to resolve.
        let empty = resolve_request_inner(
            path.clone(),
            "# just a comment\n".to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect_err("no request → nothing to copy");
        assert!(!empty.message.is_empty(), "{empty}");

        // Mid-edit: a header line still missing its colon fails the parse
        // even though the request line itself is intact. The frontend keeps
        // the last good request list, so the menu can still be open here.
        let broken = resolve_request_inner(
            path,
            "GET http://ok/\nX-Token\n".to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect_err("malformed header → nothing to copy");
        assert!(
            broken.message.contains("X-Token"),
            "names the offending line: {broken}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_degrades_when_environment_is_ambiguous() {
        let root = temp_workspace("resolve-ambiguous");
        fs::write(
            root.join(SHARED_ENV_FILE),
            r#"{"dev": {"host": "dev.example.com"}, "prod": {"host": "prod.example.com"}}"#,
        )
        .unwrap();
        let http = root.join("req.http");
        let content = "GET https://{{host}}/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect("the copy still proceeds");
        assert!(!outcome.resolved, "no environment → placeholders kept");
        assert!(outcome.request.expect("present").url.contains("{{host}}"));
        let warning = outcome.warning.expect("ambiguity is surfaced as a warning");
        assert!(
            warning.contains("dev") && warning.contains("prod"),
            "names the environments: {warning}"
        );
        // The core error's Display names the CLI flag `--env`; the GUI
        // has no such flag, so the warning must point at the selector.
        assert!(
            !warning.contains("--env"),
            "GUI warning must not mention the CLI flag: {warning}"
        );
        assert!(
            warning.contains("Run with"),
            "points at the environment selector: {warning}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_warns_on_malformed_header_rules() {
        let root = temp_workspace("resolve-bad-rules");
        fs::write(root.join(".headers.json"), "{not json").unwrap();
        let http = root.join("req.http");
        let content = "GET http://localhost/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect("the copy still proceeds");
        let request = outcome.request.expect("request present");
        assert_eq!(request.url, "http://localhost/api");
        assert!(outcome.resolved);
        let warning = outcome.warning.expect("rule load failure is surfaced");
        assert!(
            warning.contains("invalid headers file") && warning.contains(".headers.json"),
            "names the offending file: {warning}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_warns_when_a_rule_header_cannot_be_substituted() {
        let root = temp_workspace("resolve-rule-vars");
        fs::write(
            root.join(".headers.json"),
            r#"{"headers": {"X-Rule": "{{missing}}"}}"#,
        )
        .unwrap();
        let http = root.join("req.http");
        let content = "GET http://localhost/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect("the copy still proceeds");
        let request = outcome.request.expect("request present");
        // The rule failed to apply, so the request keeps its own headers.
        assert!(request.headers.is_empty());
        assert!(outcome.resolved);
        let warning = outcome.warning.expect("rule apply failure is surfaced");
        assert!(
            warning.contains("undefined variable") && warning.contains("missing"),
            "names the undefined variable: {warning}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_warns_on_unknown_environment() {
        let root = temp_workspace("resolve-unknown-env");
        fs::write(
            root.join(SHARED_ENV_FILE),
            r#"{"dev": {"host": "example.com"}}"#,
        )
        .unwrap();
        let http = root.join("req.http");
        let content = "GET https://{{host}}/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            Some("nope".to_string()),
            Vec::new(),
        )
        .await
        .expect("the copy still proceeds");
        let request = outcome.request.expect("request present");
        assert!(!outcome.resolved, "no variables → placeholders kept");
        assert!(request.url.contains("{{host}}"));
        let warning = outcome.warning.expect("unknown environment is surfaced");
        assert!(
            warning.contains("environment not found") && warning.contains("nope"),
            "names the missing environment: {warning}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_warns_on_corrupt_environment_file() {
        let root = temp_workspace("resolve-corrupt-env");
        fs::write(root.join(SHARED_ENV_FILE), "{broken").unwrap();
        let http = root.join("req.http");
        let content = "GET https://{{host}}/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect("the copy still proceeds");
        let request = outcome.request.expect("request present");
        assert!(!outcome.resolved, "no variables → placeholders kept");
        assert!(request.url.contains("{{host}}"));
        let warning = outcome.warning.expect("env parse failure is surfaced");
        assert!(
            warning.contains("invalid environment file"),
            "names the failure: {warning}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_keeps_the_environment_warning_when_rules_also_fail() {
        let root = temp_workspace("resolve-warning-order");
        fs::write(
            root.join(SHARED_ENV_FILE),
            r#"{"dev": {"host": "dev.example.com"}, "prod": {"host": "prod.example.com"}}"#,
        )
        .unwrap();
        fs::write(root.join(".headers.json"), "{not json").unwrap();
        let http = root.join("req.http");
        let content = "GET https://{{host}}/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            None,
            Vec::new(),
        )
        .await
        .expect("the copy still proceeds");
        let warning = outcome.warning.expect("the env failure is surfaced first");
        assert!(
            warning.contains("Run with"),
            "the environment warning wins: {warning}"
        );
        assert!(
            !warning.contains("invalid headers file"),
            "the later rule warning must not replace it: {warning}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn resolve_request_prefers_session_values_over_environment() {
        let root = temp_workspace("resolve-session");
        fs::write(
            root.join(SHARED_ENV_FILE),
            r#"{"dev": {"host": "env.example.com"}}"#,
        )
        .unwrap();
        fs::write(
            root.join(httpc_core::facade::run::SESSION_FILE),
            r#"{"dev": {"host": "session.example.com"}}"#,
        )
        .unwrap();
        let http = root.join("req.http");
        let content = "GET https://{{host}}/api\n";
        fs::write(&http, content).unwrap();

        let outcome = resolve_request_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            1,
            Some("dev".to_string()),
            Vec::new(),
        )
        .await
        .expect("resolve succeeds");
        let request = outcome.request.expect("request present");
        assert!(outcome.resolved);
        assert!(outcome.warning.is_none());
        assert_eq!(request.url, "https://session.example.com/api");

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn preview_inherited_headers_lists_blocks_with_anchors_and_resolved_values() {
        let root = temp_workspace("preview-headers");
        fs::write(
            root.join(SHARED_ENV_FILE),
            r#"{"dev": {"base": "http://h", "token": "t1"}}"#,
        )
        .unwrap();
        fs::write(
            root.join(".headers.yml"),
            "headers:\n  X-Client: httpc\n  X-Token: 'Bearer {{token}}'\n  X-Id: '{{$uuid}}'\nrules:\n  - method: POST\n    url: '/api/'\n    override: true\n    headers:\n      Authorization: 'Bearer {{token}}'\n",
        )
        .unwrap();
        let http = root.join("req.http");
        let content = "### a\n\
                       POST {{base}}/api/\n\
                       X-Own: mine\n\
                       Authorization: Bearer mine\n\
                       \n\
                       body\n\
                       \n\
                       ### b\n\
                       GET http://other/\n";
        fs::write(&http, content).unwrap();

        let preview = preview_inherited_headers_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            Some("dev".to_string()),
            ContextCache::default(),
        )
        .await
        .expect("preview succeeds");

        assert!(preview.warning.is_none());
        assert_eq!(preview.blocks.len(), 2);
        let first = &preview.blocks[0];
        assert_eq!(first.line, 2);
        assert_eq!(first.header_end_line, 4);
        let pairs: Vec<_> = first
            .headers
            .iter()
            .map(|header| (header.name.as_str(), header.value.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("X-Client", "httpc"),
                ("X-Token", "Bearer t1"),
                ("X-Id", "{{$uuid}}"),
                ("Authorization", "Bearer t1"),
            ]
        );
        let override_header = &first.headers[3];
        assert!(override_header.force_override, "override entry is marked");
        // Jump targets carry the winning rule file and raw value position.
        assert!(
            first.headers[0].file.ends_with(".headers.yml"),
            "file: {}",
            first.headers[0].file
        );
        assert_eq!(first.headers[0].line, Some(1));
        assert_eq!(first.headers[0].column, Some(12));
        assert_eq!(override_header.line, Some(9));
        assert_eq!(override_header.column, Some(21));

        let second = &preview.blocks[1];
        assert_eq!(second.line, 9);
        assert_eq!(second.header_end_line, 9);
        assert_eq!(second.headers.len(), 3);

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn preview_inherited_headers_keeps_templates_without_environment() {
        let root = temp_workspace("preview-headers-raw");
        fs::write(root.join(SHARED_ENV_FILE), r#"{"dev": {"token": "t1"}}"#).unwrap();
        fs::write(
            root.join(".headers.yml"),
            "headers:\n  X-Token: 'Bearer {{token}}'\n",
        )
        .unwrap();
        let http = root.join("req.http");
        let content = "GET http://h/\n";
        fs::write(&http, content).unwrap();

        let preview = preview_inherited_headers_inner(
            http.to_string_lossy().into_owned(),
            content.to_string(),
            None,
            ContextCache::default(),
        )
        .await
        .expect("preview succeeds");
        assert_eq!(preview.blocks[0].headers[0].value, "Bearer {{token}}");

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn preview_inherited_headers_warns_on_broken_rules_and_rejects_bad_buffers() {
        let root = temp_workspace("preview-headers-broken");
        fs::write(root.join(".headers.json"), "{not json").unwrap();
        let http = root.join("req.http");
        let content = "GET http://h/\n";
        fs::write(&http, content).unwrap();
        let path = http.to_string_lossy().into_owned();

        let preview = preview_inherited_headers_inner(
            path.clone(),
            content.to_string(),
            None,
            ContextCache::default(),
        )
        .await
        .expect("a broken rule file degrades to a warning");
        assert!(preview.blocks.is_empty());
        assert!(
            preview
                .warning
                .as_deref()
                .is_some_and(|warning| warning.contains(".headers.json")),
            "warning names the file: {:?}",
            preview.warning
        );

        let error = preview_inherited_headers_inner(
            path,
            "### only a separator\n".to_string(),
            None,
            ContextCache::default(),
        )
        .await
        .expect_err("an unparsable buffer is an error");
        assert_eq!(error.code, "no_requests");

        let _ = fs::remove_dir_all(&root);
    }
}
