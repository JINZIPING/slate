use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::runner::{CliRunner, CommandOutput};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CliReadiness {
    Ready,
    MissingSkills,
    MissingNode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvStatus {
    pub readiness: CliReadiness,
    pub skills_version: Option<String>,
    pub node_version: Option<String>,
    pub npm_version: Option<String>,
    pub git_version: Option<String>,
}

fn probe_version(runner: &dyn CliRunner, program: &str, args: &[&str]) -> Option<String> {
    let out = runner.run(program, args, None, &[]).ok()?;
    if !out.success() {
        return None;
    }
    let line = out
        .stdout
        .lines()
        .chain(out.stderr.lines())
        .map(str::trim)
        .find(|l| !l.is_empty())?;
    Some(line.to_string())
}

pub fn check_env(runner: &dyn CliRunner) -> EnvStatus {
    let skills_version = probe_version(runner, "skills", &["--version"]);
    let node_version = probe_version(runner, "node", &["--version"]);
    let npm_version = probe_version(runner, "npm", &["--version"]);
    let git_version = probe_version(runner, "git", &["--version"]);

    let readiness = if skills_version.is_some() {
        CliReadiness::Ready
    } else if node_version.is_some() && npm_version.is_some() {
        CliReadiness::MissingSkills
    } else {
        CliReadiness::MissingNode
    };

    EnvStatus {
        readiness,
        skills_version,
        node_version,
        npm_version,
        git_version,
    }
}

pub fn install_skills_cli(runner: &dyn CliRunner, latest: bool) -> CoreResult<CommandOutput> {
    let pkg = if latest { "skills@latest" } else { "skills" };
    let out = runner.run("npm", &["install", "-g", pkg], None, &[])?;
    if !out.success() {
        return Err(CoreError::Command(if out.stderr.trim().is_empty() {
            out.stdout.trim().to_string()
        } else {
            out.stderr.trim().to_string()
        }));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::Path;

    struct MockRunner {
        responses: HashMap<String, CommandOutput>,
    }

    impl CliRunner for MockRunner {
        fn run(
            &self,
            program: &str,
            args: &[&str],
            _cwd: Option<&Path>,
            _extra_env: &[(&str, &str)],
        ) -> CoreResult<CommandOutput> {
            let key = format!("{} {}", program, args.join(" "));
            self.responses
                .get(&key)
                .cloned()
                .ok_or_else(|| CoreError::Command(format!("not found: {key}")))
        }
    }

    #[test]
    fn detects_missing_skills_when_node_and_npm_exist() {
        let mut responses = HashMap::new();
        responses.insert(
            "node --version".to_string(),
            CommandOutput {
                status: 0,
                stdout: "v26.7.0\n".to_string(),
                stderr: String::new(),
            },
        );
        responses.insert(
            "npm --version".to_string(),
            CommandOutput {
                status: 0,
                stdout: "11.0.0\n".to_string(),
                stderr: String::new(),
            },
        );
        let status = check_env(&MockRunner { responses });
        assert_eq!(status.readiness, CliReadiness::MissingSkills);
        assert_eq!(status.node_version.as_deref(), Some("v26.7.0"));
        assert_eq!(status.skills_version, None);
    }

    #[test]
    fn detects_ready_when_skills_installed() {
        let mut responses = HashMap::new();
        responses.insert(
            "skills --version".to_string(),
            CommandOutput {
                status: 0,
                stdout: "1.4.0\n".to_string(),
                stderr: String::new(),
            },
        );
        let status = check_env(&MockRunner { responses });
        assert_eq!(status.readiness, CliReadiness::Ready);
        assert_eq!(status.skills_version.as_deref(), Some("1.4.0"));
    }
}
