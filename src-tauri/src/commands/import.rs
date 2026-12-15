use std::path::PathBuf;

use tauri::State;

use slate_core::error::{CoreError, CoreResult};
use slate_core::importer::{
    self, ImportChoice, ImportPlan, ImportResult, ParsedImportInput,
};

use crate::state::AppState;

#[tauri::command]
pub fn import_parse_input(raw: String) -> CoreResult<ParsedImportInput> {
    importer::parse_import_input(&raw)
}

#[tauri::command]
pub async fn import_local_plan(
    state: State<'_, AppState>,
    sources: Vec<String>,
    group: Option<String>,
    skill_filter: Option<String>,
) -> CoreResult<ImportPlan> {
    let store_root = state.paths.store().to_path_buf();
    let source_paths: Vec<PathBuf> = sources.into_iter().map(PathBuf::from).collect();

    tauri::async_runtime::spawn_blocking(move || {
        importer::plan_import_from_dirs(
            &store_root,
            &source_paths,
            group.as_deref(),
            skill_filter.as_deref(),
        )
    })
    .await
    .map_err(|err| CoreError::Io(format!("Local import plan task failed: {err}")))?
}

#[tauri::command]
pub async fn import_local_execute(
    state: State<'_, AppState>,
    sources: Vec<String>,
    group: Option<String>,
    skill_filter: Option<String>,
    choice: ImportChoice,
) -> CoreResult<ImportResult> {
    let store_root = state.paths.store().to_path_buf();
    let source_paths: Vec<PathBuf> = sources.into_iter().map(PathBuf::from).collect();

    tauri::async_runtime::spawn_blocking(move || {
        let plan = importer::plan_import_from_dirs(
            &store_root,
            &source_paths,
            group.as_deref(),
            skill_filter.as_deref(),
        )?;
        importer::execute_import(&store_root, &plan, choice)
    })
    .await
    .map_err(|err| CoreError::Io(format!("Local import task failed: {err}")))?
}

#[tauri::command]
pub async fn import_git_plan(
    state: State<'_, AppState>,
    raw_input: String,
    group: Option<String>,
) -> CoreResult<ImportPlan> {
    let store_root = state.paths.store().to_path_buf();
    let runner = state.runner.clone();

    tauri::async_runtime::spawn_blocking(move || {
        importer::preview_import_from_input(&store_root, &raw_input, group.as_deref(), &runner)
    })
    .await
    .map_err(|err| CoreError::Io(format!("Git import plan task failed: {err}")))?
}

#[tauri::command]
pub async fn import_git_execute(
    state: State<'_, AppState>,
    raw_input: String,
    group: Option<String>,
    choice: ImportChoice,
) -> CoreResult<ImportResult> {
    let store_root = state.paths.store().to_path_buf();
    let runner = state.runner.clone();

    tauri::async_runtime::spawn_blocking(move || {
        importer::import_from_input(&store_root, &raw_input, group.as_deref(), choice, &runner)
    })
    .await
    .map_err(|err| CoreError::Io(format!("Git import task failed: {err}")))?
}
