mod commands;
mod output_paths;
mod path_policy;
mod security;
mod settings;
mod trash_ops;
mod watcher;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(security::navigation_guard())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(watcher::WorkspaceWatchState::default())
        .manage(trash_ops::DeleteStacks::default())
        .manage(path_policy::PathPolicy::default())
        .setup(|app| {
            use tauri::Manager;
            // `<app_config_dir>/settings.toml` — the single source of
            // truth for run/scan/completion behavior.
            let dir = app.path().app_config_dir()?;
            app.manage(settings::SettingsStore::open(dir.join("settings.toml")));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::open_file,
            commands::pick_file,
            commands::pick_directory,
            commands::pick_workspace_root,
            commands::remove_workspace_root,
            commands::migrate_workspace_roots,
            commands::list_requests,
            commands::requests_in_file,
            commands::diagnostics,
            commands::completions,
            commands::run,
            commands::resolve_request,
            commands::run_script,
            commands::index_response_refs,
            commands::read_file,
            commands::save_file,
            commands::clear_script_cache,
            commands::create_file,
            commands::scan_workspace,
            commands::list_workspace_dirs,
            commands::jump_variable,
            commands::jump_file_reference,
            commands::get_settings,
            commands::system_locale,
            commands::save_settings,
            commands::test_connection,
            commands::effective_proxy,
            commands::load_history,
            commands::save_history,
            watcher::watch_workspace,
            trash_ops::delete_paths,
            trash_ops::undo_delete,
            trash_ops::redo_delete,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
