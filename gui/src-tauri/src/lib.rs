mod commands;
mod context_cache;
mod output_paths;
mod path_policy;
mod proxy_cache;
mod security;
mod settings;
mod trash_ops;
mod watcher;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Logging first so everything registered later can log during
        // setup. stdout keeps `tauri dev` readable; the log-dir target is
        // bounded (one 5 MiB file) so long sessions cannot fill the disk.
        .plugin(
            tauri_plugin_log::Builder::new()
                .targets([
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout),
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::LogDir {
                        file_name: Some("httpc".into()),
                    }),
                ])
                .level(log::LevelFilter::Info)
                .timezone_strategy(tauri_plugin_log::TimezoneStrategy::UseLocal)
                .max_file_size(5 * 1024 * 1024)
                .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepOne)
                .build(),
        )
        .plugin(security::navigation_guard())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(watcher::WorkspaceWatchState::default())
        .manage(trash_ops::DeleteStacks::default())
        .manage(path_policy::PathPolicy::default())
        .manage(context_cache::ContextCache::default())
        .manage(proxy_cache::ProxyCache::default())
        .setup(|app| {
            use tauri::Manager;
            // `<app_config_dir>/settings.toml` — the single source of
            // truth for run/scan/completion behavior.
            let dir = app.path().app_config_dir()?;
            app.manage(settings::SettingsStore::open(dir.join("settings.toml")));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::file_io::open_file,
            commands::workspace::pick_file,
            commands::workspace::pick_directory,
            commands::workspace::pick_workspace_root,
            commands::workspace::remove_workspace_root,
            commands::workspace::migrate_workspace_roots,
            commands::editor::list_requests,
            commands::editor::requests_in_file,
            commands::editor::diagnostics,
            commands::editor::completions,
            commands::execution::run,
            commands::editor::resolve_request,
            commands::execution::run_script,
            commands::file_io::index_response_refs,
            commands::file_io::read_file,
            commands::file_io::save_file,
            commands::system::clear_script_cache,
            commands::file_io::create_file,
            commands::workspace::scan_workspace,
            commands::workspace::list_workspace_dirs,
            commands::editor::jump_variable,
            commands::editor::jump_file_reference,
            commands::settings::get_settings,
            commands::system::system_locale,
            commands::settings::save_settings,
            commands::settings::test_connection,
            commands::system::effective_proxy,
            commands::history::load_history,
            commands::history::save_history,
            watcher::watch_workspace,
            trash_ops::delete_paths,
            trash_ops::undo_delete,
            trash_ops::redo_delete,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
