mod commands;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::open_file,
            commands::list_requests,
            commands::diagnostics,
            commands::completions,
            commands::run,
            commands::save_file,
            commands::scan_workspace,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
