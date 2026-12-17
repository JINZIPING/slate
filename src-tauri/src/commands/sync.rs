use std::path::Path;
use std::sync::Arc;

use tauri::State;

use slate_core::error::{CoreError, CoreResult};
use slate_core::global_skills::{
    self, MigrateGlobalSkillItem, MigrateGlobalSkillsResult, UnmanagedGlobalSkill,
};
use slate_core::importer::ImportChoice;
use slate_core::slates::{self, ConfigState, Slate};
use slate_core::sync_engine::{
    self, GlobalBinding, GlobalSummary, GlobalSyncPlan, GlobalSyncResult, ProjectBinding,
    ProjectSummary, SyncMode, SyncPlan, SyncResult,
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

#[tauri::command]
pub fn global_summary(state: State<'_, AppState>) -> CoreResult<GlobalSummary> {
    let global_slate = slates::load_global_slate(&state.paths.config())?;
    let sync_state = sync_engine::load_sync_state(&state.sync_state_path)?;
    Ok(sync_engine::summarize_global(
        &sync_state,
        &global_slate,
        state.paths.store(),
    ))
}

#[tauri::command]
pub async fn global_update_config(
    state: State<'_, AppState>,
    agents: Vec<String>,
) -> CoreResult<GlobalBinding> {
    let sync_state_path = state.sync_state_path.clone();
    let sync_lock = Arc::clone(&state.sync_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = sync_lock
            .lock()
            .map_err(|_| CoreError::Io("Sync state lock poisoned.".to_string()))?;
        sync_engine::update_global_config(&sync_state_path, agents)
    })
    .await
    .map_err(|err| CoreError::Io(format!("Global config update task failed: {err}")))?
}

#[tauri::command]
pub fn global_plan_sync(state: State<'_, AppState>) -> CoreResult<GlobalSyncPlan> {
    let global_slate = slates::load_global_slate(&state.paths.config())?;
    let sync_state = sync_engine::load_sync_state(&state.sync_state_path)?;
    let binding = sync_state.global.unwrap_or_default();
    sync_engine::plan_global_sync(&binding, &global_slate, state.paths.store())
}

#[tauri::command]
pub async fn global_execute_sync(
    state: State<'_, AppState>,
    plan: GlobalSyncPlan,
) -> CoreResult<GlobalSyncResult> {
    let sync_state_path = state.sync_state_path.clone();
    let store_root = state.paths.store().to_path_buf();
    let runner = state.runner.clone();
    let sync_lock = Arc::clone(&state.sync_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = sync_lock
            .lock()
            .map_err(|_| CoreError::Io("Sync state lock poisoned.".to_string()))?;
        sync_engine::execute_global_sync(&sync_state_path, &store_root, &plan, &runner)
    })
    .await
    .map_err(|err| CoreError::Io(format!("Global sync task failed: {err}")))?
}

#[tauri::command]
pub fn global_unmanaged_list(state: State<'_, AppState>) -> CoreResult<Vec<UnmanagedGlobalSkill>> {
    global_skills::scan_unmanaged_global_skills(
        state.paths.store(),
        &state.paths.config(),
        &state.sync_state_path,
    )
}

#[tauri::command]
pub async fn global_migrate_skills(
    state: State<'_, AppState>,
    items: Vec<MigrateGlobalSkillItem>,
    target_group: Option<String>,
    conflict_choice: ImportChoice,
    add_to_global: bool,
    agents: Option<Vec<String>>,
) -> CoreResult<MigrateGlobalSkillsResult> {
    let store_root = state.paths.store().to_path_buf();
    let config_path = state.paths.config();
    let sync_state_path = state.sync_state_path.clone();
    let runner = state.runner.clone();
    let config_lock = Arc::clone(&state.config_lock);
    let sync_lock = Arc::clone(&state.sync_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _config_guard = config_lock
            .lock()
            .map_err(|_| CoreError::Io("Config lock poisoned.".to_string()))?;
        let _sync_guard = sync_lock
            .lock()
            .map_err(|_| CoreError::Io("Sync state lock poisoned.".to_string()))?;
        global_skills::migrate_global_skills_for_agents(
            &store_root,
            &config_path,
            &sync_state_path,
            &items,
            target_group.as_deref(),
            conflict_choice,
            add_to_global,
            agents.as_deref(),
            &runner,
        )
    })
    .await
    .map_err(|err| CoreError::Io(format!("Global migrate skills task failed: {err}")))?
}

#[tauri::command]
pub async fn global_remove_unmanaged(
    state: State<'_, AppState>,
    real_path: String,
) -> CoreResult<()> {
    let store_root = state.paths.store().to_path_buf();
    let config_path = state.paths.config();
    let sync_state_path = state.sync_state_path.clone();
    let runner = state.runner.clone();
    let config_lock = Arc::clone(&state.config_lock);
    let sync_lock = Arc::clone(&state.sync_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _config_guard = config_lock
            .lock()
            .map_err(|_| CoreError::Io("Config lock poisoned.".to_string()))?;
        let _sync_guard = sync_lock
            .lock()
            .map_err(|_| CoreError::Io("Sync state lock poisoned.".to_string()))?;
        global_skills::remove_unmanaged_global_skill(
            &store_root,
            &config_path,
            &sync_state_path,
            &runner,
            &real_path,
        )
    })
    .await
    .map_err(|err| CoreError::Io(format!("Global remove unmanaged task failed: {err}")))?
}
