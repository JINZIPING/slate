use tauri::State;

use slate_core::editor;
use slate_core::error::CoreResult;
use slate_core::paths::from_posix_subpath;
use slate_core::slates::{self, ConfigState};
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
pub fn store_rename_group(
    state: State<'_, AppState>,
    old_name: String,
    new_name: String,
) -> CoreResult<String> {
    let renamed = store::rename_group(state.paths.store(), &old_name, &new_name)?;
    if let ConfigState::Loaded(current) = slates::load_slates(&state.paths.config()) {
        let updated = slates::moving_folder(&old_name, &renamed, &current);
        slates::save_slates(&state.paths.config(), &updated)?;
    }
    Ok(renamed)
}

#[tauri::command]
pub fn store_move_skill(
    state: State<'_, AppState>,
    skill_store_path: String,
    target_group: Option<String>,
) -> CoreResult<String> {
    let new_path = store::move_skill(
        state.paths.store(),
        &skill_store_path,
        target_group.as_deref(),
    )?;
    if let ConfigState::Loaded(current) = slates::load_slates(&state.paths.config()) {
        let updated = slates::moving_folder(&skill_store_path, &new_path, &current);
        slates::save_slates(&state.paths.config(), &updated)?;
    }
    Ok(new_path)
}

#[tauri::command]
pub fn store_trash_item(
    state: State<'_, AppState>,
    entry_store_path: String,
) -> CoreResult<()> {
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
