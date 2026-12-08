//! One request-resolution pipeline shared by every runner: normal
//! runs, script previews, nested `runRequest` calls, and the GUI
//! editor's copy actions.
//!
//! Order is part of the contract: `{{variables}}` are substituted
//! first, then directory header rules match the final method/URL and
//! resolve their values against the same variable map. Interceptor
//! hooks are not part of resolution — they run after it.

use std::path::Path;
use std::sync::Arc;

use crate::error::{HttpcError, Result};
use crate::header_rules::{self, HeaderRules, InheritedHeader};
use crate::parser::{self, HttpRequest};
use crate::vars::{self, VarMap};

/// Variables and compiled rules an editor or preview needs for one
/// `.http` file.
#[derive(Debug)]
pub struct Resolution {
    /// Selected environment, if any.
    pub environment: Option<String>,
    /// Environment < session < `$historyFolder`.
    pub vars: VarMap,
    /// Directory header rules (nearest directory wins).
    pub headers: HeaderRules,
}

/// Load [`Resolution`] for `http_path`: the same variables as
/// [`context_vars`](crate::context_vars) plus the directory header
/// rules.
pub fn load_resolution(http_path: &Path, env_name: Option<&str>) -> Result<Resolution> {
    let (environment, vars) = crate::chain::context_vars(http_path, env_name)?;
    Ok(Resolution {
        environment,
        vars,
        headers: header_rules::load_without_positions(http_path)?,
    })
}

/// Resolve one request: substitute `{{variables}}`, then apply the
/// directory header rules against the resolved method and URL.
pub fn resolve_request(
    request: &HttpRequest,
    vars: &VarMap,
    rules: &HeaderRules,
) -> Result<HttpRequest> {
    let resolved = vars::substitute_request(request, vars)?;
    rules.apply(resolved, vars)
}

/// Outcome of the editor's degraded resolution.
#[derive(Debug)]
pub struct SoftResolution {
    /// The resolved request, or the raw one with placeholders intact.
    pub request: HttpRequest,
    /// `false` when substitution failed and `request` is the raw input.
    pub resolved: bool,
    /// First non-fatal degradation: an unreadable environment or a
    /// header-rule load/apply failure. The copy still proceeds.
    pub warning: Option<HttpcError>,
}

/// Editor-facing resolution that degrades instead of failing: an
/// undefined variable mid-edit is expected, so a substitution failure
/// keeps the raw request verbatim (IDEA copies the placeholders too).
/// Environment and header-rule failures become warnings.
pub fn resolve_soft(
    request: &HttpRequest,
    http_path: &Path,
    env_name: Option<&str>,
) -> SoftResolution {
    let rules = header_rules::load_without_positions(http_path).map(Arc::new);
    resolve_soft_with(request, http_path, env_name, rules)
}

/// [`resolve_soft`] with pre-loaded rules, so the GUI can reuse its
/// validated cache. The rules result is consumed only after substitution,
/// keeping the warning precedence (environment first, rules second)
/// unchanged.
pub fn resolve_soft_with(
    request: &HttpRequest,
    http_path: &Path,
    env_name: Option<&str>,
    rules: Result<Arc<HeaderRules>>,
) -> SoftResolution {
    let (vars, mut warning) = match crate::chain::context_vars(http_path, env_name) {
        Ok((_, vars)) => (vars, None),
        Err(error) => (VarMap::new(), Some(error)),
    };
    let (mut resolved, substituted) = match vars::substitute_request_for_editor(request, &vars) {
        Ok(resolved) => (resolved, true),
        Err(_) => (request.clone(), false),
    };
    // Header rules still apply to the raw request: the copy shows the
    // headers a run would inject once the placeholders are fixed.
    match rules {
        Ok(rules) => match rules.apply(resolved.clone(), &vars) {
            Ok(applied) => resolved = applied,
            Err(error) => warning = warning.or(Some(error)),
        },
        Err(error) => warning = warning.or(Some(error)),
    }
    SoftResolution {
        request: resolved,
        resolved: substituted,
        warning,
    }
}

/// One request block with the headers directory rules contribute to it.
#[derive(Debug, serde::Serialize)]
pub struct InheritedHeadersBlock {
    /// 1-based request line.
    pub line: usize,
    /// 1-based line after which the editor places the preview: the last
    /// explicit header line, or the request line when there are none.
    pub header_end_line: usize,
    pub headers: Vec<InheritedHeader>,
}

/// Editor preview of directory header rules for one `.http` buffer.
#[derive(Debug)]
pub struct InheritedHeadersPreview {
    /// Blocks with at least one contributed header, in file order.
    pub blocks: Vec<InheritedHeadersBlock>,
    /// Non-fatal rule-load failure; the preview is empty in that case.
    pub warning: Option<HttpcError>,
}

/// Compute the inherited-header preview for every request block.
///
/// Parses the in-memory buffer (unsaved edits visible) without expanding
/// body `< file` references, then matches the directory rules against each
/// request's resolved URL. `display_vars` controls only what is shown:
/// `Some` when the editor has a selected environment (known variables are
/// substituted), `None` keeps the raw `.headers.*` templates.
pub fn preview_inherited_headers(
    content: &str,
    http_path: &Path,
    vars: &VarMap,
    display_vars: Option<&VarMap>,
) -> Result<InheritedHeadersPreview> {
    let rules = header_rules::load(http_path).map(Arc::new);
    preview_inherited_headers_with(content, http_path, vars, display_vars, rules)
}

/// [`preview_inherited_headers`] with pre-loaded rules, so the GUI can
/// reuse its validated cache. The buffer is parsed first: a parse error
/// still wins over a rules-load warning, exactly like the uncached path.
pub fn preview_inherited_headers_with(
    content: &str,
    http_path: &Path,
    vars: &VarMap,
    display_vars: Option<&VarMap>,
    rules: Result<Arc<HeaderRules>>,
) -> Result<InheritedHeadersPreview> {
    let blocks = parser::parse_str_blocks(content, http_path)?;
    let rules = match rules {
        Ok(rules) => rules,
        Err(error) => {
            return Ok(InheritedHeadersPreview {
                blocks: Vec::new(),
                warning: Some(error),
            });
        }
    };

    let mut preview = Vec::new();
    for block in blocks {
        // Matching reads method, URL, and declared header names. Resolve the
        // whole request when every placeholder is known; otherwise resolve
        // the URL alone so an undefined body/header variable mid-edit cannot
        // hide a rule that the final URL already matches.
        let mut request = block.request;
        match vars::substitute_request_for_editor(&request, vars) {
            Ok(resolved) => request = resolved,
            Err(_) => {
                if let Ok(url) = vars::substitute(&request.url, vars) {
                    request.url = url;
                }
            }
        }
        let headers = rules.preview(&request, display_vars);
        if !headers.is_empty() {
            preview.push(InheritedHeadersBlock {
                line: request.line,
                header_end_line: block.header_end_line,
                headers,
            });
        }
    }
    Ok(InheritedHeadersPreview {
        blocks: preview,
        warning: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::HttpRequest;
    use crate::test_support::TempDir;

    fn request(url: &str) -> HttpRequest {
        HttpRequest {
            name: None,
            method: "GET".into(),
            url: url.into(),
            headers: Vec::new(),
            body: None,
            line: 1,
            flags: Default::default(),
            save_targets: Vec::new(),
            extract: Vec::new(),
            version: None,
            timeout: None,
            connection_timeout: None,
            proxy: None,
            pre_scripts: Vec::new(),
            response_scripts: Vec::new(),
        }
    }

    #[test]
    fn rules_match_and_substitute_after_variable_substitution() {
        let dir = TempDir::new("order");
        std::fs::write(
            dir.join(".headers.yml"),
            "rules:\n  - url: '/api/'\n    headers:\n      X-Token: '{{token}}'\n",
        )
        .unwrap();
        let http = dir.join("a.http");
        let rules = header_rules::load(&http).unwrap();
        let vars = VarMap::from([("token".to_string(), "t-1".to_string())]);

        let resolved = resolve_request(&request("http://h/api/"), &vars, &rules).unwrap();
        assert_eq!(
            resolved
                .headers
                .iter()
                .find(|(name, _)| name == "X-Token")
                .map(|(_, value)| value.as_str()),
            Some("t-1")
        );
        // The rule did not match before substitution made the URL match.
        let other = resolve_request(&request("http://h/other/"), &vars, &rules).unwrap();
        assert!(other.headers.iter().all(|(name, _)| name != "X-Token"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn soft_resolution_drops_handler_scripts_but_keeps_the_request() {
        let dir = TempDir::new("soft-scripts");
        let http = dir.join("a.http");
        let mut req = request("http://h/");
        req.pre_scripts.push(crate::parser::ScriptSource::Inline {
            source: "client.log(1);".into(),
            line: 1,
        });
        req.response_scripts
            .push(crate::parser::ScriptSource::Inline {
                source: "client.log(2);".into(),
                line: 2,
            });

        let outcome = resolve_soft(&req, &http, None);
        assert!(
            outcome.request.pre_scripts.is_empty() && outcome.request.response_scripts.is_empty(),
            "copy resolution never reads handler scripts"
        );
        assert_eq!(outcome.request.url, "http://h/");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn soft_resolution_keeps_placeholders_when_a_variable_is_missing() {
        let dir = TempDir::new("soft-missing");
        let http = dir.join("a.http");
        let outcome = resolve_soft(&request("http://h/{{missing}}"), &http, None);
        assert!(!outcome.resolved);
        assert_eq!(outcome.request.url, "http://h/{{missing}}");
        assert!(
            outcome.warning.is_none(),
            "no environment file is not a warning"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn soft_resolution_reports_a_broken_header_file_as_a_warning() {
        let dir = TempDir::new("soft-rules");
        std::fs::write(dir.join(".headers.json"), "{not json").unwrap();
        let http = dir.join("a.http");

        let outcome = resolve_soft(&request("http://h/"), &http, None);
        assert!(outcome.resolved);
        let warning = outcome.warning.expect("rule failure is surfaced");
        assert!(
            warning.to_string().contains("invalid headers file")
                && warning.to_string().contains(".headers.json"),
            "names the offending file: {warning}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_resolution_reads_environment_and_rules() {
        let dir = TempDir::new("load");
        std::fs::write(
            dir.join("http-client.env.json"),
            r#"{"dev":{"base":"http://dev"}}"#,
        )
        .unwrap();
        std::fs::write(dir.join(".headers.yml"), "headers:\n  X-Env: dev\n").unwrap();
        let http = dir.join("a.http");

        let resolution = load_resolution(&http, None).unwrap();
        assert_eq!(resolution.environment.as_deref(), Some("dev"));
        assert_eq!(
            resolution.vars.get("base").map(String::as_str),
            Some("http://dev")
        );
        let applied = resolve_request(
            &request("{{base}}/x"),
            &resolution.vars,
            &resolution.headers,
        )
        .unwrap();
        assert_eq!(applied.url, "http://dev/x");
        assert_eq!(
            applied
                .headers
                .iter()
                .find(|(name, _)| name == "X-Env")
                .map(|(_, value)| value.as_str()),
            Some("dev")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preview_uses_resolved_url_and_reports_anchor_lines() {
        let dir = TempDir::new("preview");
        std::fs::write(
            dir.join(".headers.yml"),
            "rules:\n  - url: '^https://api\\.example\\.com/'\n    headers:\n      X-Token: '{{token}}'\n",
        )
        .unwrap();
        let http = dir.http_path();
        let content = "### one\n\
                       POST {{base}}/x\n\
                       X-Own: mine\n\
                       \n\
                       body\n\
                       \n\
                       ### two\n\
                       GET https://elsewhere/\n";
        let vars = VarMap::from([
            ("base".to_string(), "https://api.example.com".to_string()),
            ("token".to_string(), "t-1".to_string()),
        ]);

        let preview = preview_inherited_headers(content, &http, &vars, Some(&vars)).unwrap();
        assert_eq!(preview.blocks.len(), 1);
        assert_eq!(preview.blocks[0].line, 2);
        assert_eq!(preview.blocks[0].header_end_line, 3);
        assert_eq!(preview.blocks[0].headers[0].name, "X-Token");
        assert_eq!(preview.blocks[0].headers[0].value, "t-1");
        assert_eq!(
            preview.blocks[0].headers[0].file,
            dir.join(".headers.yml").to_string_lossy()
        );
        assert_eq!(preview.blocks[0].headers[0].line, Some(3));
        assert_eq!(preview.blocks[0].headers[0].column, Some(15));
        assert!(preview.warning.is_none());
    }

    #[test]
    fn preview_keeps_templates_when_no_environment_is_selected() {
        let dir = TempDir::new("preview-raw");
        std::fs::write(
            dir.join(".headers.yml"),
            "headers:\n  X-Token: 'Bearer {{token}}'\n",
        )
        .unwrap();
        let http = dir.http_path();
        let content = "GET http://x/\n";
        let vars = VarMap::from([("token".to_string(), "t-1".to_string())]);

        let preview = preview_inherited_headers(content, &http, &vars, None).unwrap();
        assert_eq!(preview.blocks[0].headers[0].value, "Bearer {{token}}");
    }

    #[test]
    fn preview_matches_when_only_the_url_resolves() {
        let dir = TempDir::new("preview-partial");
        std::fs::write(
            dir.join(".headers.yml"),
            "rules:\n  - url: '/api/'\n    headers:\n      X-Rule: '1'\n",
        )
        .unwrap();
        let http = dir.http_path();
        let content = "POST {{base}}/api/\nX-Own: {{missing}}\n\n{{missing-body}}\n";
        let vars = VarMap::from([("base".to_string(), "http://h".to_string())]);

        let preview = preview_inherited_headers(content, &http, &vars, None).unwrap();
        assert_eq!(preview.blocks.len(), 1);
        assert_eq!(preview.blocks[0].headers[0].name, "X-Rule");
    }

    #[test]
    fn preview_degrades_to_empty_with_a_warning_on_broken_rules() {
        let dir = TempDir::new("preview-broken");
        std::fs::write(dir.join(".headers.json"), "{not json").unwrap();
        let http = dir.http_path();
        let vars = VarMap::new();

        let preview = preview_inherited_headers("GET http://x/\n", &http, &vars, None).unwrap();
        assert!(preview.blocks.is_empty());
        let warning = preview.warning.expect("rule failure is surfaced");
        assert!(
            warning.to_string().contains("invalid headers file")
                && warning.to_string().contains(".headers.json"),
            "names the offending file: {warning}"
        );
    }

    #[test]
    fn preview_propagates_parse_errors() {
        let dir = TempDir::new("preview-parse");
        let http = dir.http_path();
        let error =
            preview_inherited_headers("### only a separator\n", &http, &VarMap::new(), None)
                .unwrap_err();
        assert!(matches!(error, HttpcError::NoRequests(_)), "{error}");
    }
}
