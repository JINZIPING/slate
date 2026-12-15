use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandOutput {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    pub fn success(&self) -> bool {
        self.status == 0
    }
}

/// Abstraction over external CLI execution (`skills`, `npm`, `node`, `git`) so `slate-core`
/// can be unit-tested with deterministic in-memory mocks.
pub trait CliRunner: Send + Sync {
    fn run(
        &self,
        program: &str,
        args: &[&str],
        cwd: Option<&Path>,
        extra_env: &[(&str, &str)],
    ) -> CoreResult<CommandOutput>;
}

#[derive(Debug, Default, Clone)]
pub struct SystemRunner {
    /// Cached PATH discovered from the user's login shell on macOS/Linux.
    resolved_path: Option<String>,
}

impl SystemRunner {
    pub fn with_discovered_path() -> Self {
        Self {
            resolved_path: discover_user_path(),
        }
    }

    pub fn resolved_path(&self) -> Option<&str> {
        self.resolved_path.as_deref()
    }
}

impl CliRunner for SystemRunner {
    fn run(
        &self,
        program: &str,
        args: &[&str],
        cwd: Option<&Path>,
        extra_env: &[(&str, &str)],
    ) -> CoreResult<CommandOutput> {
        #[cfg(windows)]
        let resolved_program = match program {
            "npm" => "npm.cmd",
            "npx" => "npx.cmd",
            "skills" => "skills.cmd",
            other => other,
        };
        #[cfg(not(windows))]
        let resolved_program = program;

        let mut cmd = Command::new(resolved_program);
        cmd.args(args);
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        // Scrub parent npm/pnpm lifecycle variables (e.g. `npm_config_prefix` injected by
        // `pnpm tauri dev`) so `npm install -g skills` always targets the user's real global prefix.
        for (key, _) in std::env::vars() {
            let lower = key.to_ascii_lowercase();
            if lower.starts_with("npm_") {
                cmd.env_remove(&key);
            }
        }
        if let Some(path) = &self.resolved_path {
            cmd.env("PATH", path);
        }
        for (k, v) in extra_env {
            cmd.env(k, v);
        }

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let output = cmd
            .output()
            .map_err(|err| CoreError::Command(format!("Failed to launch `{program}`: {err}")))?;

        Ok(CommandOutput {
            status: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

/// On macOS GUI apps launched from Finder/Dock, `PATH` misses Homebrew/nvm/fnm/volta.
/// Probe the user's login shell once to recover their interactive PATH.
#[cfg(unix)]
fn discover_user_path() -> Option<String> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
    let out = Command::new(&shell)
        .args(["-lc", "printf '%s' \"$PATH\""])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if path.is_empty() {
        None
    } else {
        Some(path)
    }
}

#[cfg(not(unix))]
fn discover_user_path() -> Option<String> {
    None
}
