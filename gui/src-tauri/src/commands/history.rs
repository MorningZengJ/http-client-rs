//! Request-history store: raw JSON moved between backend and UI.

use std::path::PathBuf;

use super::ipc::IpcError;
use super::system::app_config_dir;

const MAX_HISTORY_BYTES: u64 = 64 * 1024 * 1024;

/// `<app_config_dir>/history.json` — the request-history panel's store,
/// as a raw JSON string. The schema is owned by the frontend (`RunResult`
/// has no `Deserialize`), so Rust only moves bytes; a missing file is an
/// empty history, not an error.
#[tauri::command]
pub async fn load_history(app: tauri::AppHandle) -> Result<String, IpcError> {
    let path = app_config_dir(&app)?.join("history.json");
    load_history_at(path).await
}

async fn load_history_at(path: PathBuf) -> Result<String, IpcError> {
    tokio::task::spawn_blocking(move || -> Result<String, IpcError> {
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
    let path = app_config_dir(&app)?.join("history.json");
    save_history_at(path, contents).await
}

async fn save_history_at(path: PathBuf, contents: String) -> Result<(), IpcError> {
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
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir)?;
        }
        httpc_core::facade::fs::write_atomic(&path, contents.as_bytes())?;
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
    async fn load_missing_history_is_an_empty_array() {
        let dir = temp_workspace("history-missing");
        let loaded = load_history_at(dir.join("history.json")).await.unwrap();
        assert_eq!(loaded, "[]");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn save_then_load_roundtrips() {
        let dir = temp_workspace("history-roundtrip");
        let path = dir.join("history.json");
        save_history_at(path.clone(), r#"[{"id":"a"}]"#.to_string())
            .await
            .unwrap();
        assert_eq!(load_history_at(path).await.unwrap(), r#"[{"id":"a"}]"#);
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn save_creates_the_parent_directory_and_overwrites() {
        let dir = temp_workspace("history-nested");
        let path = dir.join("nested/dir/history.json");
        save_history_at(path.clone(), "[]".to_string())
            .await
            .unwrap();
        save_history_at(path.clone(), r#"[{"id":"b"}]"#.to_string())
            .await
            .unwrap();
        assert_eq!(load_history_at(path).await.unwrap(), r#"[{"id":"b"}]"#);
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn invalid_utf8_history_is_an_error_not_empty() {
        let dir = temp_workspace("history-utf8");
        let path = dir.join("history.json");
        fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        let error = load_history_at(path).await.unwrap_err();
        assert!(!error.code.is_empty(), "{error:?}");
        let _ = fs::remove_dir_all(&dir);
    }
}
