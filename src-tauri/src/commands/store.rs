use std::sync::Arc;

use tauri::State;

use slate_core::editor;
use slate_core::error::{CoreError, CoreResult};
use slate_core::paths::from_posix_subpath;
use slate_core::slates::{self, SlatesConfigState};
use slate_core::store::{self, FileNode, StoreSnapshot};

use crate::state::AppState;

#[tauri::command]
pub fn store_scan(state: State<'_, AppState>) -> StoreSnapshot {
    store::scan_store(state.paths.store())
}

#[tauri::command]
pub fn store_create_group(state: State<'_, AppState>, name: String) -> CoreResult<String> {
    store::create_group(state.paths.store(), &name)
}

#[tauri::command]
pub async fn store_rename_group(
    state: State<'_, AppState>,
    old_name: String,
    new_name: String,
) -> CoreResult<String> {
    let store_root = state.paths.store().to_path_buf();
    let config_path = state.paths.config();
    let config_lock = Arc::clone(&state.config_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _config_guard = config_lock
            .lock()
            .map_err(|_| CoreError::Io("Config lock poisoned.".to_string()))?;
        let renamed = store::rename_group(&store_root, &old_name, &new_name)?;
        if let SlatesConfigState::Loaded(current) = slates::load_slates_config(&config_path) {
            let updated = slates::moving_folder_in_config(&old_name, &renamed, &current);
            slates::save_slates_config(&config_path, &updated)?;
        }
        Ok(renamed)
    })
    .await
    .map_err(|err| CoreError::Io(format!("Rename group task failed: {err}")))?
}

#[tauri::command]
pub async fn store_move_skill(
    state: State<'_, AppState>,
    skill_store_path: String,
    target_group: Option<String>,
) -> CoreResult<String> {
    let store_root = state.paths.store().to_path_buf();
    let config_path = state.paths.config();
    let config_lock = Arc::clone(&state.config_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _config_guard = config_lock
            .lock()
            .map_err(|_| CoreError::Io("Config lock poisoned.".to_string()))?;
        let new_path = store::move_skill(&store_root, &skill_store_path, target_group.as_deref())?;
        if let SlatesConfigState::Loaded(current) = slates::load_slates_config(&config_path) {
            let updated = slates::moving_folder_in_config(&skill_store_path, &new_path, &current);
            slates::save_slates_config(&config_path, &updated)?;
        }
        Ok(new_path)
    })
    .await
    .map_err(|err| CoreError::Io(format!("Move skill task failed: {err}")))?
}

#[tauri::command]
pub fn store_trash_item(state: State<'_, AppState>, entry_store_path: String) -> CoreResult<()> {
    store::trash_store_entry(state.paths.store(), &entry_store_path)
}

#[tauri::command]
pub fn skill_file_tree(
    state: State<'_, AppState>,
    skill_store_path: String,
) -> CoreResult<Vec<FileNode>> {
    let dir = from_posix_subpath(state.paths.store(), &skill_store_path);
    store::file_tree(&dir)
}

#[tauri::command]
pub fn skill_read_file(
    state: State<'_, AppState>,
    skill_store_path: String,
    rel_path: String,
) -> CoreResult<String> {
    let dir = from_posix_subpath(state.paths.store(), &skill_store_path);
    editor::read_skill_file(&dir, &rel_path)
}

#[tauri::command]
pub fn skill_write_file(
    state: State<'_, AppState>,
    skill_store_path: String,
    rel_path: String,
    content: String,
) -> CoreResult<String> {
    let dir = from_posix_subpath(state.paths.store(), &skill_store_path);
    editor::write_skill_file(&dir, &rel_path, &content)?;
    editor::compute_skill_hash(&dir)
}
