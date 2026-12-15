use tauri::State;

use slate_core::cli_env::{self, EnvStatus};
use slate_core::error::{CoreError, CoreResult};
use slate_core::runner::CommandOutput;

use crate::state::AppState;

#[tauri::command]
pub async fn env_check(state: State<'_, AppState>) -> CoreResult<EnvStatus> {
    let runner = state.runner.clone();
    tauri::async_runtime::spawn_blocking(move || cli_env::check_env(&runner))
        .await
        .map_err(|err| CoreError::Io(format!("Env check task failed: {err}")))
}

#[tauri::command]
pub async fn env_install_skills(
    state: State<'_, AppState>,
    latest: Option<bool>,
) -> CoreResult<CommandOutput> {
    let runner = state.runner.clone();
    let install_latest = latest.unwrap_or(false);

    tauri::async_runtime::spawn_blocking(move || {
        cli_env::install_skills_cli(&runner, install_latest)
    })
    .await
    .map_err(|err| CoreError::Io(format!("CLI install task failed: {err}")))?
}
