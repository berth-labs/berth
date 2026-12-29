mod commands;
mod state;

use state::AppState;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let state = AppState::new().map_err(|error| -> Box<dyn std::error::Error> {
                Box::new(std::io::Error::new(std::io::ErrorKind::Other, error.to_string()))
            })?;
            app.manage(state);
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_title("Berth");
            }
            if let Ok(menu) = tauri::menu::Menu::default(app.handle()) {
                let _ = app.set_menu(menu);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_status,
            commands::bootstrap_app,
            commands::get_preferences,
            commands::save_preferences,
            commands::list_installations,
            commands::refresh_index,
            commands::get_index_health,
            commands::start_context_index,
            commands::stop_context_index,
            commands::restart_context_index,
            commands::reindex_context_index,
            commands::projects_list,
            commands::sessions_query,
            commands::session_bundle,
            commands::read_session_page,
            commands::resume_session,
            commands::reveal_path,
            commands::pick_path,
            commands::context_files_list,
            commands::context_preview,
            commands::context_copy,
            commands::migration_overview,
            commands::migration_plan,
            commands::migration_execute,
            commands::migration_verify_existing,
            commands::migration_job_details,
            commands::migration_restore,
            commands::mcp_catalog,
            commands::mcp_set_enabled,
            commands::mcp_import,
            commands::skills_catalog,
            commands::skill_set_enabled,
            commands::skills_migrate_preview,
            commands::skills_migrate,
            commands::app_info
        ])
        .run(tauri::generate_context!())
        .expect("error while running Berth");
}
