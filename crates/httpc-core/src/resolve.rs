//! One request-resolution pipeline shared by every runner: normal
//! runs, script previews, nested `runRequest` calls, and the GUI
//! editor's copy actions.
//!
//! Order is part of the contract: `{{variables}}` are substituted
//! first, then directory header rules match the final method/URL and
//! resolve their values against the same variable map. Interceptor
//! hooks are not part of resolution — they run after it.

use std::path::Path;

use crate::error::{HttpcError, Result};
use crate::header_rules::{self, HeaderRules};
use crate::parser::HttpRequest;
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
    let (environment, vars) = crate::context_vars(http_path, env_name)?;
    Ok(Resolution {
        environment,
        vars,
        headers: header_rules::load(http_path)?,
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
    let (vars, mut warning) = match crate::context_vars(http_path, env_name) {
        Ok((_, vars)) => (vars, None),
        Err(error) => (VarMap::new(), Some(error)),
    };
    let (mut resolved, substituted) = match vars::substitute_request(request, &vars) {
        Ok(resolved) => (resolved, true),
        Err(_) => (request.clone(), false),
    };
    // Header rules still apply to the raw request: the copy shows the
    // headers a run would inject once the placeholders are fixed.
    match header_rules::load(http_path) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::HttpRequest;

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
        }
    }

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "httpc-resolve-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rules_match_and_substitute_after_variable_substitution() {
        let dir = temp_dir("order");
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
    fn soft_resolution_keeps_placeholders_when_a_variable_is_missing() {
        let dir = temp_dir("soft-missing");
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
        let dir = temp_dir("soft-rules");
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
        let dir = temp_dir("load");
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
}
