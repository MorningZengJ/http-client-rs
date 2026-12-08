//! App paths, locale/proxy readouts, and the interceptor script cache.

use std::path::PathBuf;

use crate::proxy_cache::ProxyCache;
use crate::settings::SettingsStore;

use super::ipc::IpcError;

/// `<app_cache_dir>/httpc-script-cache` — disk cache for interceptor
/// online modules and stripped TS output (shared by `run` and
/// `clear_script_cache` so both always target the same directory).
pub(super) fn script_cache_dir(app: &tauri::AppHandle) -> Result<PathBuf, IpcError> {
    use tauri::Manager;
    Ok(app
        .path()
        .app_cache_dir()
        .map_err(IpcError::from)?
        .join("httpc-script-cache"))
}

/// `<app_config_dir>` — shared by the history store and the settings file.
pub(super) fn app_config_dir(app: &tauri::AppHandle) -> Result<PathBuf, IpcError> {
    use tauri::Manager;
    app.path().app_config_dir().map_err(IpcError::from)
}

/// Wipe the interceptor script cache (downloaded online modules and
/// stripped TS output) — the "clear cache" button in settings. The
/// daily marker is reset too, so the next run starts a fresh day.
#[tauri::command]
pub async fn clear_script_cache(app: tauri::AppHandle) -> Result<(), IpcError> {
    let dir = script_cache_dir(&app)?;
    clear_script_cache_at(dir).await
}

async fn clear_script_cache_at(dir: PathBuf) -> Result<(), IpcError> {
    tokio::task::spawn_blocking(move || {
        httpc_core::facade::intercept::clear_script_cache(&dir).map_err(IpcError::from)
    })
    .await?
}

/// OS locale as a BCP-47 tag (e.g. `zh-CN`); the frontend uses it when
/// the persisted UI language is `auto`. `None` when the platform cannot
/// report one — the frontend then falls back to the webview language.
#[tauri::command]
pub fn system_locale() -> Option<String> {
    sys_locale::get_locale()
}

/// The proxy URL the saved settings actually resolve to (status bar
/// readout); `None` when traffic goes out directly or follows the
/// shell environment. The Windows registry read runs off the main
/// thread.
#[tauri::command]
pub async fn effective_proxy(
    settings: tauri::State<'_, SettingsStore>,
    cache: tauri::State<'_, ProxyCache>,
) -> Result<Option<String>, IpcError> {
    let options = settings.snapshot().exec_options();
    let cache = cache.inner().clone();
    let proxy = tokio::task::spawn_blocking(move || cache.effective(&options.proxy))
        .await
        .ok()
        .flatten();
    Ok(proxy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::test_support::temp_workspace;

    #[tokio::test]
    async fn clear_script_cache_removes_cached_modules_and_keeps_the_root() {
        let dir = temp_workspace("script-cache");
        std::fs::create_dir_all(dir.join("modules")).unwrap();
        std::fs::write(dir.join("modules/a.js"), "x").unwrap();
        std::fs::create_dir_all(dir.join("ts")).unwrap();
        std::fs::write(dir.join("ts/b.js"), "y").unwrap();

        clear_script_cache_at(dir.clone()).await.unwrap();

        assert!(!dir.join("modules").exists());
        assert!(!dir.join("ts").exists());
        assert!(dir.exists());
        assert!(dir.join("last-cleared").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
