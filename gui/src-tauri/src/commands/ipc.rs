//! Shared IPC utilities: error rendering, root policy, and the
//! request-controlled file allowlist.

use std::path::{Path, PathBuf};

use httpc_core::facade::error::HttpcError;

use crate::path_policy::PathPolicy;
use crate::settings::{AppSettings, SettingsStore};

/// Structured error returned by every Tauri command that can fail.
///
/// `code` is a stable coarse category for the frontend, `message` keeps
/// the full cause chain (the GUI banner shows it verbatim), and `path`
/// names the file involved when there is one.
#[derive(Debug, Clone, serde::Serialize, thiserror::Error)]
#[error("{message}")]
pub struct IpcError {
    pub code: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl IpcError {
    pub(super) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            path: None,
        }
    }

    pub(super) fn with_path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }
}

impl From<HttpcError> for IpcError {
    fn from(error: HttpcError) -> Self {
        Self {
            code: code_of(&error),
            message: httpc_core::facade::error::display_chain(&error),
            path: path_of(&error),
        }
    }
}

impl From<std::io::Error> for IpcError {
    fn from(error: std::io::Error) -> Self {
        Self::new("io", error.to_string())
    }
}

impl From<httpc_core::facade::fs::ReadError> for IpcError {
    fn from(error: httpc_core::facade::fs::ReadError) -> Self {
        HttpcError::from(error).into()
    }
}

impl From<tauri::Error> for IpcError {
    fn from(error: tauri::Error) -> Self {
        Self::new("internal", error.to_string())
    }
}

impl From<tokio::task::JoinError> for IpcError {
    fn from(error: tokio::task::JoinError) -> Self {
        Self::new("internal", error.to_string())
    }
}

/// Stable coarse category for the frontend (`api.ts` exposes it as
/// `ApiError.code`). New `HttpcError` variants must be added here.
fn code_of(error: &HttpcError) -> &'static str {
    match error {
        HttpcError::Io { .. } | HttpcError::IoWrite { .. } => "io",
        HttpcError::TooLarge { .. } => "too_large",
        HttpcError::FileAccessDenied { .. } => "file_access_denied",
        HttpcError::Parse { .. } | HttpcError::InvalidHeader { .. } => "parse",
        HttpcError::NoRequests(_) => "no_requests",
        HttpcError::RequestNotFound(_) => "request_not_found",
        HttpcError::UndefinedVariable(..) | HttpcError::InvalidDynamicVariable(..) => "variable",
        HttpcError::AmbiguousEnvironment(_)
        | HttpcError::EnvironmentNotFound(_)
        | HttpcError::EnvParse { .. } => "environment",
        HttpcError::HeadersFile { .. } => "headers",
        HttpcError::InvalidVarAssignment(_) => "invalid_var",
        HttpcError::InvalidIteration(_) => "invalid_iteration",
        HttpcError::Unsupported { .. } => "unsupported",
        HttpcError::UnsupportedHttpVersion(_) => "unsupported",
        HttpcError::Extract { .. } => "extract",
        HttpcError::SessionParse { .. } | HttpcError::SessionLocked { .. } => "session",
        HttpcError::InvalidMethod(_)
        | HttpcError::InvalidUrl(..)
        | HttpcError::InvalidHeaderName(_)
        | HttpcError::InvalidHeaderValue(..) => "invalid_request",
        HttpcError::WebSocket(_) | HttpcError::GraphQl(_) => "websocket",
        HttpcError::Interceptor { .. } => "interceptor",
        HttpcError::Script { .. } | HttpcError::ScriptsDisabled { .. } => "script",
        HttpcError::Request(_) => "request",
    }
}

/// The file involved in the failure, when the error names one.
fn path_of(error: &HttpcError) -> Option<String> {
    let path = match error {
        HttpcError::Io { path, .. }
        | HttpcError::IoWrite { path, .. }
        | HttpcError::TooLarge { path, .. }
        | HttpcError::FileAccessDenied { path, .. }
        | HttpcError::Parse { path, .. }
        | HttpcError::Unsupported { path, .. }
        | HttpcError::InvalidHeader { path, .. }
        | HttpcError::EnvParse { path, .. }
        | HttpcError::HeadersFile { path, .. }
        | HttpcError::SessionParse { path, .. }
        | HttpcError::SessionLocked { path } => path,
        HttpcError::NoRequests(path) => path,
        HttpcError::Interceptor { file, .. } => file,
        HttpcError::Script { path, .. } | HttpcError::ScriptsDisabled { path, .. } => path,
        _ => return None,
    };
    Some(path.to_string_lossy().into_owned())
}

/// Render an error together with its full cause chain (TLS, DNS, IO
/// roots …) — the GUI banner shows this verbatim, so a bare
/// `Display` ("error sending request for url") would hide the cause.
pub(super) fn to_string<E: std::error::Error + 'static>(error: E) -> String {
    httpc_core::facade::error::display_chain(&error)
}

/// [`to_string`] for an environment-resolution failure shown in the
/// GUI. Only `AmbiguousEnvironment` is reworded: its `Display` names
/// the CLI's `--env` flag, which does not exist in the desktop app —
/// there the environment is picked from the "Run with" selector.
pub(super) fn context_warning(error: HttpcError) -> String {
    if let HttpcError::AmbiguousEnvironment(names) = &error {
        return format!("multiple environments available ({names}); select one in Run with");
    }
    to_string(error)
}

/// Request-controlled file allowlist for `< file` body references and
/// `>>` save targets: mounted workspace roots plus the `.http` file's
/// own directory. The CLI never sets a policy, so it stays unrestricted.
pub(super) fn file_access_for(
    file_path: &Path,
    roots: &[PathBuf],
) -> httpc_core::facade::run::FileAccessPolicy {
    let mut read_roots = roots.to_vec();
    let mut write_roots = roots.to_vec();
    if let Some(parent) = file_path.parent() {
        read_roots.push(parent.to_path_buf());
        write_roots.push(parent.to_path_buf());
    }
    httpc_core::facade::run::FileAccessPolicy {
        read_roots,
        write_roots,
    }
}

/// Workspace roots the backend currently owns (settings, not the
/// renderer's copy).
fn configured_roots(settings: &SettingsStore) -> Vec<PathBuf> {
    settings
        .workspace_roots()
        .into_iter()
        .map(PathBuf::from)
        .collect()
}

/// Absolute output directories from settings. They were validated when
/// saved (or granted by the folder picker), so opening/reading files the
/// `<>` index resolved there is allowed; relative dirs live under a
/// workspace root already.
fn approved_output_roots(settings: &SettingsStore) -> Vec<PathBuf> {
    let snapshot = settings.snapshot();
    let mut roots = Vec::new();
    let mut push = |value: &str| {
        let path = Path::new(value);
        if path.is_absolute() {
            roots.push(path.to_path_buf());
        }
    };
    push(&snapshot.response_output.dir);
    for rule in &snapshot.response_output.rules {
        push(&rule.path);
    }
    roots
}

/// Roots the renderer may use for request-controlled file access.
///
/// The list a renderer sends is only a hint: every entry must fall inside
/// a backend-owned root, a session grant, or an approved output directory.
/// Without this check a compromised renderer could send `roots: ["C:\\"]`
/// and widen the `< file` / `>> file` allowlist that `run`, the resolution
/// preview and the script runner enforce.
pub(super) fn validated_roots(
    raw: &[String],
    settings: &SettingsStore,
    policy: &PathPolicy,
) -> Result<Vec<PathBuf>, IpcError> {
    let mut allowed = configured_roots(settings);
    allowed.extend(approved_output_roots(settings));
    let roots = crate::output_paths::parse_roots(raw);
    for root in &roots {
        policy.ensure(root, &allowed, "read").map_err(|message| {
            IpcError::new("file_access_denied", message)
                .with_path(root.to_string_lossy().into_owned())
        })?;
    }
    Ok(roots)
}

/// Reject a path outside the configured roots and session grants.
pub(super) fn ensure_allowed(
    path: &str,
    action: &str,
    settings: &SettingsStore,
    policy: &PathPolicy,
) -> Result<(), IpcError> {
    let mut roots = configured_roots(settings);
    roots.extend(approved_output_roots(settings));
    policy
        .ensure(Path::new(path), &roots, action)
        .map_err(|message| IpcError::new("file_access_denied", message).with_path(path))
}

/// Newly configured absolute output directories must be writable under
/// the current roots/grants. Unchanged values stay trusted: they were
/// approved when first added and a restart drops session grants.
pub(super) fn validate_output_changes(
    current: &AppSettings,
    draft: &AppSettings,
    settings: &SettingsStore,
    policy: &PathPolicy,
) -> Result<(), IpcError> {
    let roots = configured_roots(settings);
    let check = |old: &str, new: &str, label: &str| -> Result<(), IpcError> {
        if old == new || new.trim().is_empty() {
            return Ok(());
        }
        let path = Path::new(new);
        if path.is_relative() {
            // Relative output dirs resolve under a configured root.
            return Ok(());
        }
        policy.ensure(path, &roots, "write").map_err(|error| {
            IpcError::new("file_access_denied", format!("{label}: {error}")).with_path(new)
        })
    };
    check(
        &current.response_output.dir,
        &draft.response_output.dir,
        "output directory",
    )?;

    let current_rule_paths: Vec<&str> = current
        .response_output
        .rules
        .iter()
        .map(|rule| rule.path.as_str())
        .collect();
    for rule in &draft.response_output.rules {
        if current_rule_paths.contains(&rule.path.as_str()) {
            continue;
        }
        check("", &rule.path, "output rule")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::test_support::temp_workspace;
    use std::fs;

    #[test]
    fn ipc_error_serializes_code_message_and_path() {
        let error = HttpcError::Parse {
            path: "a.http".into(),
            line: 2,
            message: "bad header".into(),
        };
        let ipc = IpcError::from(error);
        assert_eq!(ipc.code, "parse");
        assert_eq!(ipc.path.as_deref(), Some("a.http"));
        assert_eq!(ipc.message, "a.http:2: bad header");

        let json = serde_json::to_value(&ipc).unwrap();
        assert_eq!(json["code"], "parse");
        assert_eq!(json["message"], "a.http:2: bad header");
        assert_eq!(json["path"], "a.http");
    }

    #[test]
    fn ipc_error_omits_an_absent_path() {
        let ipc = IpcError::from(HttpcError::InvalidUrl("x".into(), "bad".into()));
        let json = serde_json::to_value(&ipc).unwrap();
        assert_eq!(json["code"], "invalid_request");
        assert!(json.get("path").is_none());
    }

    #[test]
    fn read_error_maps_too_large_to_its_code() {
        let error = httpc_core::facade::fs::ReadError::TooLarge {
            path: "big.http".into(),
            len: 2,
            max: 1,
        };
        let ipc = IpcError::from(error);
        assert_eq!(ipc.code, "too_large");
        assert_eq!(ipc.path.as_deref(), Some("big.http"));
    }

    #[test]
    fn path_policy_rejects_outside_paths_and_accepts_roots_and_grants() {
        let root = temp_workspace("policy");
        let ws = root.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let settings = SettingsStore::open(root.join("settings.toml"));
        settings
            .add_workspace_root(ws.to_string_lossy().as_ref())
            .unwrap();
        let policy = PathPolicy::default();

        assert!(
            ensure_allowed(
                ws.join("a.http").to_string_lossy().as_ref(),
                "read",
                &settings,
                &policy
            )
            .is_ok()
        );
        assert!(
            ensure_allowed(
                root.join("outside.http").to_string_lossy().as_ref(),
                "read",
                &settings,
                &policy
            )
            .is_err()
        );

        let picked = root.join("picked.http");
        fs::write(&picked, "GET https://example.com/\n").unwrap();
        policy.grant(&picked);
        assert!(
            ensure_allowed(
                picked.to_string_lossy().as_ref(),
                "read",
                &settings,
                &policy
            )
            .is_ok()
        );
        assert!(
            ensure_allowed(
                root.join("sibling.http").to_string_lossy().as_ref(),
                "read",
                &settings,
                &policy
            )
            .is_err()
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn renderer_supplied_roots_must_be_approved() {
        let root = temp_workspace("roots-guard");
        let ws = root.join("ws");
        let outside = root.join("outside");
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let settings = SettingsStore::open(root.join("settings.toml"));
        settings
            .add_workspace_root(ws.to_string_lossy().as_ref())
            .unwrap();
        let policy = PathPolicy::default();

        let approved = validated_roots(&[ws.to_string_lossy().into_owned()], &settings, &policy)
            .expect("a configured root is accepted");
        assert_eq!(approved, vec![ws.clone()]);

        // A forged root outside every root/grant would widen the `< file`
        // allowlist, so it is rejected rather than used.
        let forged = validated_roots(
            &[outside.to_string_lossy().into_owned()],
            &settings,
            &policy,
        )
        .expect_err("an unapproved root is rejected");
        assert_eq!(forged.code, "file_access_denied");
        assert!(forged.message.contains("outside the workspace roots"));

        // Entries the policy cannot use are dropped, never trusted.
        assert!(
            validated_roots(&["relative/root".into()], &settings, &policy)
                .unwrap()
                .is_empty()
        );

        // A picker grant makes the same path a valid session root.
        policy.grant(&outside);
        assert!(
            validated_roots(
                &[outside.to_string_lossy().into_owned()],
                &settings,
                &policy
            )
            .is_ok()
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn changed_absolute_output_dirs_need_a_trusted_root() {
        let root = temp_workspace("output-policy");
        let ws = root.join("ws");
        let outside = root.join("out");
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let settings = SettingsStore::open(root.join("settings.toml"));
        settings
            .add_workspace_root(ws.to_string_lossy().as_ref())
            .unwrap();
        let policy = PathPolicy::default();

        let current = settings.get();
        let mut draft = current.clone();
        draft.response_output.dir = outside.to_string_lossy().into_owned();
        assert!(validate_output_changes(&current, &draft, &settings, &policy).is_err());

        // A picker grant (or a path inside a root) is accepted.
        policy.grant(&outside);
        assert!(validate_output_changes(&current, &draft, &settings, &policy).is_ok());

        draft.response_output.dir = ws.join("out").to_string_lossy().into_owned();
        assert!(validate_output_changes(&current, &draft, &settings, &policy).is_ok());

        // Relative output dirs resolve under a root.
        draft.response_output.dir = "out".into();
        assert!(validate_output_changes(&current, &draft, &settings, &policy).is_ok());

        // Unchanged absolute values stay trusted across restarts.
        let mut trusted = current.clone();
        trusted.response_output.dir = outside.to_string_lossy().into_owned();
        assert!(validate_output_changes(&trusted, &trusted, &settings, &policy).is_ok());

        let _ = fs::remove_dir_all(&root);
    }
}
