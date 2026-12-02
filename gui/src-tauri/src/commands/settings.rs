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
    validate_output_changes(&store.snapshot(), &settings, &store, &policy)?;
    let store = store.inner().clone();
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
    let url = test_url.trim().to_string();
    if url.is_empty() {
        return Err(IpcError::new("invalid_request", "test URL is empty"));
    }
    let options = draft.exec_options();
    let result = httpc_core::facade::run::probe_connection(&url, &options).await;
    let store = store.inner().clone();
    tokio::task::spawn_blocking(move || {
        store
            .set_last_test_url(&url)
            .map_err(|message| IpcError::new("settings", message))
    })
    .await??;
    Ok(result)
}
