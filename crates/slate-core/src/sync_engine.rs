use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::editor::compute_skill_hash;
use crate::error::{CoreError, CoreResult};
use crate::paths::{from_posix_subpath, is_same_or_inside_fs, resolve_path};
use crate::runner::CliRunner;
use crate::slates::Slate;
use crate::store::{read_skill, SKILL_FILE_NAME};

pub const SYNC_STATE_VERSION: u32 = 1;

static ID_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncMode {
    #[default]
    Managed,
    Mirror,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedSkillRecord {
    pub store_path: String,
    #[serde(default)]
    pub declared_name: String,
    pub content_hash: String,
    #[serde(default)]
    pub agents: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBinding {
    pub id: String,
    pub slate_key: String,
    pub project_path: String,
    pub agents: Vec<String>,
    #[serde(default)]
    pub sync_mode: SyncMode,
    pub last_synced_at: Option<String>,
    #[serde(default)]
    pub synced_skills: BTreeMap<String, SyncedSkillRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStateFile {
    pub version: u32,
    #[serde(default)]
    pub projects: Vec<ProjectBinding>,
}

impl Default for SyncStateFile {
    fn default() -> Self {
        Self {
            version: SYNC_STATE_VERSION,
            projects: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProjectSyncStatus {
    UpToDate,
    Outdated,
    NeverSynced,
    MissingDir,
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub id: String,
    pub slate_key: String,
    pub project_path: String,
    pub agents: Vec<String>,
    pub sync_mode: SyncMode,
    pub last_synced_at: Option<String>,
    pub synced_skills: BTreeMap<String, SyncedSkillRecord>,
    pub status: ProjectSyncStatus,
    pub pending_added: usize,
    pub pending_updated: usize,
    pub pending_removed: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncActionItem {
    pub declared_name: String,
    pub store_path: Option<String>,
    pub abs_store_path: Option<String>,
    pub content_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPlan {
    pub project_id: String,
    pub project_path: String,
    pub agents: Vec<String>,
    pub mode: SyncMode,
    pub added: Vec<SyncActionItem>,
    pub updated: Vec<SyncActionItem>,
    pub removed: Vec<String>,
    pub unchanged: Vec<String>,
    pub external: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStepOutcome {
    pub action: String,
    pub skill_name: String,
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    pub project_id: String,
    pub outcomes: Vec<SyncStepOutcome>,
    pub succeeded: usize,
    pub failed: usize,
}

pub fn load_sync_state(path: &Path) -> CoreResult<SyncStateFile> {
    if !path.exists() {
        return Ok(SyncStateFile::default());
    }
    let raw = fs::read_to_string(path)?;
    let parsed: SyncStateFile = serde_json::from_str(&raw).map_err(|err| {
        CoreError::Config(format!(
            "{} is not a valid sync state file: {err}",
            path.display()
        ))
    })?;
    Ok(parsed)
}

pub fn save_sync_state(path: &Path, state: &SyncStateFile) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(state).map_err(|e| CoreError::Config(e.to_string()))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, format!("{json}\n"))?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn normalize_agents(agents: &[String]) -> CoreResult<Vec<String>> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in agents {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = trimmed.to_lowercase();
        if seen.insert(key) {
            out.push(trimmed.to_string());
        }
    }
    if out.is_empty() {
        return Err(CoreError::Validation(
            "At least one target agent must be selected.".to_string(),
        ));
    }
    Ok(out)
}

fn canonical_agent_keys(agents: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = agents
        .iter()
        .map(|a| a.trim().to_lowercase())
        .filter(|a| !a.is_empty())
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

fn validate_store_skill_entry(store_root: &Path, entry: &str) -> CoreResult<std::path::PathBuf> {
    let trimmed = entry.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed
            .split(['/', '\\'])
            .any(|seg| seg == ".." || seg == ".")
    {
        return Err(CoreError::InvalidPath(format!(
            "Invalid slate skill path: \"{entry}\""
        )));
    }
    let skill_dir = from_posix_subpath(store_root, trimmed);
    let resolved_root = resolve_path(store_root);
    let resolved_skill = resolve_path(&skill_dir);
    if resolved_skill == resolved_root || !resolved_skill.starts_with(&resolved_root) {
        return Err(CoreError::InvalidPath(format!(
            "Refusing to access skill path outside the store: \"{entry}\""
        )));
    }
    Ok(skill_dir)
}

fn generate_binding_id(slate_key: &str, project_path: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(seq.to_le_bytes());
    hasher.update(slate_key.as_bytes());
    hasher.update(b"\0");
    hasher.update(project_path.as_bytes());
    let digest = hasher.finalize();
    let hex: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn now_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant's civil_from_days algorithm (UTC).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if month <= 2 { 1 } else { 0 };

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

pub fn bind_project(
    state_path: &Path,
    store_root: &Path,
    slate_name: &str,
    project_path: &Path,
    agents: Vec<String>,
    sync_mode: SyncMode,
) -> CoreResult<ProjectBinding> {
    let slate_key = slate_name.trim().to_lowercase();
    if slate_key.is_empty() {
        return Err(CoreError::Validation(
            "Slate name cannot be empty.".to_string(),
        ));
    }
    let normalized_agents = normalize_agents(&agents)?;
    let resolved_project = validate_project_dir(project_path, store_root)?;

    let mut state = load_sync_state(state_path)?;
    ensure_not_bound(
        &state,
        &slate_key,
        &resolved_project,
        None,
        slate_name.trim(),
    )?;

    let project_path_str = resolved_project.to_string_lossy().into_owned();
    let binding = ProjectBinding {
        id: generate_binding_id(&slate_key, &project_path_str),
        slate_key,
        project_path: project_path_str,
        agents: normalized_agents,
        sync_mode,
        last_synced_at: None,
        synced_skills: BTreeMap::new(),
    };
    state.projects.push(binding.clone());
    save_sync_state(state_path, &state)?;
    Ok(binding)
}

pub fn unbind_project(state_path: &Path, binding_id: &str) -> CoreResult<()> {
    let mut state = load_sync_state(state_path)?;
    let before = state.projects.len();
    state.projects.retain(|b| b.id != binding_id);
    if state.projects.len() == before {
        return Err(CoreError::NotFound(format!(
            "Project binding \"{binding_id}\" not found."
        )));
    }
    save_sync_state(state_path, &state)?;
    Ok(())
}

/// A folder that can be a project: an existing directory, not the home folder, not inside the store.
fn validate_project_dir(project_path: &Path, store_root: &Path) -> CoreResult<PathBuf> {
    if !project_path.exists() {
        return Err(CoreError::NotFound(format!(
            "Project directory does not exist: {}",
            project_path.display()
        )));
    }
    if !project_path.is_dir() {
        return Err(CoreError::InvalidPath(format!(
            "Project path is not a directory: {}",
            project_path.display()
        )));
    }
    let resolved = resolve_path(project_path);
    if let Some(home) = dirs::home_dir() {
        if resolved == resolve_path(&home) {
            return Err(CoreError::InvalidPath(
                "Cannot bind the home directory as a project.".to_string(),
            ));
        }
    }
    if is_same_or_inside_fs(&resolved, store_root) {
        return Err(CoreError::InvalidPath(
            "Cannot bind a project inside the Slate store directory.".to_string(),
        ));
    }
    Ok(resolved)
}

/// Fails when another binding of the same slate already points at `project` (`except` is skipped).
fn ensure_not_bound(
    state: &SyncStateFile,
    slate_key: &str,
    project: &Path,
    except: Option<&str>,
    slate_label: &str,
) -> CoreResult<()> {
    for existing in &state.projects {
        if Some(existing.id.as_str()) != except
            && existing.slate_key == slate_key
            && resolve_path(Path::new(&existing.project_path)) == project
        {
            return Err(CoreError::Conflict(format!(
                "Project \"{}\" is already bound to slate \"{slate_label}\".",
                project.display()
            )));
        }
    }
    Ok(())
}

/// Points a binding at a new folder, for a project that was moved or renamed. Its agents,
/// mode and sync records are kept, so the next sync installs only what the new folder lacks.
pub fn relocate_project(
    state_path: &Path,
    store_root: &Path,
    binding_id: &str,
    new_path: &Path,
) -> CoreResult<ProjectBinding> {
    let resolved = validate_project_dir(new_path, store_root)?;
    let mut state = load_sync_state(state_path)?;
    let slate_key = state
        .projects
        .iter()
        .find(|b| b.id == binding_id)
        .map(|b| b.slate_key.clone())
        .ok_or_else(|| {
            CoreError::NotFound(format!("Project binding \"{binding_id}\" not found."))
        })?;
    ensure_not_bound(&state, &slate_key, &resolved, Some(binding_id), &slate_key)?;
    let binding = state
        .projects
        .iter_mut()
        .find(|b| b.id == binding_id)
        .expect("binding found above");
    binding.project_path = resolved.to_string_lossy().into_owned();
    let updated = binding.clone();
    save_sync_state(state_path, &state)?;
    Ok(updated)
}

pub fn update_project_config(
    state_path: &Path,
    binding_id: &str,
    agents: Option<Vec<String>>,
    sync_mode: Option<SyncMode>,
) -> CoreResult<ProjectBinding> {
    let mut state = load_sync_state(state_path)?;
    let binding = state
        .projects
        .iter_mut()
        .find(|b| b.id == binding_id)
        .ok_or_else(|| {
            CoreError::NotFound(format!("Project binding \"{binding_id}\" not found."))
        })?;

    if let Some(new_agents) = agents {
        binding.agents = normalize_agents(&new_agents)?;
    }
    if let Some(new_mode) = sync_mode {
        binding.sync_mode = new_mode;
    }

    let updated = binding.clone();
    save_sync_state(state_path, &state)?;
    Ok(updated)
}

pub fn rename_slate_bindings(path: &Path, old_name: &str, new_name: &str) -> CoreResult<()> {
    if !path.exists() {
        return Ok(());
    }
    let old_key = old_name.trim().to_lowercase();
    let new_key = new_name.trim().to_lowercase();
    if old_key == new_key {
        return Ok(());
    }
    let mut state = load_sync_state(path)?;
    let mut changed = false;
    for binding in &mut state.projects {
        if binding.slate_key == old_key {
            binding.slate_key = new_key.clone();
            changed = true;
        }
    }
    if changed {
        save_sync_state(path, &state)?;
    }
    Ok(())
}

pub fn delete_slate_bindings(path: &Path, slate_name: &str) -> CoreResult<()> {
    if !path.exists() {
        return Ok(());
    }
    let key = slate_name.trim().to_lowercase();
    let mut state = load_sync_state(path)?;
    let before = state.projects.len();
    state.projects.retain(|b| b.slate_key != key);
    if state.projects.len() != before {
        save_sync_state(path, &state)?;
    }
    Ok(())
}

struct ResolvedSlateSkill {
    declared_name: String,
    store_path: String,
    abs_store_path: String,
    content_hash: String,
}

/// The project folder an agent reads skills from when it is not the shared `.agents/skills`.
/// The skills CLI puts each skill in `.agents/skills` and links it into these folders, so a
/// skill is only installed for such an agent once its link there exists too.
fn agent_own_skills_dir(agent: &str) -> Option<&'static str> {
    match agent.to_lowercase().as_str() {
        "claude-code" => Some(".claude/skills"),
        "windsurf" => Some(".windsurf/skills"),
        _ => None,
    }
}

fn list_installed_project_skills(project_dir: &Path) -> BTreeMap<String, String> {
    let mut installed = BTreeMap::new();
    let skills_dir = project_dir.join(".agents").join("skills");
    let Ok(entries) = fs::read_dir(&skills_dir) else {
        return installed;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let is_dir_or_symlink =
            path.is_dir() || entry.file_type().map(|ft| ft.is_symlink()).unwrap_or(false);
        if is_dir_or_symlink {
            installed.insert(name.to_lowercase(), name);
        }
    }
    installed
}

pub fn plan_sync(
    binding: &ProjectBinding,
    slate: &Slate,
    store_root: &Path,
    mode_override: Option<SyncMode>,
) -> CoreResult<SyncPlan> {
    let project_dir = Path::new(&binding.project_path);
    if !project_dir.is_dir() {
        return Err(CoreError::NotFound(format!(
            "Project directory not found: {}",
            binding.project_path
        )));
    }
    let agents = normalize_agents(&binding.agents)?;

    let mut current_skills: BTreeMap<String, ResolvedSlateSkill> = BTreeMap::new();
    let mut seen_names: HashMap<String, String> = HashMap::new();

    for entry in &slate.skills {
        let skill_dir = validate_store_skill_entry(store_root, entry)?;
        if !skill_dir.is_dir() || !skill_dir.join(SKILL_FILE_NAME).is_file() {
            return Err(CoreError::NotFound(format!(
                "Skill \"{entry}\" in slate \"{}\" is missing from the store.",
                slate.name
            )));
        }
        let skill = read_skill(&skill_dir, store_root);
        let declared_name = skill.declared_name.ok_or_else(|| {
            CoreError::Validation(format!(
                "Skill \"{entry}\" has an unreadable or missing SKILL.md frontmatter name."
            ))
        })?;
        let key = declared_name.to_lowercase();
        if let Some(prev_path) = seen_names.insert(key.clone(), entry.clone()) {
            return Err(CoreError::Conflict(format!(
                "Slate \"{}\" contains duplicate skill name \"{declared_name}\" ({prev_path} and {entry}).",
                slate.name
            )));
        }
        let content_hash = compute_skill_hash(&skill_dir)?;
        let abs_store_path = resolve_path(&skill_dir).to_string_lossy().into_owned();
        current_skills.insert(
            key,
            ResolvedSlateSkill {
                declared_name,
                store_path: entry.clone(),
                abs_store_path,
                content_hash,
            },
        );
    }

    let installed_on_disk = list_installed_project_skills(project_dir);
    let mode = mode_override.unwrap_or(binding.sync_mode);

    let mut added = Vec::new();
    let mut updated = Vec::new();
    let mut unchanged = Vec::new();

    let configured_agent_keys = canonical_agent_keys(&agents);
    let agent_dirs: Vec<PathBuf> = agents
        .iter()
        .filter_map(|a| agent_own_skills_dir(a))
        .map(|dir| project_dir.join(dir))
        .collect();
    // Installed in `.agents/skills` and reachable from every agent folder that links to it;
    // `exists` follows links, so a deleted or dangling link counts as missing.
    let present_for_all_agents = |key: &str| match installed_on_disk.get(key) {
        Some(disk_name) => agent_dirs.iter().all(|dir| dir.join(disk_name).exists()),
        None => false,
    };

    for (key, skill) in &current_skills {
        let item = SyncActionItem {
            declared_name: skill.declared_name.clone(),
            store_path: Some(skill.store_path.clone()),
            abs_store_path: Some(skill.abs_store_path.clone()),
            content_hash: Some(skill.content_hash.clone()),
        };
        match binding.synced_skills.get(key) {
            None => {
                added.push(item);
            }
            Some(prev) => {
                let present_on_disk = present_for_all_agents(key);
                let agents_changed = canonical_agent_keys(&prev.agents) != configured_agent_keys;
                if prev.content_hash != skill.content_hash || !present_on_disk || agents_changed {
                    updated.push(item);
                } else {
                    unchanged.push(skill.declared_name.clone());
                }
            }
        }
    }

    let mut removed_map: BTreeMap<String, String> = BTreeMap::new();
    for (key, record) in &binding.synced_skills {
        if !current_skills.contains_key(key) {
            let remove_name = if !record.declared_name.is_empty() {
                record.declared_name.clone()
            } else if let Some(disk_name) = installed_on_disk.get(key) {
                disk_name.clone()
            } else {
                key.clone()
            };
            removed_map.insert(key.clone(), remove_name);
        }
    }

    let mut external = Vec::new();
    for (disk_key, disk_name) in &installed_on_disk {
        if current_skills.contains_key(disk_key) || removed_map.contains_key(disk_key) {
            continue;
        }
        match mode {
            SyncMode::Managed => external.push(disk_name.clone()),
            SyncMode::Mirror => {
                removed_map.insert(disk_key.clone(), disk_name.clone());
            }
        }
    }

    let removed: Vec<String> = removed_map.into_values().collect();
    external.sort_by_key(|s| s.to_lowercase());

    Ok(SyncPlan {
        project_id: binding.id.clone(),
        project_path: binding.project_path.clone(),
        agents,
        mode,
        added,
        updated,
        removed,
        unchanged,
        external,
    })
}

pub fn execute_sync(
    state_path: &Path,
    store_root: &Path,
    binding_id: &str,
    plan: &SyncPlan,
    runner: &dyn CliRunner,
) -> CoreResult<SyncResult> {
    if plan.project_id != binding_id {
        return Err(CoreError::Validation(format!(
            "SyncPlan projectId \"{}\" does not match binding \"{binding_id}\".",
            plan.project_id
        )));
    }
    let agents = normalize_agents(&plan.agents)?;

    let mut state = load_sync_state(state_path)?;
    let binding_idx = state
        .projects
        .iter()
        .position(|b| b.id == binding_id)
        .ok_or_else(|| {
            CoreError::NotFound(format!("Project binding \"{binding_id}\" not found."))
        })?;

    let project_dir = std::path::PathBuf::from(&state.projects[binding_idx].project_path);
    if !project_dir.is_dir() {
        return Err(CoreError::NotFound(format!(
            "Project directory not found: {}",
            project_dir.display()
        )));
    }
    if resolve_path(Path::new(&plan.project_path)) != resolve_path(&project_dir) {
        return Err(CoreError::InvalidPath(format!(
            "SyncPlan projectPath \"{}\" does not match bound project \"{}\".",
            plan.project_path,
            project_dir.display()
        )));
    }

    let resolved_store = resolve_path(store_root);
    for item in plan.added.iter().chain(plan.updated.iter()) {
        let abs_path = item.abs_store_path.as_deref().ok_or_else(|| {
            CoreError::InvalidPath(format!(
                "Missing absStorePath for skill \"{}\".",
                item.declared_name
            ))
        })?;
        let resolved_item = resolve_path(Path::new(abs_path));
        if resolved_item == resolved_store || !resolved_item.starts_with(&resolved_store) {
            return Err(CoreError::InvalidPath(format!(
                "Refusing to sync skill path outside the store: \"{abs_path}\""
            )));
        }
    }

    let mut sorted_agents = agents.clone();
    sorted_agents.sort_by_key(|a| a.to_lowercase());

    let mut outcomes = Vec::new();
    let mut succeeded = 0usize;
    let mut failed = 0usize;

    // 1. Removals first
    for skill_name in &plan.removed {
        let mut args: Vec<&str> = Vec::with_capacity(agents.len() + 4);
        args.push("remove");
        args.push(skill_name.as_str());
        args.push("-a");
        for agent in &agents {
            args.push(agent.as_str());
        }
        args.push("-y");

        match runner.run("skills", &args, Some(&project_dir), &[]) {
            Ok(out) if out.success() => {
                succeeded += 1;
                let binding = &mut state.projects[binding_idx];
                binding.synced_skills.remove(&skill_name.to_lowercase());
                binding.last_synced_at = Some(now_iso8601());
                save_sync_state(state_path, &state)?;
                outcomes.push(SyncStepOutcome {
                    action: "remove".to_string(),
                    skill_name: skill_name.clone(),
                    success: true,
                    stdout: out.stdout,
                    stderr: out.stderr,
                    error: None,
                });
            }
            Ok(out) => {
                failed += 1;
                outcomes.push(SyncStepOutcome {
                    action: "remove".to_string(),
                    skill_name: skill_name.clone(),
                    success: false,
                    stdout: out.stdout,
                    stderr: out.stderr,
                    error: Some(format!("`skills remove` exited with status {}", out.status)),
                });
            }
            Err(err) => {
                failed += 1;
                outcomes.push(SyncStepOutcome {
                    action: "remove".to_string(),
                    skill_name: skill_name.clone(),
                    success: false,
                    stdout: String::new(),
                    stderr: String::new(),
                    error: Some(err.to_string()),
                });
            }
        }
    }

    // 2. Added then Updated
    let install_steps = plan
        .added
        .iter()
        .map(|item| ("add", item))
        .chain(plan.updated.iter().map(|item| ("update", item)));

    for (action, item) in install_steps {
        let abs_store_path = item
            .abs_store_path
            .as_deref()
            .expect("validated abs_store_path above");

        let mut args: Vec<&str> = Vec::with_capacity(agents.len() + 4);
        args.push("add");
        args.push(abs_store_path);
        args.push("-a");
        for agent in &agents {
            args.push(agent.as_str());
        }
        args.push("-y");

        match runner.run("skills", &args, Some(&project_dir), &[]) {
            Ok(out) if out.success() => {
                succeeded += 1;
                let binding = &mut state.projects[binding_idx];
                binding.synced_skills.insert(
                    item.declared_name.to_lowercase(),
                    SyncedSkillRecord {
                        store_path: item.store_path.clone().unwrap_or_default(),
                        declared_name: item.declared_name.clone(),
                        content_hash: item.content_hash.clone().unwrap_or_default(),
                        agents: sorted_agents.clone(),
                    },
                );
                binding.last_synced_at = Some(now_iso8601());
                save_sync_state(state_path, &state)?;
                outcomes.push(SyncStepOutcome {
                    action: action.to_string(),
                    skill_name: item.declared_name.clone(),
                    success: true,
                    stdout: out.stdout,
                    stderr: out.stderr,
                    error: None,
                });
            }
            Ok(out) => {
                failed += 1;
                outcomes.push(SyncStepOutcome {
                    action: action.to_string(),
                    skill_name: item.declared_name.clone(),
                    success: false,
                    stdout: out.stdout,
                    stderr: out.stderr,
                    error: Some(format!("`skills add` exited with status {}", out.status)),
                });
            }
            Err(err) => {
                failed += 1;
                outcomes.push(SyncStepOutcome {
                    action: action.to_string(),
                    skill_name: item.declared_name.clone(),
                    success: false,
                    stdout: String::new(),
                    stderr: String::new(),
                    error: Some(err.to_string()),
                });
            }
        }
    }

    if plan.removed.is_empty() && plan.added.is_empty() && plan.updated.is_empty() {
        state.projects[binding_idx].last_synced_at = Some(now_iso8601());
        save_sync_state(state_path, &state)?;
    }

    Ok(SyncResult {
        project_id: binding_id.to_string(),
        outcomes,
        succeeded,
        failed,
    })
}

pub fn summarize_projects(
    state: &SyncStateFile,
    slate: &Slate,
    store_root: &Path,
) -> Vec<ProjectSummary> {
    let slate_key = slate.key();
    state
        .projects
        .iter()
        .filter(|b| b.slate_key == slate_key)
        .map(|binding| {
            let project_dir = Path::new(&binding.project_path);
            let (status, pending_added, pending_updated, pending_removed, error) =
                if !project_dir.is_dir() {
                    (
                        ProjectSyncStatus::MissingDir,
                        0,
                        0,
                        0,
                        Some(format!(
                            "Project directory not found: {}",
                            binding.project_path
                        )),
                    )
                } else {
                    match plan_sync(binding, slate, store_root, None) {
                        Ok(plan) => {
                            let added = plan.added.len();
                            let updated = plan.updated.len();
                            let removed = plan.removed.len();
                            let status = if binding.last_synced_at.is_none() {
                                ProjectSyncStatus::NeverSynced
                            } else if added + updated + removed == 0 {
                                ProjectSyncStatus::UpToDate
                            } else {
                                ProjectSyncStatus::Outdated
                            };
                            (status, added, updated, removed, None)
                        }
                        Err(err) => (ProjectSyncStatus::Invalid, 0, 0, 0, Some(err.to_string())),
                    }
                };

            ProjectSummary {
                id: binding.id.clone(),
                slate_key: binding.slate_key.clone(),
                project_path: binding.project_path.clone(),
                agents: binding.agents.clone(),
                sync_mode: binding.sync_mode,
                last_synced_at: binding.last_synced_at.clone(),
                synced_skills: binding.synced_skills.clone(),
                status,
                pending_added,
                pending_updated,
                pending_removed,
                error,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::CommandOutput;
    use std::sync::Mutex;
    use tempfile::TempDir;

    fn write_store_skill(store_root: &Path, rel: &str, declared_name: &str, body: &str) {
        let dir = from_posix_subpath(store_root, rel);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(SKILL_FILE_NAME),
            format!("---\nname: {declared_name}\ndescription: test\n---\n{body}\n"),
        )
        .unwrap();
    }

    fn create_project_skill_dir(project_dir: &Path, name: &str) {
        let dir = project_dir.join(".agents").join("skills").join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(SKILL_FILE_NAME),
            format!("---\nname: {name}\n---\n"),
        )
        .unwrap();
        // What the skills CLI does for claude-code: a link in its own folder.
        let claude_dir = project_dir.join(".claude").join("skills");
        fs::create_dir_all(&claude_dir).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dir, claude_dir.join(name)).unwrap();
        #[cfg(not(unix))]
        fs::create_dir_all(claude_dir.join(name)).unwrap();
    }

    /// Removes what `create_project_skill_dir` put in an agent folder: a link, or a folder where links aren't made.
    fn remove_agent_link(path: &Path) {
        let meta = fs::symlink_metadata(path).unwrap();
        if meta.is_dir() && !meta.file_type().is_symlink() {
            fs::remove_dir_all(path).unwrap();
        } else {
            fs::remove_file(path).unwrap();
        }
    }

    fn create_project_skill_dir_link(project_dir: &Path, name: &str) {
        let target = project_dir.join(".agents").join("skills").join(name);
        let link = project_dir.join(".claude").join("skills").join(name);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        #[cfg(not(unix))]
        fs::create_dir_all(&link).unwrap();
    }

    struct MockSkillsRunner {
        calls: Mutex<Vec<Vec<String>>>,
        fail_on_substr: Mutex<HashSet<String>>,
        simulate_fs: bool,
    }

    impl MockSkillsRunner {
        fn new(simulate_fs: bool) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                fail_on_substr: Mutex::new(HashSet::new()),
                simulate_fs,
            }
        }

        fn fail_when_arg_contains(&self, needle: &str) {
            self.fail_on_substr
                .lock()
                .unwrap()
                .insert(needle.to_string());
        }

        fn clear_failures(&self) {
            self.fail_on_substr.lock().unwrap().clear();
        }

        fn recorded_calls(&self) -> Vec<Vec<String>> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl CliRunner for MockSkillsRunner {
        fn run(
            &self,
            program: &str,
            args: &[&str],
            cwd: Option<&Path>,
            _extra_env: &[(&str, &str)],
        ) -> CoreResult<CommandOutput> {
            assert_eq!(program, "skills");
            let call: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            self.calls.lock().unwrap().push(call.clone());

            let should_fail = {
                let needles = self.fail_on_substr.lock().unwrap();
                call.iter()
                    .any(|arg| needles.iter().any(|n| arg.contains(n)))
            };
            if should_fail {
                return Ok(CommandOutput {
                    status: 1,
                    stdout: String::new(),
                    stderr: "simulated failure".to_string(),
                });
            }

            if self.simulate_fs {
                if let Some(project_dir) = cwd {
                    match args.first().copied() {
                        Some("add") => {
                            let store_dir = Path::new(args[1]);
                            let skill =
                                read_skill(store_dir, store_dir.parent().unwrap_or(store_dir));
                            let name = skill.declared_name.unwrap_or(skill.directory_name);
                            create_project_skill_dir(project_dir, &name);
                        }
                        Some("remove") => {
                            let target = project_dir.join(".agents").join("skills").join(args[1]);
                            if target.exists() {
                                fs::remove_dir_all(&target).unwrap();
                            }
                        }
                        _ => {}
                    }
                }
            }

            Ok(CommandOutput {
                status: 0,
                stdout: "ok".to_string(),
                stderr: String::new(),
            })
        }
    }

    #[test]
    fn relocate_project_moves_the_binding_and_keeps_its_records() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let old_dir = tmp.path().join("old");
        let new_dir = tmp.path().join("new");
        let other_dir = tmp.path().join("other");
        let state_path = tmp.path().join("sync-state.json");
        for dir in [&store, &old_dir, &new_dir, &other_dir] {
            fs::create_dir_all(dir).unwrap();
        }

        let binding = bind_project(
            &state_path,
            &store,
            "backend",
            &old_dir,
            vec!["claude-code".into()],
            SyncMode::Managed,
        )
        .unwrap();
        bind_project(
            &state_path,
            &store,
            "backend",
            &other_dir,
            vec!["codex".into()],
            SyncMode::Managed,
        )
        .unwrap();
        let mut state = load_sync_state(&state_path).unwrap();
        state.projects[0].synced_skills.insert(
            "alpha".into(),
            SyncedSkillRecord {
                store_path: "alpha".into(),
                declared_name: "Alpha".into(),
                content_hash: "sha256:x".into(),
                agents: vec!["claude-code".into()],
            },
        );
        save_sync_state(&state_path, &state).unwrap();

        // The old folder is gone (moved); point the binding at the new one.
        fs::remove_dir_all(&old_dir).unwrap();
        let moved = relocate_project(&state_path, &store, &binding.id, &new_dir).unwrap();
        assert_eq!(moved.id, binding.id);
        assert_eq!(Path::new(&moved.project_path), resolve_path(&new_dir));
        assert_eq!(moved.agents, vec!["claude-code"]);
        assert!(moved.synced_skills.contains_key("alpha"));

        // Missing folder, the store itself, and a folder the slate already binds are refused.
        assert!(relocate_project(&state_path, &store, &binding.id, &old_dir).is_err());
        assert!(relocate_project(&state_path, &store, &binding.id, &store).is_err());
        assert!(matches!(
            relocate_project(&state_path, &store, &binding.id, &other_dir),
            Err(CoreError::Conflict(_))
        ));
        assert!(relocate_project(&state_path, &store, "nope", &new_dir).is_err());
    }

    #[test]
    fn bind_unbind_and_reject_invalid_or_duplicate_paths() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let project = tmp.path().join("project-a");
        let state_path = tmp.path().join("app-data").join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&project).unwrap();

        // Missing directory rejected
        let missing = tmp.path().join("does-not-exist");
        assert!(matches!(
            bind_project(
                &state_path,
                &store,
                "backend",
                &missing,
                vec!["claude-code".into()],
                SyncMode::Managed,
            ),
            Err(CoreError::NotFound(_))
        ));

        // Inside store rejected
        let inside_store = store.join("nested");
        fs::create_dir_all(&inside_store).unwrap();
        assert!(matches!(
            bind_project(
                &state_path,
                &store,
                "backend",
                &inside_store,
                vec!["claude-code".into()],
                SyncMode::Managed,
            ),
            Err(CoreError::InvalidPath(_))
        ));

        // Empty agents rejected
        assert!(matches!(
            bind_project(
                &state_path,
                &store,
                "backend",
                &project,
                vec![],
                SyncMode::Managed
            ),
            Err(CoreError::Validation(_))
        ));

        // Valid bind
        let binding = bind_project(
            &state_path,
            &store,
            "Backend",
            &project,
            vec!["claude-code".into(), "cursor".into(), "Cursor".into()],
            SyncMode::Managed,
        )
        .unwrap();
        assert_eq!(binding.slate_key, "backend");
        assert_eq!(binding.agents, vec!["claude-code", "cursor"]);

        // Duplicate bind rejected (case-insensitive slate name)
        assert!(matches!(
            bind_project(
                &state_path,
                &store,
                "backend",
                &project,
                vec!["claude-code".into()],
                SyncMode::Managed,
            ),
            Err(CoreError::Conflict(_))
        ));

        // Update config
        let updated = update_project_config(
            &state_path,
            &binding.id,
            Some(vec!["codex".into()]),
            Some(SyncMode::Mirror),
        )
        .unwrap();
        assert_eq!(updated.agents, vec!["codex"]);
        assert_eq!(updated.sync_mode, SyncMode::Mirror);

        // Unbind
        unbind_project(&state_path, &binding.id).unwrap();
        assert!(load_sync_state(&state_path).unwrap().projects.is_empty());
    }

    #[test]
    fn plan_sync_managed_and_mirror_modes() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let project = tmp.path().join("proj");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&project).unwrap();

        write_store_skill(&store, "alpha", "Alpha", "v1");
        write_store_skill(&store, "db/beta", "Beta", "v1");
        write_store_skill(&store, "gamma", "Gamma", "v1");

        // External skill manually installed in project
        create_project_skill_dir(&project, "manual-external");

        let mut binding = bind_project(
            &state_path,
            &store,
            "backend",
            &project,
            vec!["claude-code".into()],
            SyncMode::Managed,
        )
        .unwrap();

        // Simulate prior sync of Alpha (unchanged), Beta (will modify), RemovedSkill (removed from slate)
        create_project_skill_dir(&project, "Alpha");
        create_project_skill_dir(&project, "Beta");
        create_project_skill_dir(&project, "RemovedSkill");

        let alpha_hash = compute_skill_hash(&store.join("alpha")).unwrap();
        binding.synced_skills.insert(
            "alpha".into(),
            SyncedSkillRecord {
                store_path: "alpha".into(),
                declared_name: "Alpha".into(),
                content_hash: alpha_hash,
                agents: vec!["claude-code".into()],
            },
        );
        binding.synced_skills.insert(
            "beta".into(),
            SyncedSkillRecord {
                store_path: "db/beta".into(),
                declared_name: "Beta".into(),
                content_hash: "sha256:stale".into(),
                agents: vec!["claude-code".into()],
            },
        );
        binding.synced_skills.insert(
            "removedskill".into(),
            SyncedSkillRecord {
                store_path: "old/removed".into(),
                declared_name: "RemovedSkill".into(),
                content_hash: "sha256:old".into(),
                agents: vec!["claude-code".into()],
            },
        );

        let slate = Slate {
            name: "backend".into(),
            skills: vec!["alpha".into(), "db/beta".into(), "gamma".into()],
        };

        // Managed mode: preserves manual-external
        let managed_plan = plan_sync(&binding, &slate, &store, None).unwrap();
        assert_eq!(managed_plan.unchanged, vec!["Alpha"]);
        assert_eq!(managed_plan.updated.len(), 1);
        assert_eq!(managed_plan.updated[0].declared_name, "Beta");
        assert_eq!(managed_plan.added.len(), 1);
        assert_eq!(managed_plan.added[0].declared_name, "Gamma");
        assert_eq!(managed_plan.removed, vec!["RemovedSkill"]);
        assert_eq!(managed_plan.external, vec!["manual-external"]);

        // Delete only Claude Code's link to Alpha -> Alpha needs installing again
        remove_agent_link(&project.join(".claude/skills/Alpha"));
        let missing_link_plan = plan_sync(&binding, &slate, &store, None).unwrap();
        let updated_names: Vec<&str> = missing_link_plan
            .updated
            .iter()
            .map(|i| i.declared_name.as_str())
            .collect();
        assert_eq!(updated_names, vec!["Alpha", "Beta"]);
        create_project_skill_dir_link(&project, "Alpha");

        // Delete Alpha from disk -> should move from unchanged to updated
        fs::remove_dir_all(project.join(".agents/skills/Alpha")).unwrap();
        let missing_on_disk_plan = plan_sync(&binding, &slate, &store, None).unwrap();
        let updated_names: Vec<&str> = missing_on_disk_plan
            .updated
            .iter()
            .map(|i| i.declared_name.as_str())
            .collect();
        assert_eq!(updated_names, vec!["Alpha", "Beta"]);

        // Mirror mode: marks external skill for removal, external list empty
        let mirror_plan = plan_sync(&binding, &slate, &store, Some(SyncMode::Mirror)).unwrap();
        assert!(mirror_plan.external.is_empty());
        assert_eq!(mirror_plan.removed, vec!["manual-external", "RemovedSkill"]);
    }

    #[test]
    fn plan_sync_refuses_duplicate_declared_name_and_missing_project_dir() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let project = tmp.path().join("proj");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&project).unwrap();

        write_store_skill(&store, "a/one", "SameName", "v1");
        write_store_skill(&store, "b/two", "samename", "v2");

        let binding = bind_project(
            &state_path,
            &store,
            "backend",
            &project,
            vec!["claude-code".into()],
            SyncMode::Managed,
        )
        .unwrap();

        let dup_slate = Slate {
            name: "backend".into(),
            skills: vec!["a/one".into(), "b/two".into()],
        };
        assert!(matches!(
            plan_sync(&binding, &dup_slate, &store, None),
            Err(CoreError::Conflict(_))
        ));

        // Remove project dir -> NotFound
        fs::remove_dir_all(&project).unwrap();
        let ok_slate = Slate {
            name: "backend".into(),
            skills: vec!["a/one".into()],
        };
        assert!(matches!(
            plan_sync(&binding, &ok_slate, &store, None),
            Err(CoreError::NotFound(_))
        ));
    }

    #[test]
    fn execute_sync_full_success_and_partial_failure_idempotency() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let project = tmp.path().join("proj");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&project).unwrap();

        write_store_skill(&store, "alpha", "alpha", "v1");
        write_store_skill(&store, "beta", "beta", "v1");

        let binding = bind_project(
            &state_path,
            &store,
            "backend",
            &project,
            vec!["claude-code".into(), "cursor".into()],
            SyncMode::Managed,
        )
        .unwrap();

        let slate = Slate {
            name: "backend".into(),
            skills: vec!["alpha".into(), "beta".into()],
        };

        // First attempt: beta fails, alpha succeeds
        let runner = MockSkillsRunner::new(true);
        runner.fail_when_arg_contains("beta");

        let plan1 = plan_sync(&binding, &slate, &store, None).unwrap();
        let res1 = execute_sync(&state_path, &store, &binding.id, &plan1, &runner).unwrap();
        assert_eq!(res1.succeeded, 1);
        assert_eq!(res1.failed, 1);

        // Persisted state has alpha, NOT beta
        let state_after_1 = load_sync_state(&state_path).unwrap();
        let b1 = &state_after_1.projects[0];
        assert!(b1.synced_skills.contains_key("alpha"));
        assert!(!b1.synced_skills.contains_key("beta"));
        assert!(b1.last_synced_at.is_some());

        // Second attempt: clear failure, re-plan -> only beta is added!
        runner.clear_failures();
        let plan2 = plan_sync(b1, &slate, &store, None).unwrap();
        assert_eq!(plan2.unchanged, vec!["alpha"]);
        assert_eq!(plan2.added.len(), 1);
        assert_eq!(plan2.added[0].declared_name, "beta");

        let res2 = execute_sync(&state_path, &store, &binding.id, &plan2, &runner).unwrap();
        assert_eq!(res2.succeeded, 1);
        assert_eq!(res2.failed, 0);

        // Verify summary is now UpToDate
        let state_after_2 = load_sync_state(&state_path).unwrap();
        let summaries = summarize_projects(&state_after_2, &slate, &store);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].status, ProjectSyncStatus::UpToDate);
        assert_eq!(summaries[0].pending_added, 0);

        // Verify CLI invocation shape
        let calls = runner.recorded_calls();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[2][0], "add");
        assert_eq!(calls[2][2], "-a");
        assert_eq!(calls[2][3], "claude-code");
        assert_eq!(calls[2][4], "cursor");
        assert_eq!(calls[2][5], "-y");
    }

    #[test]
    fn rename_and_delete_slate_bindings() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let proj1 = tmp.path().join("p1");
        let proj2 = tmp.path().join("p2");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&proj1).unwrap();
        fs::create_dir_all(&proj2).unwrap();

        bind_project(
            &state_path,
            &store,
            "Backend",
            &proj1,
            vec!["claude-code".into()],
            SyncMode::Managed,
        )
        .unwrap();
        bind_project(
            &state_path,
            &store,
            "Frontend",
            &proj2,
            vec!["cursor".into()],
            SyncMode::Managed,
        )
        .unwrap();

        rename_slate_bindings(&state_path, "backend", "API-Core").unwrap();
        let state = load_sync_state(&state_path).unwrap();
        assert_eq!(state.projects[0].slate_key, "api-core");
        assert_eq!(state.projects[1].slate_key, "frontend");

        delete_slate_bindings(&state_path, "API-Core").unwrap();
        let state = load_sync_state(&state_path).unwrap();
        assert_eq!(state.projects.len(), 1);
        assert_eq!(state.projects[0].slate_key, "frontend");
    }

    #[test]
    fn adding_agent_marks_previously_synced_skills_as_updated() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let project = tmp.path().join("proj");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&project).unwrap();

        write_store_skill(&store, "alpha", "alpha", "v1");

        let binding = bind_project(
            &state_path,
            &store,
            "backend",
            &project,
            vec!["claude-code".into()],
            SyncMode::Managed,
        )
        .unwrap();

        let slate = Slate {
            name: "backend".into(),
            skills: vec!["alpha".into()],
        };

        let runner = MockSkillsRunner::new(true);
        let plan1 = plan_sync(&binding, &slate, &store, None).unwrap();
        let res1 = execute_sync(&state_path, &store, &binding.id, &plan1, &runner).unwrap();
        assert_eq!(res1.succeeded, 1);

        // Immediately re-planning is unchanged
        let synced_binding = load_sync_state(&state_path).unwrap().projects.remove(0);
        let plan_same = plan_sync(&synced_binding, &slate, &store, None).unwrap();
        assert_eq!(plan_same.unchanged, vec!["alpha"]);
        assert!(plan_same.updated.is_empty());

        // Add a new target agent -> alpha must now be classified as updated
        let updated_binding = update_project_config(
            &state_path,
            &binding.id,
            Some(vec!["claude-code".into(), "cursor".into()]),
            None,
        )
        .unwrap();
        let plan_after_agent_change = plan_sync(&updated_binding, &slate, &store, None).unwrap();
        assert!(plan_after_agent_change.unchanged.is_empty());
        assert_eq!(plan_after_agent_change.updated.len(), 1);
        assert_eq!(plan_after_agent_change.updated[0].declared_name, "alpha");
    }

    #[test]
    fn plan_sync_rejects_path_traversal_in_slate_skills() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let project = tmp.path().join("proj");
        let outside = tmp.path().join("outside");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&project).unwrap();
        write_store_skill(tmp.path(), "outside", "outside", "v1");
        assert!(outside.is_dir());

        let binding = bind_project(
            &state_path,
            &store,
            "backend",
            &project,
            vec!["claude-code".into()],
            SyncMode::Managed,
        )
        .unwrap();

        let traversal_slate = Slate {
            name: "backend".into(),
            skills: vec!["../outside".into()],
        };
        assert!(matches!(
            plan_sync(&binding, &traversal_slate, &store, None),
            Err(CoreError::InvalidPath(_))
        ));

        let abs_slate = Slate {
            name: "backend".into(),
            skills: vec!["/etc/passwd".into()],
        };
        assert!(matches!(
            plan_sync(&binding, &abs_slate, &store, None),
            Err(CoreError::InvalidPath(_))
        ));
    }

    #[test]
    fn execute_sync_rejects_mismatched_project_path_and_out_of_store_skill_path() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let project_a = tmp.path().join("proj-a");
        let project_b = tmp.path().join("proj-b");
        let outside_skill = tmp.path().join("evil-skill");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&project_a).unwrap();
        fs::create_dir_all(&project_b).unwrap();
        write_store_skill(&store, "alpha", "alpha", "v1");
        write_store_skill(tmp.path(), "evil-skill", "evil", "v1");

        let binding = bind_project(
            &state_path,
            &store,
            "backend",
            &project_a,
            vec!["claude-code".into()],
            SyncMode::Managed,
        )
        .unwrap();

        let slate = Slate {
            name: "backend".into(),
            skills: vec!["alpha".into()],
        };
        let valid_plan = plan_sync(&binding, &slate, &store, None).unwrap();
        let runner = MockSkillsRunner::new(false);

        // Tampered project_path
        let mut bad_project_plan = valid_plan.clone();
        bad_project_plan.project_path = project_b.to_string_lossy().into_owned();
        assert!(matches!(
            execute_sync(&state_path, &store, &binding.id, &bad_project_plan, &runner),
            Err(CoreError::InvalidPath(_))
        ));
        assert!(runner.recorded_calls().is_empty());

        // Tampered abs_store_path pointing outside store_root
        let mut bad_store_plan = valid_plan;
        bad_store_plan.added[0].abs_store_path = Some(outside_skill.to_string_lossy().into_owned());
        assert!(matches!(
            execute_sync(&state_path, &store, &binding.id, &bad_store_plan, &runner),
            Err(CoreError::InvalidPath(_))
        ));
        assert!(runner.recorded_calls().is_empty());
    }
}
