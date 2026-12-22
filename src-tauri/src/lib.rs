mod commands;
mod state;

use tauri::Manager;

use state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            // In-app updates: the updater fetches latest.json from the GitHub release,
            // checks its signature, installs it; the process plugin relaunches.
            #[cfg(desktop)]
            {
                app.handle()
                    .plugin(tauri_plugin_updater::Builder::new().build())?;
                app.handle().plugin(tauri_plugin_process::init())?;
            }
            let sync_state_path = app
                .path()
                .app_data_dir()
                .ok()
                .map(|dir| dir.join("sync-state.json"))
                .or_else(slate_core::paths::default_sync_state_path)
                .ok_or("failed to resolve app data directory")?;
            let app_state = AppState::new(sync_state_path).map_err(|e| e.to_string())?;
            app.manage(app_state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::env::env_check,
            commands::env::env_install_skills,
            commands::store::store_scan,
            commands::store::store_create_group,
            commands::store::store_rename_group,
            commands::store::store_move_skill,
            commands::store::store_trash_item,
            commands::store::skill_file_tree,
            commands::store::skill_read_file,
            commands::store::skill_write_file,
            commands::slates::slates_list,
            commands::slates::slates_create,
            commands::slates::slates_rename,
            commands::slates::slates_delete,
            commands::slates::slates_add_skills,
            commands::slates::slates_remove_skill,
            commands::slates::global_get,
            commands::slates::global_add_skills,
            commands::slates::global_remove_skill,
            commands::sync::project_list,
            commands::sync::project_bind,
            commands::sync::project_unbind,
            commands::sync::project_update_config,
            commands::sync::project_relocate,
            commands::sync::project_plan_sync,
            commands::sync::project_execute_sync,
            commands::sync::global_summary,
            commands::sync::global_update_config,
            commands::sync::global_plan_sync,
            commands::sync::global_execute_sync,
            commands::sync::global_unmanaged_list,
            commands::sync::global_migrate_skills,
            commands::sync::global_remove_unmanaged,
            commands::import::import_parse_input,
            commands::import::import_local_plan,
            commands::import::import_local_execute,
            commands::import::import_git_plan,
            commands::import::import_git_execute,
            commands::backup::backup_status,
            commands::backup::backup_connect,
            commands::backup::backup_changes,
            commands::backup::backup_diff,
            commands::backup::backup_run,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Slate");
}
