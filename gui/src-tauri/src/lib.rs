mod commands;
mod context_cache;
mod header_rules_cache;
mod output_paths;
mod path_policy;
mod proxy_cache;
mod roots;
mod security;
mod settings;
mod trash_ops;
mod watcher;

use tauri::{Emitter, Manager};

/// Payload of the `single-instance` event emitted to the webview when the
/// user launches the app again. `args` is the full `std::env::args()` of the
/// second process (argv[0] is its executable path). Nothing listens to this
/// event yet; it is the hand-off point for opening files from the CLI later.
#[derive(Clone, serde::Serialize)]
struct SingleInstancePayload {
    args: Vec<String>,
    cwd: String,
}

/// Surface the running window. Returns an error the caller can log instead of
/// silently ignoring a window that stayed behind other apps.
fn focus_main_window(app: &tauri::AppHandle) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window("main") else {
        log::warn!("single-instance: no `main` window to focus");
        return Ok(());
    };
    window
        .unminimize()
        .and_then(|()| window.show())
        .and_then(|()| window.set_focus())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be the first plugin: a second launch has to exit before any
        // other plugin opens files, sockets or shared state. The callback
        // runs in the *first* instance after it received the second one's
        // argv/cwd; the second process is already gone, so its own startup
        // is never logged — this line is the only trace.
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            log::info!("second instance exited after forwarding args {argv:?} (cwd {cwd})");
            if let Err(err) = focus_main_window(app) {
                log::warn!("single-instance: failed to surface the main window: {err}");
            }
            if let Err(err) = app.emit("single-instance", SingleInstancePayload { args: argv, cwd })
            {
                log::warn!("single-instance: failed to emit event: {err}");
            }
        }))
        // Logging next so everything registered later can log during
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
        .manage(header_rules_cache::HeaderRulesCache::default())
        .manage(proxy_cache::ProxyCache::default())
        .manage(commands::execution::ScriptGlobalsState::default())
        .manage(commands::execution::LiveStreamsState::default())
        .setup(|app| {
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
            commands::editor::analyze_buffer,
            commands::editor::completions,
            commands::execution::run,
            commands::execution::script_globals,
            commands::execution::stream_send,
            commands::execution::stream_close,
            commands::execution::stream_close_all,
            commands::editor::resolve_request,
            commands::editor::preview_inherited_headers,
            commands::execution::run_script,
            commands::file_io::index_response_refs,
            commands::file_io::read_file,
            commands::file_io::save_file,
            commands::system::clear_script_cache,
            commands::file_io::create_file,
            commands::workspace::scan_workspace,
            commands::workspace::list_workspace_dirs,
            commands::editor::jump_variable,
            commands::editor::variable_environments,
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
