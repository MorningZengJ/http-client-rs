//! Settings snapshot, persistence, and the connection probe.

use crate::path_policy::PathPolicy;
use crate::settings::{AppSettings, SettingsStore};

use super::ipc::{IpcError, validate_output_changes};

/// Current settings snapshot (settings dialog initial values + the
/// frontend's live UI effects: font, editor, shortcuts, auto-save).
#[tauri::command]
pub fn get_settings(settings: tauri::State<'_, SettingsStore>) -> AppSettings {
    settings.get()
}

/// Persist the full settings tree to `settings.toml`.
#[tauri::command]
pub async fn save_settings(
    settings: AppSettings,
    store: tauri::State<'_, SettingsStore>,
    policy: tauri::State<'_, PathPolicy>,
) -> Result<(), IpcError> {
    save_settings_inner(settings, store.inner().clone(), policy.inner()).await
}

async fn save_settings_inner(
    settings: AppSettings,
    store: SettingsStore,
    policy: &PathPolicy,
) -> Result<(), IpcError> {
    validate_output_changes(&store.snapshot(), &settings, &store, policy)?;
    tokio::task::spawn_blocking(move || {
        store
            .save_from_frontend(settings)
            .map_err(|message| IpcError::new("settings", message))
    })
    .await?
}

/// Probe `test_url` through the DRAFT settings from the dialog (so a
/// test runs before/without saving), then persist only the test URL —
/// it must echo back on the next open regardless of probe outcome or
/// whether the user goes on to save.
#[tauri::command]
pub async fn test_connection(
    test_url: String,
    draft: AppSettings,
    store: tauri::State<'_, SettingsStore>,
) -> Result<httpc_core::facade::run::ProbeResult, IpcError> {
    test_connection_inner(test_url, draft, store.inner().clone()).await
}

/// Validation-free core of [`test_connection`] (unit tests call this).
async fn test_connection_inner(
    test_url: String,
    draft: AppSettings,
    store: SettingsStore,
) -> Result<httpc_core::facade::run::ProbeResult, IpcError> {
    let url = normalized_test_url(&test_url)?;
    let options = draft.exec_options();
    let result = httpc_core::facade::run::probe_connection(&url, &options).await;
    tokio::task::spawn_blocking(move || {
        store
            .set_last_test_url(&url)
            .map_err(|message| IpcError::new("settings", message))
    })
    .await??;
    Ok(result)
}

fn normalized_test_url(raw: &str) -> Result<String, IpcError> {
    let url = raw.trim().to_string();
    if url.is_empty() {
        return Err(IpcError::new("invalid_request", "test URL is empty"));
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Contract snapshot for the hand-written `ProbeResult` interface in
    /// `gui/src/types.ts`: serde emits snake_case field names.
    #[test]
    fn probe_result_serializes_snake_case_keys() {
        let probe = httpc_core::facade::run::ProbeResult {
            success: true,
            status_code: Some(200),
            latency_ms: 12,
            error: None,
            error_kind: None,
        };
        let json = serde_json::to_value(&probe).unwrap();
        let keys: Vec<&str> = json
            .as_object()
            .expect("ProbeResult is an object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            vec![
                "error",
                "error_kind",
                "latency_ms",
                "status_code",
                "success"
            ]
        );
    }

    #[test]
    fn normalized_test_url_trims_whitespace_and_rejects_empty() {
        assert_eq!(normalized_test_url("  https://x/  ").unwrap(), "https://x/");
        let error = normalized_test_url("   ").unwrap_err();
        assert_eq!(error.code, "invalid_request");
    }

    #[tokio::test]
    async fn save_settings_inner_persists_the_draft() {
        let dir = crate::commands::test_support::temp_workspace("settings-save");
        let store = SettingsStore::open(dir.join("settings.toml"));
        let policy = PathPolicy::default();
        let draft = AppSettings {
            font_size: 17,
            ..Default::default()
        };

        save_settings_inner(draft, store.clone(), &policy)
            .await
            .expect("save");

        assert_eq!(store.snapshot().font_size, 17);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn save_settings_inner_rejects_an_untrusted_absolute_output_dir() {
        let dir = crate::commands::test_support::temp_workspace("settings-deny");
        let outside = crate::commands::test_support::temp_workspace("settings-outside");
        let store = SettingsStore::open(dir.join("settings.toml"));
        let policy = PathPolicy::default();
        let draft = AppSettings {
            response_output: crate::settings::ResponseOutputSettings {
                dir: outside.to_string_lossy().into_owned(),
                ..Default::default()
            },
            ..Default::default()
        };

        let error = save_settings_inner(draft, store, &policy)
            .await
            .expect_err("outside output dir must be rejected");
        assert_eq!(error.code, "file_access_denied");

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    /// Serve one HTTP/1.1 response per status line, then stop.
    fn serve_statuses(statuses: Vec<&'static str>) -> (u16, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind probe server");
        let port = listener.local_addr().expect("local addr").port();
        let handle = std::thread::spawn(move || {
            for status in statuses {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let response =
                    format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(response.as_bytes());
            }
        });
        (port, handle)
    }

    fn direct_draft() -> AppSettings {
        AppSettings {
            proxy: crate::settings::ProxySettings {
                mode: crate::settings::ProxyMode::Direct,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn test_connection_inner_probes_with_the_draft_and_saves_the_url() {
        let dir = crate::commands::test_support::temp_workspace("probe");
        let (port, server) = serve_statuses(vec!["200 OK", "500 Server Error"]);
        let store = SettingsStore::open(dir.join("settings.toml"));
        let url = format!("http://127.0.0.1:{port}/");

        let result = test_connection_inner(url.clone(), direct_draft(), store.clone())
            .await
            .expect("probe completes");
        assert!(result.success);
        assert_eq!(result.status_code, Some(200));
        assert_eq!(
            store.get().proxy.last_test_url.as_deref(),
            Some(url.as_str()),
            "the URL is persisted even before saving"
        );

        // A non-2xx response is a probe failure, not an IPC error, and the
        // URL still echoes back next time.
        let result = test_connection_inner(url.clone(), direct_draft(), store.clone())
            .await
            .expect("probe completes");
        assert!(!result.success);
        assert_eq!(result.status_code, Some(500));
        assert_eq!(result.error_kind.as_deref(), Some("http_error"));
        assert_eq!(
            store.get().proxy.last_test_url.as_deref(),
            Some(url.as_str())
        );

        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_connection_inner_rejects_an_empty_url_before_probing() {
        let dir = crate::commands::test_support::temp_workspace("probe-empty");
        let store = SettingsStore::open(dir.join("settings.toml"));
        let error = test_connection_inner("   ".to_string(), direct_draft(), store.clone())
            .await
            .expect_err("an empty URL is rejected");
        assert_eq!(error.code, "invalid_request");
        assert!(store.get().proxy.last_test_url.is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
