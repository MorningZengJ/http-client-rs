//! File open/read/save/create and response-reference indexing.

use std::path::{Path, PathBuf};

use httpc_core::facade::http as parser;
use httpc_core::facade::run::load_environments;

use crate::context_cache::ContextCache;
use crate::header_rules_cache::HeaderRulesCache;
use crate::output_paths;
use crate::path_policy::PathPolicy;
use crate::settings::SettingsStore;

use super::ipc::{IpcError, ensure_allowed, validated_roots};

/// Whole-buffer IPC limits. They keep a runaway editor buffer or
/// external file from freezing the webview or exhausting memory; the
/// frontend shows the explicit error instead of silently truncating.
const MAX_EDITOR_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_EXTERNAL_CHECK_BYTES: u64 = 32 * 1024 * 1024;

/// One entry of the request list.
#[derive(Debug, serde::Serialize)]
pub struct RequestSummary {
    pub index: usize,
    pub name: Option<String>,
    pub method: String,
    pub url: String,
    /// 1-based line of the request line (for reveal-in-editor).
    pub line: usize,
}

/// Payload returned when a file is opened.
#[derive(serde::Serialize)]
pub struct OpenedFile {
    pub path: String,
    pub content: String,
    pub requests: Vec<RequestSummary>,
    pub environments: Vec<String>,
    /// Auto-selected when there is exactly one environment.
    pub active_environment: Option<String>,
}

pub(super) fn summarize(file: &parser::HttpFile) -> Vec<RequestSummary> {
    file.requests
        .iter()
        .enumerate()
        .map(|(index, request)| RequestSummary {
            index,
            name: request.name.clone(),
            method: request.method.clone(),
            url: request.url.clone(),
            line: request.line,
        })
        .collect()
}

/// Open a `.http` file: content plus enough context to populate the UI.
///
/// Parse failures do not fail the open (the file may be mid-edit);
/// `requests` is then empty and diagnostics explain what is wrong.
#[tauri::command]
pub async fn open_file(
    path: String,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<OpenedFile, IpcError> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    open_file_inner(path).await
}

/// Validation-free core of [`open_file`] (unit tests call this).
async fn open_file_inner(path: String) -> Result<OpenedFile, IpcError> {
    tokio::task::spawn_blocking(move || -> Result<OpenedFile, IpcError> {
        let file_path = PathBuf::from(&path);
        let content =
            httpc_core::facade::fs::read_to_string_capped(&file_path, MAX_EDITOR_FILE_BYTES)?;

        let environments: Vec<String> = load_environments(&file_path)
            .map(|envs| {
                envs.names()
                    .into_iter()
                    .map(str::to_string)
                    .collect::<Vec<String>>()
            })
            .unwrap_or_default();
        let active_environment = match environments.len() {
            1 => environments.first().cloned(),
            _ => None,
        };

        let requests = match parser::parse_str(&content, &file_path) {
            Ok(file) => summarize(&file),
            Err(_) => Vec::new(),
        };

        Ok(OpenedFile {
            path,
            content,
            requests,
            environments,
            active_environment,
        })
    })
    .await?
}

/// Index the `<>` references of an editor buffer against the configured
/// output directories: bare filename → first existing absolute path.
/// The frontend caches this for the active `.http` tab and clears it on
/// a tab switch. Independent of the output toggle (old refs stay
/// clickable).
#[tauri::command]
pub async fn index_response_refs(
    path: String,
    content: String,
    roots: Vec<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<std::collections::BTreeMap<String, String>, IpcError> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    let output = settings.snapshot().response_output.clone();
    let roots = validated_roots(&roots, &settings, &policy)?;
    tokio::task::spawn_blocking(move || index_response_refs_inner(&path, &content, &output, &roots))
        .await?
}

fn index_response_refs_inner(
    path: &str,
    content: &str,
    output: &crate::settings::ResponseOutputSettings,
    roots: &[PathBuf],
) -> Result<std::collections::BTreeMap<String, String>, IpcError> {
    let http_path = PathBuf::from(path);
    let dirs = output_paths::configured_dirs(output, &http_path, roots);
    let mut index = std::collections::BTreeMap::new();
    for reference in parser::response_reference_paths(content) {
        // Only literal bare names can be matched by directory; the
        // regular jump resolver handles templated/path references.
        if reference.contains("{{") || !output_paths::is_bare_filename(&reference) {
            continue;
        }
        if let Some(found) = output_paths::find_output_file(&reference, &dirs) {
            index.insert(reference, found.to_string_lossy().into_owned());
        }
    }
    Ok(index)
}

/// Result of a version-checked write. `Conflict` carries the current
/// disk content (`None` when the file was deleted) so the frontend can
/// open its reload/merge flow without a second read.
#[derive(Debug, serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SaveOutcome {
    Saved,
    Conflict { disk_content: Option<String> },
}

/// Read a text file for external-change detection. `None` means the file
/// is gone (deleted or renamed); other IO errors stay errors.
#[tauri::command]
pub async fn read_file(
    path: String,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<Option<String>, IpcError> {
    ensure_allowed(&path, "read", &settings, &policy)?;
    read_file_inner(path).await
}

/// Validation-free core of [`read_file`] (unit tests call this).
async fn read_file_inner(path: String) -> Result<Option<String>, IpcError> {
    tokio::task::spawn_blocking(move || -> Result<Option<String>, IpcError> {
        match httpc_core::facade::fs::read_to_string_capped(
            Path::new(&path),
            MAX_EXTERNAL_CHECK_BYTES,
        ) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.is_not_found() => Ok(None),
            Err(error) => Err(error.into()),
        }
    })
    .await?
}

/// Write the editor buffer back to disk, but only if the file still has
/// the content the caller last observed (`expected_content`). A mismatch
/// returns the current content instead of clobbering an external write;
/// `None` means "the file must not exist" (a tab whose file was deleted
/// is recreated by the next save).
///
/// The read→compare→write window is small and is not a lock: an external
/// writer can still slip in between the two operations (TOCTOU). The
/// frontend serializes our own writes per path, which is enough to keep
/// autosave/focus-loss saves ordered.
#[tauri::command]
pub async fn save_file(
    path: String,
    content: String,
    expected_content: Option<String>,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
    cache: tauri::State<'_, ContextCache>,
    rules_cache: tauri::State<'_, HeaderRulesCache>,
) -> Result<SaveOutcome, IpcError> {
    ensure_allowed(&path, "write", &settings, &policy)?;
    let outcome = save_file_inner(path, content, expected_content)
        .await
        .inspect_err(|error| log::error!("save failed: {}", error.message))?;
    // The saved file may be an environment/session file opened in the
    // editor; drop cached context so the next diagnostics call rereads.
    cache.clear();
    // It may also be a `.headers.*` file: drop cached rules too.
    rules_cache.clear();
    Ok(outcome)
}

/// Validation-free core of [`save_file`] (unit tests call this).
async fn save_file_inner(
    path: String,
    content: String,
    expected_content: Option<String>,
) -> Result<SaveOutcome, IpcError> {
    tokio::task::spawn_blocking(move || {
        save_file_blocking(&path, &content, expected_content.as_deref())
    })
    .await?
}

fn save_file_blocking(
    path: &str,
    content: &str,
    expected_content: Option<&str>,
) -> Result<SaveOutcome, IpcError> {
    if content.len() as u64 > MAX_EDITOR_FILE_BYTES {
        return Err(IpcError::new(
            "too_large",
            format!(
                "editor buffer is too large ({} bytes; limit {} bytes)",
                content.len(),
                MAX_EDITOR_FILE_BYTES
            ),
        ));
    }
    let disk_content = match httpc_core::facade::fs::read_to_string_capped(
        Path::new(path),
        MAX_EXTERNAL_CHECK_BYTES,
    ) {
        Ok(text) => Some(text),
        Err(error) if error.is_not_found() => None,
        Err(error) => return Err(error.into()),
    };
    if disk_content.as_deref() != expected_content {
        return Ok(SaveOutcome::Conflict { disk_content });
    }
    httpc_core::facade::fs::write_atomic(Path::new(path), content.as_bytes())?;
    Ok(SaveOutcome::Saved)
}

/// Create a new file with the given content. Fails when the path
/// already exists — creation must never clobber an existing file
/// (overwriting is `save_file`'s job, after an explicit save).
#[tauri::command]
pub async fn create_file(
    path: String,
    content: String,
    settings: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
    cache: tauri::State<'_, ContextCache>,
    rules_cache: tauri::State<'_, HeaderRulesCache>,
) -> Result<(), IpcError> {
    ensure_allowed(&path, "write", &settings, &policy)?;
    create_file_inner(path, content).await?;
    cache.clear();
    rules_cache.clear();
    Ok(())
}

/// Validation-free core of [`create_file`] (unit tests call this).
async fn create_file_inner(path: String, content: String) -> Result<(), IpcError> {
    if content.len() as u64 > MAX_EDITOR_FILE_BYTES {
        return Err(IpcError::new(
            "too_large",
            format!(
                "new file is too large ({} bytes; limit {} bytes)",
                content.len(),
                MAX_EDITOR_FILE_BYTES
            ),
        ));
    }
    tokio::task::spawn_blocking(move || -> Result<(), IpcError> {
        use std::fs::OpenOptions;
        use std::io::Write;

        // The New File dialog accepts `a/b/name` — create missing parents
        // so nested names land; `create_new` below still refuses to clobber.
        if let Some(parent) = Path::new(&path).parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }

        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|err| {
                if err.kind() == std::io::ErrorKind::AlreadyExists {
                    IpcError::new("already_exists", format!("file already exists: {path}"))
                } else {
                    IpcError::from(err)
                }
            })?;
        file.write_all(content.as_bytes())?;
        Ok(())
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::test_support::temp_workspace;
    use std::fs;

    #[tokio::test]
    async fn create_file_writes_new_and_refuses_overwrite() {
        let root = temp_workspace("create");
        let target = root.join("new.http");

        create_file_inner(
            target.to_string_lossy().into_owned(),
            "GET http://a/\n".to_string(),
        )
        .await
        .expect("first create succeeds");
        assert_eq!(fs::read_to_string(&target).unwrap(), "GET http://a/\n");

        let err = create_file_inner(
            target.to_string_lossy().into_owned(),
            "GET http://b/\n".to_string(),
        )
        .await
        .expect_err("existing file must not be clobbered");
        assert!(
            err.message.contains("already exists"),
            "clear message: {err}"
        );
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "GET http://a/\n",
            "original content untouched"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn create_file_creates_missing_parent_dirs() {
        let root = temp_workspace("create-nested");
        let target = root.join("a/b/c.http");

        create_file_inner(
            target.to_string_lossy().into_owned(),
            "GET http://a/\n".to_string(),
        )
        .await
        .expect("nested create succeeds");
        assert_eq!(fs::read_to_string(&target).unwrap(), "GET http://a/\n");

        let err = create_file_inner(
            target.to_string_lossy().into_owned(),
            "GET http://b/\n".to_string(),
        )
        .await
        .expect_err("existing nested file must not be clobbered");
        assert!(
            err.message.contains("already exists"),
            "clear message: {err}"
        );
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "GET http://a/\n",
            "original content untouched"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn save_file_only_writes_when_disk_matches_expected() {
        let root = temp_workspace("save-verified");
        let target = root.join("a.http");
        let target_text = target.to_string_lossy().into_owned();
        fs::write(&target, "base\n").unwrap();

        // Matching snapshot → write.
        let outcome = save_file_inner(
            target_text.clone(),
            "mine\n".to_string(),
            Some("base\n".to_string()),
        )
        .await
        .expect("save succeeds");
        assert!(matches!(outcome, SaveOutcome::Saved));
        assert_eq!(fs::read_to_string(&target).unwrap(), "mine\n");

        // Stale snapshot → conflict, disk untouched, current content returned.
        let outcome = save_file_inner(
            target_text,
            "other\n".to_string(),
            Some("base\n".to_string()),
        )
        .await
        .expect("conflict is not an error");
        match outcome {
            SaveOutcome::Conflict { disk_content } => {
                assert_eq!(disk_content.as_deref(), Some("mine\n"));
            }
            SaveOutcome::Saved => panic!("stale snapshot must not write"),
        }
        assert_eq!(fs::read_to_string(&target).unwrap(), "mine\n");

        // Expected None + missing → create.
        let created = root.join("new.http");
        let created_text = created.to_string_lossy().into_owned();
        let outcome = save_file_inner(created_text.clone(), "new\n".to_string(), None)
            .await
            .expect("create succeeds");
        assert!(matches!(outcome, SaveOutcome::Saved));
        assert_eq!(fs::read_to_string(&created).unwrap(), "new\n");

        // Expected None + existing → conflict.
        let outcome = save_file_inner(created_text, "clobber\n".to_string(), None)
            .await
            .expect("conflict is not an error");
        match outcome {
            SaveOutcome::Conflict { disk_content } => {
                assert_eq!(disk_content.as_deref(), Some("new\n"));
            }
            SaveOutcome::Saved => panic!("existing file must not be overwritten"),
        }
        assert_eq!(fs::read_to_string(&created).unwrap(), "new\n");

        // Expected Some + missing → conflict with None.
        let outcome = save_file_inner(
            root.join("gone.http").to_string_lossy().into_owned(),
            "x\n".to_string(),
            Some("old\n".to_string()),
        )
        .await
        .expect("conflict is not an error");
        match outcome {
            SaveOutcome::Conflict { disk_content } => assert!(disk_content.is_none()),
            SaveOutcome::Saved => {
                panic!("missing file must not be recreated from a stale snapshot")
            }
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn save_file_writes_atomically_without_temp_files() {
        let root = temp_workspace("save-atomic");
        let target = root.join("a.http");
        let target_text = target.to_string_lossy().into_owned();
        fs::write(&target, "base\n").unwrap();

        let outcome = save_file_inner(
            target_text,
            "next\n".to_string(),
            Some("base\n".to_string()),
        )
        .await
        .expect("save succeeds");
        assert!(matches!(outcome, SaveOutcome::Saved));
        assert_eq!(fs::read_to_string(&target).unwrap(), "next\n");
        let leftovers: Vec<String> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn save_file_rejects_oversized_buffer() {
        let root = temp_workspace("save-oversized");
        let target = root.join("big.http");
        let target_text = target.to_string_lossy().into_owned();
        fs::write(&target, "base\n").unwrap();

        let content = "x".repeat(MAX_EDITOR_FILE_BYTES as usize + 1);
        let error = save_file_inner(target_text, content, Some("base\n".to_string()))
            .await
            .expect_err("oversized buffer must be rejected");
        assert!(error.message.contains("too large"), "{error}");
        assert_eq!(fs::read_to_string(&target).unwrap(), "base\n");

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn read_file_distinguishes_missing_from_io_errors() {
        let root = temp_workspace("read-file");
        let target = root.join("a.http");
        fs::write(&target, "hello\n").unwrap();

        assert_eq!(
            read_file_inner(target.to_string_lossy().into_owned())
                .await
                .expect("read succeeds"),
            Some("hello\n".to_string())
        );
        assert_eq!(
            read_file_inner(root.join("missing.http").to_string_lossy().into_owned())
                .await
                .expect("missing is not an error"),
            None
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn open_file_inner_returns_content_requests_and_environments() {
        let root = temp_workspace("open-file");
        let target = root.join("a.http");
        let content = "### One\nGET https://example.com/one\n";
        fs::write(&target, content).unwrap();
        fs::write(
            root.join(httpc_core::facade::run::SHARED_ENV_FILE),
            r#"{"dev": {"a": "1"}, "prod": {"a": "2"}}"#,
        )
        .unwrap();

        let opened = open_file_inner(target.to_string_lossy().into_owned())
            .await
            .expect("open succeeds");

        assert_eq!(opened.content, content);
        assert_eq!(opened.requests.len(), 1);
        assert_eq!(opened.requests[0].name.as_deref(), Some("One"));
        assert_eq!(opened.environments, vec!["dev", "prod"]);
        assert!(opened.active_environment.is_none(), "two environments");

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn open_file_inner_auto_selects_one_environment_and_keeps_broken_buffers() {
        let root = temp_workspace("open-file-broken");
        let target = root.join("a.http");
        fs::write(&target, "GET http://a/\nnot-a-header\n").unwrap();
        fs::write(
            root.join(httpc_core::facade::run::SHARED_ENV_FILE),
            r#"{"dev": {"a": "1"}}"#,
        )
        .unwrap();

        let opened = open_file_inner(target.to_string_lossy().into_owned())
            .await
            .expect("a mid-edit file still opens");

        assert!(
            opened.requests.is_empty(),
            "unparsable buffers keep an empty request list"
        );
        assert_eq!(opened.environments, vec!["dev"]);
        assert_eq!(opened.active_environment.as_deref(), Some("dev"));
        assert_eq!(opened.content, "GET http://a/\nnot-a-header\n");

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn open_file_inner_reports_a_missing_file() {
        let root = temp_workspace("open-file-missing");
        let error = open_file_inner(root.join("nope.http").to_string_lossy().into_owned())
            .await
            .err()
            .expect("missing files are errors");
        assert_eq!(error.code, "io");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn index_response_refs_indexes_only_existing_bare_names() {
        let root = temp_workspace("index-refs");
        let http = root.join("a.http");
        fs::write(&http, "GET http://x/\n").unwrap();
        let found = root.join("a.json");
        fs::write(&found, "{}").unwrap();
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub/b.json"), "{}").unwrap();

        let content = "GET http://x/\n\
                       <> a.json\n\
                       <> {{tpl}}.json\n\
                       <> sub/b.json\n\
                       <> missing.json\n";
        let output = crate::settings::ResponseOutputSettings {
            enabled: true,
            dir: root.to_string_lossy().into_owned(),
            rules: Vec::new(),
        };
        let index = index_response_refs_inner(
            &http.to_string_lossy(),
            content,
            &output,
            std::slice::from_ref(&root),
        )
        .unwrap();

        assert_eq!(index.len(), 1);
        assert_eq!(
            index.get("a.json").map(String::as_str),
            Some(found.to_string_lossy().as_ref())
        );
        assert!(!index.contains_key("sub/b.json"));
        assert!(!index.contains_key("missing.json"));

        let _ = fs::remove_dir_all(&root);
    }
}
