use tauri::State;

use slate_core::backup::{self, BackupChange, BackupFileDiff, BackupStatus};
use slate_core::error::{CoreError, CoreResult};

use crate::state::AppState;

#[tauri::command]
pub async fn backup_status(state: State<'_, AppState>) -> CoreResult<BackupStatus> {
    let suites_dir = state.paths.suites.clone();
    let runner = state.runner.clone();

    tauri::async_runtime::spawn_blocking(move || backup::backup_status(&suites_dir, &runner))
        .await
        .map_err(|err| CoreError::Io(format!("Backup status task failed: {err}")))
}

#[tauri::command]
pub async fn backup_connect(state: State<'_, AppState>, remote: String) -> CoreResult<String> {
    let suites_dir = state.paths.suites.clone();
    let runner = state.runner.clone();

    tauri::async_runtime::spawn_blocking(move || {
        backup::backup_connect(&suites_dir, &remote, &runner)
    })
    .await
    .map_err(|err| CoreError::Io(format!("Backup connect task failed: {err}")))?
}

#[tauri::command]
pub async fn backup_changes(state: State<'_, AppState>) -> CoreResult<Vec<BackupChange>> {
    let suites_dir = state.paths.suites.clone();
    let runner = state.runner.clone();

    tauri::async_runtime::spawn_blocking(move || backup::backup_changes(&suites_dir, &runner))
        .await
        .map_err(|err| CoreError::Io(format!("Backup changes task failed: {err}")))?
}

#[tauri::command]
pub async fn backup_diff(
    state: State<'_, AppState>,
    path: String,
) -> CoreResult<Vec<BackupFileDiff>> {
    let suites_dir = state.paths.suites.clone();
    let runner = state.runner.clone();

    tauri::async_runtime::spawn_blocking(move || backup::backup_diff(&suites_dir, &path, &runner))
        .await
        .map_err(|err| CoreError::Io(format!("Backup diff task failed: {err}")))?
}

#[tauri::command]
pub async fn backup_run(state: State<'_, AppState>) -> CoreResult<bool> {
    let suites_dir = state.paths.suites.clone();
    let runner = state.runner.clone();

    tauri::async_runtime::spawn_blocking(move || backup::backup_run(&suites_dir, &runner))
        .await
        .map_err(|err| CoreError::Io(format!("Backup run task failed: {err}")))?
}
