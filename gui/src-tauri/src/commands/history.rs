//! Request-history store: raw JSON moved between backend and UI.

use super::ipc::IpcError;
use super::system::app_config_dir;

const MAX_HISTORY_BYTES: u64 = 64 * 1024 * 1024;

/// `<app_config_dir>/history.json` — the request-history panel's store,
/// as a raw JSON string. The schema is owned by the frontend (`RunResult`
/// has no `Deserialize`), so Rust only moves bytes; a missing file is an
/// empty history, not an error.
#[tauri::command]
pub async fn load_history(app: tauri::AppHandle) -> Result<String, IpcError> {
    tokio::task::spawn_blocking(move || -> Result<String, IpcError> {
        let path = app_config_dir(&app)?.join("history.json");
        match httpc_core::facade::fs::read_to_string_capped(&path, MAX_HISTORY_BYTES) {
            Ok(text) => Ok(text),
            Err(error) if error.is_not_found() => Ok("[]".to_string()),
            Err(error) => Err(error.into()),
        }
    })
    .await?
}

/// Persist the whole history via temp-file + rename: a crash mid-write
/// leaves the previous `history.json` intact instead of a torn file.
#[tauri::command]
pub async fn save_history(app: tauri::AppHandle, contents: String) -> Result<(), IpcError> {
    if contents.len() as u64 > MAX_HISTORY_BYTES {
        return Err(IpcError::new(
            "too_large",
            format!(
                "history is too large ({} bytes; limit {} bytes)",
                contents.len(),
                MAX_HISTORY_BYTES
            ),
        ));
    }
    tokio::task::spawn_blocking(move || -> Result<(), IpcError> {
        let dir = app_config_dir(&app)?;
        std::fs::create_dir_all(&dir)?;
        httpc_core::facade::fs::write_atomic(&dir.join("history.json"), contents.as_bytes())?;
        Ok(())
    })
    .await?
}
