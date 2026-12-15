use std::path::Path;
use std::sync::Arc;

use tauri::State;

use slate_core::error::{CoreError, CoreResult};
use slate_core::slates::{self, ConfigState, Slate};
use slate_core::sync_engine::{
    self, ProjectBinding, ProjectSummary, SyncMode, SyncPlan, SyncResult,
};

use crate::state::AppState;

fn load_slate_by_name_from(config_path: &Path, name: &str) -> CoreResult<Slate> {
    let list = match slates::load_slates(config_path) {
        ConfigState::Missing => Vec::new(),
        ConfigState::Loaded(list) => list,
        ConfigState::Invalid(msg) => return Err(CoreError::Config(msg)),
    };
    let key = name.trim().to_lowercase();
    list.into_iter()
        .find(|s| s.key() == key)
        .ok_or_else(|| CoreError::NotFound(format!("Slate \"{name}\" not found.")))
}

#[tauri::command]
pub fn project_list(
    state: State<'_, AppState>,
    slate_name: String,
) -> CoreResult<Vec<ProjectSummary>> {
    let slate = load_slate_by_name_from(&state.paths.config(), &slate_name)?;
    let sync_state = sync_engine::load_sync_state(&state.sync_state_path)?;
    Ok(sync_engine::summarize_projects(
        &sync_state,
        &slate,
        state.paths.store(),
    ))
}

#[tauri::command]
pub async fn project_bind(
    state: State<'_, AppState>,
    slate_name: String,
    project_path: String,
    agents: Vec<String>,
    sync_mode: Option<SyncMode>,
) -> CoreResult<ProjectBinding> {
    let config_path = state.paths.config();
    let store_root = state.paths.store().to_path_buf();
    let sync_state_path = state.sync_state_path.clone();
    let sync_lock = Arc::clone(&state.sync_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = sync_lock
            .lock()
            .map_err(|_| CoreError::Io("Sync state lock poisoned.".to_string()))?;
        let slate = load_slate_by_name_from(&config_path, &slate_name)?;
        sync_engine::bind_project(
            &sync_state_path,
            &store_root,
            &slate.name,
            Path::new(&project_path),
            agents,
            sync_mode.unwrap_or_default(),
        )
    })
    .await
    .map_err(|err| CoreError::Io(format!("Project bind task failed: {err}")))?
}

#[tauri::command]
pub async fn project_unbind(state: State<'_, AppState>, project_id: String) -> CoreResult<()> {
    let sync_state_path = state.sync_state_path.clone();
    let sync_lock = Arc::clone(&state.sync_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = sync_lock
            .lock()
            .map_err(|_| CoreError::Io("Sync state lock poisoned.".to_string()))?;
        sync_engine::unbind_project(&sync_state_path, &project_id)
    })
    .await
    .map_err(|err| CoreError::Io(format!("Project unbind task failed: {err}")))?
}

#[tauri::command]
pub async fn project_update_config(
    state: State<'_, AppState>,
    project_id: String,
    agents: Option<Vec<String>>,
    sync_mode: Option<SyncMode>,
) -> CoreResult<ProjectBinding> {
    let sync_state_path = state.sync_state_path.clone();
    let sync_lock = Arc::clone(&state.sync_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = sync_lock
            .lock()
            .map_err(|_| CoreError::Io("Sync state lock poisoned.".to_string()))?;
        sync_engine::update_project_config(&sync_state_path, &project_id, agents, sync_mode)
    })
    .await
    .map_err(|err| CoreError::Io(format!("Project config update task failed: {err}")))?
}

#[tauri::command]
pub async fn project_relocate(
    state: State<'_, AppState>,
    project_id: String,
    project_path: String,
) -> CoreResult<ProjectBinding> {
    let store_root = state.paths.store().to_path_buf();
    let sync_state_path = state.sync_state_path.clone();
    let sync_lock = Arc::clone(&state.sync_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = sync_lock
            .lock()
            .map_err(|_| CoreError::Io("Sync state lock poisoned.".to_string()))?;
        sync_engine::relocate_project(
            &sync_state_path,
            &store_root,
            &project_id,
            Path::new(&project_path),
        )
    })
    .await
    .map_err(|err| CoreError::Io(format!("Project relocate task failed: {err}")))?
}

#[tauri::command]
pub fn project_plan_sync(
    state: State<'_, AppState>,
    project_id: String,
    mode_override: Option<SyncMode>,
) -> CoreResult<SyncPlan> {
    let sync_state = sync_engine::load_sync_state(&state.sync_state_path)?;
    let binding = sync_state
        .projects
        .iter()
        .find(|b| b.id == project_id)
        .ok_or_else(|| {
            CoreError::NotFound(format!("Project binding \"{project_id}\" not found."))
        })?;
    let slate = load_slate_by_name_from(&state.paths.config(), &binding.slate_key)?;
    sync_engine::plan_sync(binding, &slate, state.paths.store(), mode_override)
}

#[tauri::command]
pub async fn project_execute_sync(
    state: State<'_, AppState>,
    project_id: String,
    plan: SyncPlan,
) -> CoreResult<SyncResult> {
    let sync_state_path = state.sync_state_path.clone();
    let store_root = state.paths.store().to_path_buf();
    let runner = state.runner.clone();
    let sync_lock = Arc::clone(&state.sync_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = sync_lock
            .lock()
            .map_err(|_| CoreError::Io("Sync state lock poisoned.".to_string()))?;
        sync_engine::execute_sync(&sync_state_path, &store_root, &project_id, &plan, &runner)
    })
    .await
    .map_err(|err| CoreError::Io(format!("Sync task failed: {err}")))?
}
