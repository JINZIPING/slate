use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use slate_core::error::{CoreError, CoreResult};
use slate_core::paths::SuitePaths;
use slate_core::runner::SystemRunner;

pub struct AppState {
    pub paths: SuitePaths,
    pub sync_state_path: PathBuf,
    pub runner: SystemRunner,
    pub config_lock: Arc<Mutex<()>>,
    pub sync_lock: Arc<Mutex<()>>,
}

impl AppState {
    pub fn new(sync_state_path: PathBuf) -> CoreResult<Self> {
        let paths = SuitePaths::standard().ok_or_else(|| {
            CoreError::Config("Could not determine current user home directory.".to_string())
        })?;
        let runner = SystemRunner::with_discovered_path();
        Ok(Self {
            paths,
            sync_state_path,
            runner,
            config_lock: Arc::new(Mutex::new(())),
            sync_lock: Arc::new(Mutex::new(())),
        })
    }
}
