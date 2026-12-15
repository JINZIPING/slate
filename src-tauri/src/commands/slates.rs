use std::path::Path;
use std::sync::Arc;

use tauri::State;

use slate_core::error::{CoreError, CoreResult};
use slate_core::slates::{self, ConfigState, Slate};
use slate_core::sync_engine;

use crate::state::AppState;

fn load_or_empty_from(config_path: &Path) -> CoreResult<Vec<Slate>> {
    match slates::load_slates(config_path) {
        ConfigState::Missing => Ok(Vec::new()),
        ConfigState::Loaded(list) => Ok(list),
        ConfigState::Invalid(msg) => Err(CoreError::Config(msg)),
    }
}

#[tauri::command]
pub fn slates_list(state: State<'_, AppState>) -> ConfigState {
    slates::load_slates(&state.paths.config())
}

#[tauri::command]
pub fn slates_create(state: State<'_, AppState>, name: Option<String>) -> CoreResult<Slate> {
    let config_path = state.paths.config();
    let mut list = load_or_empty_from(&config_path)?;
    let final_name = match name {
        Some(raw) => slates::validate_slate_name(&raw, &list, None)?,
        None => slates::untitled_name(&list),
    };
    let created = Slate {
        name: final_name,
        skills: Vec::new(),
    };
    list.push(created.clone());
    slates::save_slates(&config_path, &list)?;
    Ok(created)
}

#[tauri::command]
pub async fn slates_rename(
    state: State<'_, AppState>,
    old_name: String,
    new_name: String,
) -> CoreResult<Slate> {
    let config_path = state.paths.config();
    let sync_state_path = state.sync_state_path.clone();
    let sync_lock = Arc::clone(&state.sync_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = sync_lock
            .lock()
            .map_err(|_| CoreError::Io("Sync state lock poisoned.".to_string()))?;
        let mut list = load_or_empty_from(&config_path)?;
        let idx = list
            .iter()
            .position(|s| s.name.eq_ignore_ascii_case(&old_name))
            .ok_or_else(|| CoreError::NotFound(format!("Slate \"{old_name}\" not found.")))?;
        let validated = slates::validate_slate_name(&new_name, &list, Some(idx))?;
        list[idx].name = validated;
        let updated = list[idx].clone();
        slates::save_slates(&config_path, &list)?;
        sync_engine::rename_slate_bindings(&sync_state_path, &old_name, &updated.name)?;
        Ok(updated)
    })
    .await
    .map_err(|err| CoreError::Io(format!("Slate rename task failed: {err}")))?
}

#[tauri::command]
pub async fn slates_delete(state: State<'_, AppState>, name: String) -> CoreResult<()> {
    let config_path = state.paths.config();
    let sync_state_path = state.sync_state_path.clone();
    let sync_lock = Arc::clone(&state.sync_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = sync_lock
            .lock()
            .map_err(|_| CoreError::Io("Sync state lock poisoned.".to_string()))?;
        let mut list = load_or_empty_from(&config_path)?;
        let before = list.len();
        list.retain(|s| !s.name.eq_ignore_ascii_case(&name));
        if list.len() == before {
            return Err(CoreError::NotFound(format!("Slate \"{name}\" not found.")));
        }
        slates::save_slates(&config_path, &list)?;
        sync_engine::delete_slate_bindings(&sync_state_path, &name)?;
        Ok(())
    })
    .await
    .map_err(|err| CoreError::Io(format!("Slate delete task failed: {err}")))?
}

#[tauri::command]
pub fn slates_add_skills(
    state: State<'_, AppState>,
    name: String,
    skills: Vec<String>,
) -> CoreResult<Slate> {
    let config_path = state.paths.config();
    let mut list = load_or_empty_from(&config_path)?;
    let idx = list
        .iter()
        .position(|s| s.name.eq_ignore_ascii_case(&name))
        .ok_or_else(|| CoreError::NotFound(format!("Slate \"{name}\" not found.")))?;
    list[idx] = slates::adding_skills(&list[idx], &skills);
    let updated = list[idx].clone();
    slates::save_slates(&config_path, &list)?;
    Ok(updated)
}

#[tauri::command]
pub fn slates_remove_skill(
    state: State<'_, AppState>,
    name: String,
    skill: String,
) -> CoreResult<Slate> {
    let config_path = state.paths.config();
    let mut list = load_or_empty_from(&config_path)?;
    let idx = list
        .iter()
        .position(|s| s.name.eq_ignore_ascii_case(&name))
        .ok_or_else(|| CoreError::NotFound(format!("Slate \"{name}\" not found.")))?;
    list[idx] = slates::removing_skill(&list[idx], &skill);
    let updated = list[idx].clone();
    slates::save_slates(&config_path, &list)?;
    Ok(updated)
}
