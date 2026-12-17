use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::editor::compute_skill_hash;
use crate::error::{CoreError, CoreResult};
use crate::paths::{
    from_posix_subpath, is_same_or_inside_fs, is_symlink_or_junction, resolve_path,
};
use crate::runner::{CliRunner, CommandOutput};
use crate::slates::{GlobalSlate, Slate};
use crate::store::{read_skill, SKILL_FILE_NAME};

pub const SYNC_STATE_VERSION: u32 = 1;

static ID_COUNTER: AtomicU64 = AtomicU64::new(1);
static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

fn unique_temp_path(target: &Path) -> PathBuf {
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "sync-state.json".to_string());
    let tmp_name = format!(".{file_name}.{pid}.{seq}.tmp");
    match target.parent() {
        Some(parent) => parent.join(tmp_name),
        None => PathBuf::from(tmp_name),
    }
}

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
pub struct GlobalBinding {
    pub agents: Vec<String>,
    pub last_synced_at: Option<String>,
    #[serde(default)]
    pub synced_skills: BTreeMap<String, SyncedSkillRecord>,
}

impl Default for GlobalBinding {
    fn default() -> Self {
        Self {
            agents: vec!["claude-code".to_string()],
            last_synced_at: None,
            synced_skills: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStateFile {
    pub version: u32,
    #[serde(default)]
    pub projects: Vec<ProjectBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global: Option<GlobalBinding>,
}

impl Default for SyncStateFile {
    fn default() -> Self {
        Self {
            version: SYNC_STATE_VERSION,
            projects: Vec::new(),
            global: None,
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
    #[serde(default)]
    pub will_replace: bool,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalSummary {
    pub agents: Vec<String>,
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
pub struct GlobalSyncPlan {
    pub agents: Vec<String>,
    pub added: Vec<SyncActionItem>,
    pub updated: Vec<SyncActionItem>,
    pub removed: Vec<String>,
    pub unchanged: Vec<String>,
    pub external: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalSyncResult {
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
    let tmp = unique_temp_path(path);
    if let Err(err) = fs::write(&tmp, format!("{json}\n")) {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

fn validate_plan_abs_store_path(resolved_store: &Path, item: &SyncActionItem) -> CoreResult<()> {
    let abs_path = item.abs_store_path.as_deref().ok_or_else(|| {
        CoreError::InvalidPath(format!(
            "Missing absStorePath for skill \"{}\".",
            item.declared_name
        ))
    })?;
    let candidate = Path::new(abs_path);
    if !candidate.is_absolute()
        || candidate
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err(CoreError::InvalidPath(format!(
            "Refusing to sync non-canonical or traversal skill path: \"{abs_path}\""
        )));
    }
    let resolved_item = resolve_path(candidate);
    if resolved_item == resolved_store || !resolved_item.starts_with(resolved_store) {
        return Err(CoreError::InvalidPath(format!(
            "Refusing to sync skill path outside the store: \"{abs_path}\""
        )));
    }
    Ok(())
}

fn union_agents(primary: &[String], extra: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in primary.iter().chain(extra.iter()) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_lowercase()) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn stale_agents(prev_agents: &[String], target_agents: &[String]) -> Vec<String> {
    let target_keys: HashSet<String> = target_agents
        .iter()
        .map(|a| a.trim().to_lowercase())
        .filter(|a| !a.is_empty())
        .collect();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in prev_agents {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = trimmed.to_lowercase();
        if !target_keys.contains(&key) && seen.insert(key) {
            out.push(trimmed.to_string());
        }
    }
    out
}

pub(crate) fn normalize_agents(agents: &[String]) -> CoreResult<Vec<String>> {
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

pub(crate) fn validate_store_skill_entry(
    store_root: &Path,
    entry: &str,
) -> CoreResult<std::path::PathBuf> {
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

pub(crate) fn now_iso8601() -> String {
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

pub fn update_global_config(state_path: &Path, agents: Vec<String>) -> CoreResult<GlobalBinding> {
    let normalized = normalize_agents(&agents)?;
    let mut state = load_sync_state(state_path)?;
    let binding = state.global.get_or_insert_with(GlobalBinding::default);
    binding.agents = normalized;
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

/// Normalizes a skill name to the directory name used on disk by `skills` 1.11.0
/// (`diagnostics.mjs`'s `sanitizeName`): lowercase, collapse runs outside `[a-z0-9._]` to `-`,
/// trim leading/trailing `.` and `-`, and truncate to 255 chars. Falls back to Unicode
/// alphanumeric preservation or `"unnamed-skill"` when no ASCII `[a-z0-9]` remains.
pub(crate) fn sanitize_skill_name(name: &str) -> String {
    let lowered = name.to_lowercase();
    let mut ascii_out = String::with_capacity(lowered.len());
    let mut prev_dash = false;
    for ch in lowered.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '.' || ch == '_' {
            ascii_out.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            ascii_out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = ascii_out.trim_matches(|c| c == '.' || c == '-');
    let truncated: String = trimmed.chars().take(255).collect();
    if truncated
        .chars()
        .any(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    {
        return truncated;
    }

    // Fallback for purely non-ASCII skill names (e.g. CJK): preserve Unicode alphanumerics.
    let mut unicode_out = String::with_capacity(lowered.len());
    let mut prev_u_dash = false;
    for ch in lowered.chars() {
        if ch.is_alphanumeric() || ch == '.' || ch == '_' {
            unicode_out.push(ch);
            prev_u_dash = false;
        } else if !prev_u_dash {
            unicode_out.push('-');
            prev_u_dash = true;
        }
    }
    let u_trimmed = unicode_out.trim_matches(|c| c == '.' || c == '-');
    let u_truncated: String = u_trimmed.chars().take(255).collect();
    if u_truncated.chars().any(|c| c.is_alphanumeric()) {
        u_truncated
    } else if !truncated.is_empty() {
        truncated
    } else {
        "unnamed-skill".to_string()
    }
}

/// The effective project directory where `skills` 1.11.0 installs and reads skills for `agent`.
fn effective_project_agent_skills_dir(agent: &str, project_dir: &Path) -> PathBuf {
    match agent.trim().to_lowercase().as_str() {
        "claude-code" => project_dir.join(".claude").join("skills"),
        "windsurf" => project_dir.join(".windsurf").join("skills"),
        // cursor, codex, antigravity, github-copilot, gemini-cli, and other agents
        // all read `<project>/.agents/skills` in `skills` 1.11.0.
        _ => project_dir.join(".agents").join("skills"),
    }
}

fn unique_effective_project_dirs(agents: &[String], project_dir: &Path) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut dirs = Vec::new();
    for agent in agents {
        let dir = effective_project_agent_skills_dir(agent, project_dir);
        if seen.insert(dir.clone()) {
            dirs.push(dir);
        }
    }
    dirs
}

fn list_installed_skills_in_dir(skills_dir: &Path) -> BTreeMap<String, String> {
    let mut installed = BTreeMap::new();
    let Ok(entries) = fs::read_dir(skills_dir) else {
        return installed;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let is_dir_or_symlink = path.is_dir() || is_symlink_or_junction(&path);
        if is_dir_or_symlink {
            installed.insert(name.to_lowercase(), name);
        }
    }
    installed
}

fn lookup_installed_skill<'a>(
    installed: &'a BTreeMap<String, String>,
    declared_name: &str,
) -> Option<&'a str> {
    let sanitized = sanitize_skill_name(declared_name);
    if let Some(disk_name) = installed.get(&sanitized) {
        return Some(disk_name.as_str());
    }
    let raw_lower = declared_name.trim().to_lowercase();
    if raw_lower != sanitized {
        if let Some(disk_name) = installed.get(&raw_lower) {
            return Some(disk_name.as_str());
        }
    }
    None
}

fn find_synced_skill_key(
    synced_skills: &BTreeMap<String, SyncedSkillRecord>,
    skill_name: &str,
) -> Option<String> {
    let lower = skill_name.trim().to_lowercase();
    if synced_skills.contains_key(&lower) {
        return Some(lower);
    }
    let target_sanitized = sanitize_skill_name(skill_name);
    synced_skills
        .iter()
        .find(|(k, record)| {
            sanitize_skill_name(k) == target_sanitized
                || (!record.declared_name.is_empty()
                    && sanitize_skill_name(&record.declared_name) == target_sanitized)
        })
        .map(|(k, _)| k.clone())
}

fn resolve_disk_remove_name(skill_name: &str, dirs: &[PathBuf]) -> String {
    for dir in dirs {
        let installed = list_installed_skills_in_dir(dir);
        if let Some(disk_name) = lookup_installed_skill(&installed, skill_name) {
            return disk_name.to_string();
        }
    }
    sanitize_skill_name(skill_name)
}

fn find_matching_entries_in_dirs(skill_name: &str, dirs: &[PathBuf]) -> Vec<PathBuf> {
    let sanitized = sanitize_skill_name(skill_name);
    let raw_lower = skill_name.trim().to_lowercase();
    let mut seen = HashSet::new();
    let mut matches = Vec::new();
    for dir in dirs {
        let installed = list_installed_skills_in_dir(dir);
        for key in [&sanitized, &raw_lower] {
            if let Some(disk_name) = installed.get(key) {
                let candidate = dir.join(disk_name);
                if candidate.symlink_metadata().is_ok() && seen.insert(candidate.clone()) {
                    matches.push(candidate);
                }
            }
        }
    }
    matches
}

pub(crate) fn unlink_symlink_path(path: &Path) -> CoreResult<()> {
    #[cfg(windows)]
    {
        if path.is_dir() {
            fs::remove_dir(path)?;
        } else if let Err(err) = fs::remove_file(path) {
            fs::remove_dir(path).map_err(|_| err)?;
        }
    }
    #[cfg(not(windows))]
    {
        fs::remove_file(path)?;
    }
    Ok(())
}

/// Returns `true` when `dir` holds anything `compute_skill_hash` ignores or the importer drops
/// (dotfiles such as `.git` or `.env`, and symlinks), so an equal hash does not prove that the
/// folder can be overwritten without losing data. `.DS_Store` does not count.
fn has_unhashed_entries(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return true;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return true;
        };
        let name = entry.file_name();
        if name == ".DS_Store" {
            continue;
        }
        let path = entry.path();
        if name.to_string_lossy().starts_with('.') || is_symlink_or_junction(&path) {
            return true;
        }
        if path.is_dir() && has_unhashed_entries(&path) {
            return true;
        }
    }
    false
}

/// Clears entries named `declared_name` out of `dirs` without losing data: symlinks are unlinked
/// without touching their targets, and local real directories are moved to the system trash via
/// `trash_fn`. When `only_if_differs_from_hash` is `Some(expected_hash)`, only local real
/// directories whose content differs from `expected_hash`, cannot be hashed, or include files
/// the hash does not cover are trashed, leaving identical copies and symlinks untouched.
pub(crate) fn trash_or_unlink_global_entries<F>(
    declared_name: &str,
    dirs: &[PathBuf],
    only_if_differs_from_hash: Option<&str>,
    trash_fn: &mut F,
) -> CoreResult<()>
where
    F: FnMut(&Path) -> CoreResult<()>,
{
    let matching = find_matching_entries_in_dirs(declared_name, dirs);
    if matching.is_empty() {
        return Ok(());
    }

    if only_if_differs_from_hash.is_none() {
        // First pass: unlink any direct symlinks/junctions without touching their targets.
        for path in &matching {
            if path.symlink_metadata().is_err() {
                continue;
            }
            if is_symlink_or_junction(path) {
                unlink_symlink_path(path)?;
            }
        }
    }

    // Second pass: move local real directories to the system trash.
    for path in &matching {
        if path.symlink_metadata().is_err() {
            continue;
        }
        if is_symlink_or_junction(path) {
            continue;
        }
        if let Some(expected_hash) = only_if_differs_from_hash {
            let differs = match compute_skill_hash(path) {
                Ok(local_hash) => local_hash != expected_hash || has_unhashed_entries(path),
                Err(_) => true,
            };
            if !differs {
                continue;
            }
        }
        trash_fn(path)?;
    }

    Ok(())
}

fn expand_tilde(raw: &str, home_dir: &Path) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~" {
        home_dir.to_path_buf()
    } else if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        home_dir.join(rest)
    } else {
        PathBuf::from(trimmed)
    }
}

/// The effective global directory where `skills` 1.11.0 installs and reads skills for `agent`.
pub(crate) fn effective_global_agent_skills_dir(
    agent: &str,
    home_dir: &Path,
    claude_config_dir: Option<&str>,
) -> PathBuf {
    match agent.trim().to_lowercase().as_str() {
        "claude-code" => {
            if let Some(cfg) = claude_config_dir.map(str::trim).filter(|s| !s.is_empty()) {
                expand_tilde(cfg, home_dir).join("skills")
            } else {
                home_dir.join(".claude").join("skills")
            }
        }
        "windsurf" => home_dir.join(".codeium").join("windsurf").join("skills"),
        "antigravity" | "antigravity-cli" => home_dir.join(".gemini").join("config").join("skills"),
        // cursor, codex, github-copilot, gemini-cli, and other universal/custom agents
        // all read `~/.agents/skills` in `skills` 1.11.0 (`readsCanonicalGlobally`).
        _ => home_dir.join(".agents").join("skills"),
    }
}

/// Every global directory that `skills add -g` writes to for `agents`. With more than one target
/// directory the CLI installs into the shared `~/.agents/skills` and links the others to it, so
/// the shared directory is included even when no selected agent reads it.
pub(crate) fn global_install_dirs(
    agents: &[String],
    home_dir: &Path,
    claude_config_dir: Option<&str>,
) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut dirs = Vec::new();
    for agent in agents {
        let dir = effective_global_agent_skills_dir(agent, home_dir, claude_config_dir);
        if seen.insert(dir.clone()) {
            dirs.push(dir);
        }
    }
    let shared = home_dir.join(".agents").join("skills");
    if dirs.len() > 1 && !seen.contains(&shared) {
        dirs.push(shared);
    }
    dirs
}

/// Uninstalls a global skill that Slate installed into `owned_dirs`, clearing it from
/// `sweep_dirs` (a subset of `owned_dirs`). `skills remove -g` also deletes the copy in
/// `~/.agents/skills` whether or not Slate put it there, so the CLI is skipped when that copy
/// is not Slate's. Anything the CLI keeps for other agents is moved to the trash.
#[allow(clippy::too_many_arguments)]
fn remove_owned_global_skill<F>(
    skill_name: &str,
    cli_agents: &[String],
    owned_dirs: &[PathBuf],
    sweep_dirs: &[PathBuf],
    home_dir: &Path,
    runner: &dyn CliRunner,
    trash_fn: &mut F,
) -> Result<CommandOutput, (CommandOutput, String)>
where
    F: FnMut(&Path) -> CoreResult<()>,
{
    let mut output = CommandOutput {
        status: 0,
        stdout: String::new(),
        stderr: String::new(),
    };
    let shared = home_dir.join(".agents").join("skills");
    let shared_is_foreign = !owned_dirs.contains(&shared)
        && !find_matching_entries_in_dirs(skill_name, &[shared]).is_empty();
    if !shared_is_foreign {
        let remove_arg = resolve_disk_remove_name(skill_name, owned_dirs);
        let mut args: Vec<&str> = vec!["remove", remove_arg.as_str(), "-g", "-a"];
        args.extend(cli_agents.iter().map(String::as_str));
        args.push("-y");
        match runner.run("skills", &args, None, &[]) {
            Ok(out) if out.success() => output = out,
            Ok(out) => {
                let message = format!("`skills remove` exited with status {}", out.status);
                return Err((out, message));
            }
            Err(err) => return Err((output, err.to_string())),
        }
    }

    if let Err(err) = trash_or_unlink_global_entries(skill_name, sweep_dirs, None, trash_fn) {
        return Err((output, err.to_string()));
    }
    let remaining = find_matching_entries_in_dirs(skill_name, sweep_dirs);
    if !remaining.is_empty() {
        let paths: Vec<String> = remaining.iter().map(|p| p.display().to_string()).collect();
        let message = format!(
            "\"{skill_name}\" still exists on disk at: {}",
            paths.join(", ")
        );
        return Err((output, message));
    }
    Ok(output)
}

/// Legacy/manual global directory mapping used by `global_skills.rs` when scanning for
/// pre-existing unmanaged skills (includes `~/.cursor/skills`, `~/.copilot/skills`, etc.
/// where users or older CLI versions may have placed skills manually).
pub(crate) fn global_agent_skills_dir(
    agent: &str,
    home_dir: &Path,
    claude_config_dir: Option<&str>,
) -> Option<PathBuf> {
    match agent.trim().to_lowercase().as_str() {
        "claude-code" => {
            if let Some(cfg) = claude_config_dir.map(str::trim).filter(|s| !s.is_empty()) {
                Some(expand_tilde(cfg, home_dir).join("skills"))
            } else {
                Some(home_dir.join(".claude").join("skills"))
            }
        }
        "cursor" => Some(home_dir.join(".cursor").join("skills")),
        "windsurf" => Some(home_dir.join(".codeium").join("windsurf").join("skills")),
        "antigravity" | "antigravity-cli" => {
            Some(home_dir.join(".gemini").join("config").join("skills"))
        }
        "gemini-cli" => Some(home_dir.join(".gemini").join("skills")),
        "github-copilot" => Some(home_dir.join(".copilot").join("skills")),
        "codex" => None,
        _ => None,
    }
}

pub(crate) fn resolve_home_dir() -> CoreResult<PathBuf> {
    dirs::home_dir().ok_or_else(|| {
        CoreError::InvalidPath("Could not determine the user home directory.".to_string())
    })
}

pub(crate) fn env_claude_config_dir() -> Option<String> {
    std::env::var("CLAUDE_CONFIG_DIR").ok()
}

fn resolve_slate_skills(
    slate_label: &str,
    skills: &[String],
    store_root: &Path,
) -> CoreResult<BTreeMap<String, ResolvedSlateSkill>> {
    let mut current_skills: BTreeMap<String, ResolvedSlateSkill> = BTreeMap::new();
    let mut seen_names: HashMap<String, String> = HashMap::new();

    for entry in skills {
        let skill_dir = validate_store_skill_entry(store_root, entry)?;
        if !skill_dir.is_dir() || !skill_dir.join(SKILL_FILE_NAME).is_file() {
            return Err(CoreError::NotFound(format!(
                "Skill \"{entry}\" in slate \"{slate_label}\" is missing from the store.",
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
                "Slate \"{slate_label}\" contains duplicate skill name \"{declared_name}\" ({prev_path} and {entry}).",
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
    Ok(current_skills)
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
    let current_skills = resolve_slate_skills(&slate.name, &slate.skills, store_root)?;

    let effective_dirs = unique_effective_project_dirs(&agents, project_dir);
    let installed_by_dir: Vec<(PathBuf, BTreeMap<String, String>)> = effective_dirs
        .iter()
        .map(|dir| (dir.clone(), list_installed_skills_in_dir(dir)))
        .collect();
    let mut installed_on_disk: BTreeMap<String, String> = BTreeMap::new();
    for (_, installed) in &installed_by_dir {
        for (k, v) in installed {
            installed_on_disk
                .entry(k.clone())
                .or_insert_with(|| v.clone());
        }
    }
    let mode = mode_override.unwrap_or(binding.sync_mode);

    let mut added = Vec::new();
    let mut updated = Vec::new();
    let mut unchanged = Vec::new();

    let configured_agent_keys = canonical_agent_keys(&agents);
    // Installed in every configured agent's effective project skills directory;
    // `exists` follows symlinks, so a deleted or dangling link counts as missing.
    let present_for_all_agents = |declared_name: &str| {
        installed_by_dir.iter().all(|(dir, installed)| {
            lookup_installed_skill(installed, declared_name)
                .map(|disk_name| dir.join(disk_name).exists())
                .unwrap_or(false)
        })
    };

    for (key, skill) in &current_skills {
        let item = SyncActionItem {
            declared_name: skill.declared_name.clone(),
            store_path: Some(skill.store_path.clone()),
            abs_store_path: Some(skill.abs_store_path.clone()),
            content_hash: Some(skill.content_hash.clone()),
            will_replace: false,
        };
        match binding.synced_skills.get(key) {
            None => {
                added.push(item);
            }
            Some(prev) => {
                let present_on_disk = present_for_all_agents(&skill.declared_name);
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
            } else if let Some(disk_name) = lookup_installed_skill(&installed_on_disk, key) {
                disk_name.to_string()
            } else {
                key.clone()
            };
            removed_map.insert(key.clone(), remove_name);
        }
    }

    let mut managed_disk_keys: HashSet<String> = HashSet::new();
    for (key, skill) in &current_skills {
        managed_disk_keys.insert(key.clone());
        managed_disk_keys.insert(sanitize_skill_name(&skill.declared_name));
    }
    for (key, remove_name) in &removed_map {
        managed_disk_keys.insert(key.clone());
        managed_disk_keys.insert(sanitize_skill_name(remove_name));
    }

    let mut external = Vec::new();
    for (disk_key, disk_name) in &installed_on_disk {
        if managed_disk_keys.contains(disk_key) {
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
        validate_plan_abs_store_path(&resolved_store, item)?;
    }

    let mut sorted_agents = agents.clone();
    sorted_agents.sort_by_key(|a| a.to_lowercase());

    let mut outcomes = Vec::new();
    let mut succeeded = 0usize;
    let mut failed = 0usize;

    // 1. Removals first
    for skill_name in &plan.removed {
        let matched_key =
            find_synced_skill_key(&state.projects[binding_idx].synced_skills, skill_name);
        let prev_agents = matched_key
            .as_deref()
            .and_then(|k| state.projects[binding_idx].synced_skills.get(k))
            .map(|r| r.agents.as_slice())
            .unwrap_or(&[]);
        let remove_agents = union_agents(&agents, prev_agents);
        let project_check_dirs = unique_effective_project_dirs(&remove_agents, &project_dir);
        let remove_arg = resolve_disk_remove_name(skill_name, &project_check_dirs);

        let mut args: Vec<&str> = Vec::with_capacity(remove_agents.len() + 4);
        args.push("remove");
        args.push(remove_arg.as_str());
        args.push("-a");
        for agent in &remove_agents {
            args.push(agent.as_str());
        }
        args.push("-y");

        match runner.run("skills", &args, Some(&project_dir), &[]) {
            Ok(out) if out.success() => {
                let remaining = find_matching_entries_in_dirs(skill_name, &project_check_dirs);
                if !remaining.is_empty() {
                    let paths_list: Vec<String> =
                        remaining.iter().map(|p| p.display().to_string()).collect();
                    failed += 1;
                    outcomes.push(SyncStepOutcome {
                        action: "remove".to_string(),
                        skill_name: skill_name.clone(),
                        success: false,
                        stdout: out.stdout,
                        stderr: out.stderr,
                        error: Some(format!(
                            "`skills remove` exited 0, but \"{skill_name}\" still exists on disk at: {}",
                            paths_list.join(", ")
                        )),
                    });
                    continue;
                }
                succeeded += 1;
                let binding = &mut state.projects[binding_idx];
                let key_to_remove = matched_key.unwrap_or_else(|| skill_name.to_lowercase());
                binding.synced_skills.remove(&key_to_remove);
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

/// Plans a global sync against an explicit `home_dir` (and optional `CLAUDE_CONFIG_DIR`),
/// always using Managed mode so external global skills are never deleted.
fn plan_global_sync_with_home(
    binding: &GlobalBinding,
    global_slate: &GlobalSlate,
    store_root: &Path,
    home_dir: &Path,
    claude_config_dir: Option<&str>,
) -> CoreResult<GlobalSyncPlan> {
    let agents = normalize_agents(&binding.agents)?;
    let current_skills = resolve_slate_skills("Global", &global_slate.skills, store_root)?;

    let effective_dirs = global_install_dirs(&agents, home_dir, claude_config_dir);
    let installed_by_dir: Vec<(PathBuf, BTreeMap<String, String>)> = effective_dirs
        .iter()
        .map(|dir| (dir.clone(), list_installed_skills_in_dir(dir)))
        .collect();
    let mut installed_on_disk: BTreeMap<String, String> = BTreeMap::new();
    for (_, installed) in &installed_by_dir {
        for (k, v) in installed {
            installed_on_disk
                .entry(k.clone())
                .or_insert_with(|| v.clone());
        }
    }

    let mut added = Vec::new();
    let mut updated = Vec::new();
    let mut unchanged = Vec::new();

    let configured_agent_keys = canonical_agent_keys(&agents);
    let present_for_all_agents = |declared_name: &str| {
        installed_by_dir.iter().all(|(dir, installed)| {
            lookup_installed_skill(installed, declared_name)
                .map(|disk_name| dir.join(disk_name).exists())
                .unwrap_or(false)
        })
    };
    let exists_in_any_agent_dir = |declared_name: &str| {
        installed_by_dir
            .iter()
            .any(|(_, installed)| lookup_installed_skill(installed, declared_name).is_some())
    };

    for (key, skill) in &current_skills {
        let mut item = SyncActionItem {
            declared_name: skill.declared_name.clone(),
            store_path: Some(skill.store_path.clone()),
            abs_store_path: Some(skill.abs_store_path.clone()),
            content_hash: Some(skill.content_hash.clone()),
            will_replace: false,
        };
        match binding.synced_skills.get(key) {
            None => {
                item.will_replace = exists_in_any_agent_dir(&skill.declared_name);
                added.push(item);
            }
            Some(prev) => {
                let present_on_disk = present_for_all_agents(&skill.declared_name);
                let agents_changed = canonical_agent_keys(&prev.agents) != configured_agent_keys;
                let prev_effective_dirs: HashSet<PathBuf> =
                    global_install_dirs(&prev.agents, home_dir, claude_config_dir)
                        .into_iter()
                        .collect();
                let will_replace_new_agent_dir = installed_by_dir.iter().any(|(dir, installed)| {
                    !prev_effective_dirs.contains(dir)
                        && lookup_installed_skill(installed, &skill.declared_name).is_some()
                });
                if will_replace_new_agent_dir {
                    item.will_replace = true;
                }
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
            } else if let Some(disk_name) = lookup_installed_skill(&installed_on_disk, key) {
                disk_name.to_string()
            } else {
                key.clone()
            };
            removed_map.insert(key.clone(), remove_name);
        }
    }

    let mut managed_disk_keys: HashSet<String> = HashSet::new();
    for (key, skill) in &current_skills {
        managed_disk_keys.insert(key.clone());
        managed_disk_keys.insert(sanitize_skill_name(&skill.declared_name));
    }
    for (key, remove_name) in &removed_map {
        managed_disk_keys.insert(key.clone());
        managed_disk_keys.insert(sanitize_skill_name(remove_name));
    }

    let mut external = Vec::new();
    for (disk_key, disk_name) in &installed_on_disk {
        if managed_disk_keys.contains(disk_key) {
            continue;
        }
        // Global sync is strictly Managed: never schedule external global skills for removal.
        external.push(disk_name.clone());
    }

    let removed: Vec<String> = removed_map.into_values().collect();
    external.sort_by_key(|s| s.to_lowercase());

    Ok(GlobalSyncPlan {
        agents,
        added,
        updated,
        removed,
        unchanged,
        external,
    })
}

pub fn plan_global_sync(
    binding: &GlobalBinding,
    global_slate: &GlobalSlate,
    store_root: &Path,
) -> CoreResult<GlobalSyncPlan> {
    let home_dir = resolve_home_dir()?;
    let claude_config_dir = env_claude_config_dir();
    plan_global_sync_with_home(
        binding,
        global_slate,
        store_root,
        &home_dir,
        claude_config_dir.as_deref(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn execute_global_sync_with_home<F>(
    state_path: &Path,
    store_root: &Path,
    plan: &GlobalSyncPlan,
    runner: &dyn CliRunner,
    home_dir: &Path,
    claude_config_dir: Option<&str>,
    mut trash_fn: F,
) -> CoreResult<GlobalSyncResult>
where
    F: FnMut(&Path) -> CoreResult<()>,
{
    let agents = normalize_agents(&plan.agents)?;

    let resolved_store = resolve_path(store_root);
    for item in plan.added.iter().chain(plan.updated.iter()) {
        validate_plan_abs_store_path(&resolved_store, item)?;
    }

    let mut state = load_sync_state(state_path)?;
    let mut sorted_agents = agents.clone();
    sorted_agents.sort_by_key(|a| a.to_lowercase());
    let target_dirs = global_install_dirs(&agents, home_dir, claude_config_dir);

    let mut outcomes = Vec::new();
    let mut succeeded = 0usize;
    let mut failed = 0usize;

    // 1. Removals first
    for skill_name in &plan.removed {
        let matched_key = state
            .global
            .as_ref()
            .and_then(|g| find_synced_skill_key(&g.synced_skills, skill_name));
        // Only uninstall what Slate recorded installing; the plan may be stale.
        let recorded = matched_key.and_then(|key| {
            let record = state.global.as_ref()?.synced_skills.get(&key)?;
            Some((key, record.agents.clone()))
        });
        let Some((key, recorded_agents)) = recorded else {
            failed += 1;
            outcomes.push(SyncStepOutcome {
                action: "remove".to_string(),
                skill_name: skill_name.clone(),
                success: false,
                stdout: String::new(),
                stderr: String::new(),
                error: Some(format!(
                    "\"{skill_name}\" was not installed by Slate, so it was left in place."
                )),
            });
            continue;
        };
        let remove_agents = if recorded_agents.is_empty() {
            agents.clone()
        } else {
            recorded_agents
        };
        let owned_dirs = global_install_dirs(&remove_agents, home_dir, claude_config_dir);

        match remove_owned_global_skill(
            skill_name,
            &remove_agents,
            &owned_dirs,
            &owned_dirs,
            home_dir,
            runner,
            &mut trash_fn,
        ) {
            Ok(out) => {
                succeeded += 1;
                if let Some(binding) = state.global.as_mut() {
                    binding.synced_skills.remove(&key);
                    binding.last_synced_at = Some(now_iso8601());
                }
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
            Err((out, message)) => {
                failed += 1;
                outcomes.push(SyncStepOutcome {
                    action: "remove".to_string(),
                    skill_name: skill_name.clone(),
                    success: false,
                    stdout: out.stdout,
                    stderr: out.stderr,
                    error: Some(message),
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

        // When adding a skill that already exists unmanaged on disk in target agent dirs,
        // move any local real directory to the system trash (and unlink symlinks) before
        // `skills add -g` overwrites it.
        if action == "add" {
            if let Err(err) = trash_or_unlink_global_entries(
                &item.declared_name,
                &target_dirs,
                None,
                &mut trash_fn,
            ) {
                failed += 1;
                outcomes.push(SyncStepOutcome {
                    action: action.to_string(),
                    skill_name: item.declared_name.clone(),
                    success: false,
                    stdout: String::new(),
                    stderr: String::new(),
                    error: Some(format!(
                        "Failed to move existing global skill \"{}\" to trash before replacing: {err}",
                        item.declared_name
                    )),
                });
                continue;
            }
        }

        // When updating a skill whose target agents changed:
        // 1) remove stale agent links first (if target agents shrunk);
        // 2) trash/unlink any unmanaged pre-existing copies in newly added effective agent dirs.
        if action == "update" {
            let prev_agents: Vec<String> = state
                .global
                .as_ref()
                .and_then(|g| {
                    find_synced_skill_key(&g.synced_skills, &item.declared_name)
                        .and_then(|k| g.synced_skills.get(&k))
                })
                .map(|prev| prev.agents.clone())
                .unwrap_or_default();
            let prev_dirs = global_install_dirs(&prev_agents, home_dir, claude_config_dir);
            let stale_dirs: Vec<PathBuf> = prev_dirs
                .iter()
                .filter(|dir| !target_dirs.contains(dir))
                .cloned()
                .collect();
            if !stale_dirs.is_empty() {
                if let Err((out, message)) = remove_owned_global_skill(
                    &item.declared_name,
                    &stale_agents(&prev_agents, &agents),
                    &prev_dirs,
                    &stale_dirs,
                    home_dir,
                    runner,
                    &mut trash_fn,
                ) {
                    failed += 1;
                    outcomes.push(SyncStepOutcome {
                        action: action.to_string(),
                        skill_name: item.declared_name.clone(),
                        success: false,
                        stdout: out.stdout,
                        stderr: out.stderr,
                        error: Some(message),
                    });
                    continue;
                }
            }

            let new_dirs: Vec<PathBuf> = target_dirs
                .iter()
                .filter(|dir| !prev_dirs.contains(dir))
                .cloned()
                .collect();
            if !new_dirs.is_empty() {
                if let Err(err) = trash_or_unlink_global_entries(
                    &item.declared_name,
                    &new_dirs,
                    None,
                    &mut trash_fn,
                ) {
                    failed += 1;
                    outcomes.push(SyncStepOutcome {
                        action: action.to_string(),
                        skill_name: item.declared_name.clone(),
                        success: false,
                        stdout: String::new(),
                        stderr: String::new(),
                        error: Some(format!(
                            "Failed to move existing global skill \"{}\" to trash before replacing in new agent directory: {err}",
                            item.declared_name
                        )),
                    });
                    continue;
                }
            }
        }

        let mut args: Vec<&str> = Vec::with_capacity(agents.len() + 5);
        args.push("add");
        args.push(abs_store_path);
        args.push("-g");
        args.push("-a");
        for agent in &agents {
            args.push(agent.as_str());
        }
        args.push("-y");

        match runner.run("skills", &args, None, &[]) {
            Ok(out) if out.success() => {
                succeeded += 1;
                let binding = state.global.get_or_insert_with(|| GlobalBinding {
                    agents: agents.clone(),
                    last_synced_at: None,
                    synced_skills: BTreeMap::new(),
                });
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
        let binding = state.global.get_or_insert_with(|| GlobalBinding {
            agents: agents.clone(),
            last_synced_at: None,
            synced_skills: BTreeMap::new(),
        });
        if binding.last_synced_at.is_none() {
            binding.last_synced_at = Some(now_iso8601());
            save_sync_state(state_path, &state)?;
        }
    }

    Ok(GlobalSyncResult {
        outcomes,
        succeeded,
        failed,
    })
}

pub fn execute_global_sync(
    state_path: &Path,
    store_root: &Path,
    plan: &GlobalSyncPlan,
    runner: &dyn CliRunner,
) -> CoreResult<GlobalSyncResult> {
    let home_dir = resolve_home_dir()?;
    let claude_config_dir = env_claude_config_dir();
    execute_global_sync_with_home(
        state_path,
        store_root,
        plan,
        runner,
        &home_dir,
        claude_config_dir.as_deref(),
        |path| trash::delete(path).map_err(|e| CoreError::Io(e.to_string())),
    )
}

fn summarize_global_with_home(
    state: &SyncStateFile,
    global_slate: &GlobalSlate,
    store_root: &Path,
    home_dir: &Path,
    claude_config_dir: Option<&str>,
) -> GlobalSummary {
    let binding = state.global.clone().unwrap_or_default();
    let (status, pending_added, pending_updated, pending_removed, error) =
        match plan_global_sync_with_home(
            &binding,
            global_slate,
            store_root,
            home_dir,
            claude_config_dir,
        ) {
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
        };

    GlobalSummary {
        agents: binding.agents,
        last_synced_at: binding.last_synced_at,
        synced_skills: binding.synced_skills,
        status,
        pending_added,
        pending_updated,
        pending_removed,
        error,
    }
}

pub fn summarize_global(
    state: &SyncStateFile,
    global_slate: &GlobalSlate,
    store_root: &Path,
) -> GlobalSummary {
    let home_dir = match resolve_home_dir() {
        Ok(dir) => dir,
        Err(err) => {
            let binding = state.global.clone().unwrap_or_default();
            return GlobalSummary {
                agents: binding.agents,
                last_synced_at: binding.last_synced_at,
                synced_skills: binding.synced_skills,
                status: ProjectSyncStatus::Invalid,
                pending_added: 0,
                pending_updated: 0,
                pending_removed: 0,
                error: Some(err.to_string()),
            };
        }
    };
    let claude_config_dir = env_claude_config_dir();
    summarize_global_with_home(
        state,
        global_slate,
        store_root,
        &home_dir,
        claude_config_dir.as_deref(),
    )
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
        let yaml_name = serde_json::to_string(declared_name).unwrap();
        fs::write(
            dir.join(SKILL_FILE_NAME),
            format!("---\nname: {yaml_name}\ndescription: test\n---\n{body}\n"),
        )
        .unwrap();
    }

    fn create_project_skill_for_agents(project_dir: &Path, name: &str, agents: &[&str]) {
        let dir_name = sanitize_skill_name(name);
        let yaml_name = serde_json::to_string(name).unwrap();
        let agent_strings: Vec<String> = agents.iter().map(|s| s.to_string()).collect();
        let eff_dirs = unique_effective_project_dirs(&agent_strings, project_dir);
        for eff_dir in eff_dirs {
            let dir = eff_dir.join(&dir_name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join(SKILL_FILE_NAME),
                format!("---\nname: {yaml_name}\n---\n"),
            )
            .unwrap();
        }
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
        cwds: Mutex<Vec<Option<PathBuf>>>,
        fail_on_substr: Mutex<HashSet<String>>,
        simulate_fs: bool,
        global_home: Option<PathBuf>,
        claude_config_dir: Option<String>,
        keep_shared_on_remove: Mutex<bool>,
    }

    impl MockSkillsRunner {
        fn new(simulate_fs: bool) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                cwds: Mutex::new(Vec::new()),
                fail_on_substr: Mutex::new(HashSet::new()),
                simulate_fs,
                global_home: None,
                claude_config_dir: None,
                keep_shared_on_remove: Mutex::new(false),
            }
        }

        fn new_global(home_dir: PathBuf, claude_config_dir: Option<String>) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                cwds: Mutex::new(Vec::new()),
                fail_on_substr: Mutex::new(HashSet::new()),
                simulate_fs: true,
                global_home: Some(home_dir),
                claude_config_dir,
                keep_shared_on_remove: Mutex::new(false),
            }
        }

        fn set_keep_shared_on_remove(&self, keep: bool) {
            *self.keep_shared_on_remove.lock().unwrap() = keep;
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

        fn recorded_cwds(&self) -> Vec<Option<PathBuf>> {
            self.cwds.lock().unwrap().clone()
        }
    }

    /// Simulates real `skills` 1.11.0 global install behavior: writes to the directories the
    /// agents read using `sanitize_skill_name(name)`, plus `~/.agents/skills` when there is more
    /// than one (never when only `claude-code` or `windsurf` is selected), and never creates
    /// `~/.cursor/skills`.
    fn create_global_skill_for_agents(
        home_dir: &Path,
        name: &str,
        agents: &[&str],
        claude_config_dir: Option<&str>,
    ) {
        let dir_name = sanitize_skill_name(name);
        let yaml_name = serde_json::to_string(name).unwrap();
        let agent_strings: Vec<String> = agents.iter().map(|s| s.to_string()).collect();
        let eff_dirs = global_install_dirs(&agent_strings, home_dir, claude_config_dir);
        for eff_dir in eff_dirs {
            let target = eff_dir.join(&dir_name);
            if fs::symlink_metadata(&target).is_ok() {
                remove_agent_link(&target);
            }
            fs::create_dir_all(&target).unwrap();
            fs::write(
                target.join(SKILL_FILE_NAME),
                format!("---\nname: {yaml_name}\n---\n"),
            )
            .unwrap();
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
            self.cwds.lock().unwrap().push(cwd.map(Path::to_path_buf));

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
                let agents: Vec<&str> = args
                    .iter()
                    .skip_while(|a| **a != "-a")
                    .skip(1)
                    .take_while(|a| !a.starts_with('-'))
                    .copied()
                    .collect();
                let keep_shared = *self.keep_shared_on_remove.lock().unwrap();

                if let Some(project_dir) = cwd {
                    let shared_dir = project_dir.join(".agents").join("skills");
                    match args.first().copied() {
                        Some("add") => {
                            let store_dir = Path::new(args[1]);
                            let skill =
                                read_skill(store_dir, store_dir.parent().unwrap_or(store_dir));
                            let name = skill.declared_name.unwrap_or(skill.directory_name);
                            create_project_skill_for_agents(project_dir, &name, &agents);
                        }
                        Some("remove") => {
                            let name = args[1];
                            let needle = name.to_lowercase();
                            let agent_strings: Vec<String> =
                                agents.iter().map(|s| s.to_string()).collect();
                            for eff_dir in
                                unique_effective_project_dirs(&agent_strings, project_dir)
                            {
                                if keep_shared && eff_dir == shared_dir {
                                    continue;
                                }
                                let installed = list_installed_skills_in_dir(&eff_dir);
                                if let Some(disk_name) = installed.get(&needle) {
                                    let target = eff_dir.join(disk_name);
                                    if fs::symlink_metadata(&target).is_ok() {
                                        remove_agent_link(&target);
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                } else if let Some(home_dir) = &self.global_home {
                    let shared_dir = home_dir.join(".agents").join("skills");
                    match args.first().copied() {
                        Some("add") => {
                            let store_dir = Path::new(args[1]);
                            let skill =
                                read_skill(store_dir, store_dir.parent().unwrap_or(store_dir));
                            let name = skill.declared_name.unwrap_or(skill.directory_name);
                            create_global_skill_for_agents(
                                home_dir,
                                &name,
                                &agents,
                                self.claude_config_dir.as_deref(),
                            );
                        }
                        Some("remove") => {
                            let name = args[1];
                            let needle = name.to_lowercase();
                            let agent_strings: Vec<String> =
                                agents.iter().map(|s| s.to_string()).collect();
                            // The CLI deletes `~/.agents/skills/<name>` whichever agents are
                            // targeted, unless an untargeted agent still reads it.
                            let mut dirs = global_install_dirs(
                                &agent_strings,
                                home_dir,
                                self.claude_config_dir.as_deref(),
                            );
                            if !dirs.contains(&shared_dir) {
                                dirs.push(shared_dir.clone());
                            }
                            for eff_dir in dirs {
                                if keep_shared && eff_dir == shared_dir {
                                    continue;
                                }
                                let installed = list_installed_skills_in_dir(&eff_dir);
                                if let Some(disk_name) = installed.get(&needle) {
                                    let target = eff_dir.join(disk_name);
                                    if fs::symlink_metadata(&target).is_ok() {
                                        remove_agent_link(&target);
                                    }
                                }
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

        // A link whose target is gone counts as missing. Where the fixture has no links, Claude
        // Code still has its own folder, so nothing is missing.
        #[cfg(unix)]
        {
            fs::remove_dir_all(project.join(".agents/skills/Alpha")).unwrap();
            let missing_on_disk_plan = plan_sync(&binding, &slate, &store, None).unwrap();
            let updated_names: Vec<&str> = missing_on_disk_plan
                .updated
                .iter()
                .map(|i| i.declared_name.as_str())
                .collect();
            assert_eq!(updated_names, vec!["Alpha", "Beta"]);
        }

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

    #[test]
    fn loads_legacy_sync_state_without_global_and_defaults_agents() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let home = tmp.path().join("home");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&home).unwrap();

        fs::write(&state_path, r#"{ "version": 1, "projects": [] }"#).unwrap();
        let state = load_sync_state(&state_path).unwrap();
        assert!(state.global.is_none());

        let summary =
            summarize_global_with_home(&state, &GlobalSlate::default(), &store, &home, None);
        assert_eq!(summary.agents, vec!["claude-code"]);
        assert_eq!(summary.status, ProjectSyncStatus::NeverSynced);
        assert_eq!(summary.pending_added, 0);
        assert_eq!(summary.pending_updated, 0);
        assert_eq!(summary.pending_removed, 0);
        assert!(summary.error.is_none());
    }

    #[test]
    fn update_global_config_validates_and_preserves_projects() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let project = tmp.path().join("proj");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&project).unwrap();

        let proj_binding = bind_project(
            &state_path,
            &store,
            "backend",
            &project,
            vec!["claude-code".into()],
            SyncMode::Managed,
        )
        .unwrap();

        // Empty agents rejected
        assert!(matches!(
            update_global_config(&state_path, vec![]),
            Err(CoreError::Validation(_))
        ));
        assert!(matches!(
            update_global_config(&state_path, vec!["   ".into()]),
            Err(CoreError::Validation(_))
        ));

        // Dedup & normalize agents
        let updated = update_global_config(
            &state_path,
            vec![
                "claude-code".into(),
                "cursor".into(),
                "Cursor".into(),
                "codex".into(),
            ],
        )
        .unwrap();
        assert_eq!(updated.agents, vec!["claude-code", "cursor", "codex"]);

        // Existing project binding is untouched
        let state = load_sync_state(&state_path).unwrap();
        assert_eq!(state.projects.len(), 1);
        assert_eq!(state.projects[0].id, proj_binding.id);
        assert_eq!(state.global, Some(updated));
    }

    #[test]
    fn plan_global_sync_detects_preset_agent_dirs_and_preserves_external_skills() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let home = tmp.path().join("home");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&home).unwrap();

        write_store_skill(&store, "alpha", "Alpha", "v1");
        write_store_skill(&store, "beta", "Beta", "v1");

        // External global skill installed outside Slate must never be scheduled for removal.
        create_global_skill_for_agents(&home, "manual-global", &["claude-code"], None);

        let all_agents = vec![
            "claude-code",
            "cursor",
            "codex",
            "windsurf",
            "antigravity",
            "github-copilot",
            "custom-agent",
        ];
        create_global_skill_for_agents(&home, "Alpha", &all_agents, None);

        let alpha_hash = compute_skill_hash(&store.join("alpha")).unwrap();
        let mut binding = GlobalBinding {
            agents: all_agents.iter().map(|s| s.to_string()).collect(),
            last_synced_at: Some("2026-01-01T00:00:00Z".into()),
            synced_skills: BTreeMap::new(),
        };
        binding.synced_skills.insert(
            "alpha".into(),
            SyncedSkillRecord {
                store_path: "alpha".into(),
                declared_name: "Alpha".into(),
                content_hash: alpha_hash,
                agents: all_agents.iter().map(|s| s.to_string()).collect(),
            },
        );
        binding.synced_skills.insert(
            "removed-skill".into(),
            SyncedSkillRecord {
                store_path: "old/removed".into(),
                declared_name: "RemovedSkill".into(),
                content_hash: "sha256:old".into(),
                agents: all_agents.iter().map(|s| s.to_string()).collect(),
            },
        );

        let global_slate = GlobalSlate {
            skills: vec!["alpha".into(), "beta".into()],
        };

        let plan =
            plan_global_sync_with_home(&binding, &global_slate, &store, &home, None).unwrap();
        assert_eq!(plan.unchanged, vec!["Alpha"]);
        assert_eq!(plan.added.len(), 1);
        assert_eq!(plan.added[0].declared_name, "Beta");
        assert!(plan.updated.is_empty());
        assert_eq!(plan.removed, vec!["RemovedSkill"]);
        assert_eq!(plan.external, vec!["manual-global"]);

        // Removing any single effective global directory entry marks Alpha as updated.
        for link_rel in [
            ".claude/skills/alpha",
            ".codeium/windsurf/skills/alpha",
            ".gemini/config/skills/alpha",
            ".agents/skills/alpha",
        ] {
            let link_path = home.join(link_rel);
            remove_agent_link(&link_path);
            let missing_plan =
                plan_global_sync_with_home(&binding, &global_slate, &store, &home, None).unwrap();
            assert!(
                missing_plan.unchanged.is_empty(),
                "expected Alpha to need update when {link_rel} is missing"
            );
            assert_eq!(missing_plan.updated.len(), 1);
            assert_eq!(missing_plan.updated[0].declared_name, "Alpha");

            // Restore entry
            fs::create_dir_all(&link_path).unwrap();
            fs::write(link_path.join(SKILL_FILE_NAME), "---\nname: Alpha\n---\n").unwrap();
        }
    }

    #[test]
    fn plan_global_sync_respects_claude_config_dir_override() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let home = tmp.path().join("home");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&home).unwrap();

        write_store_skill(&store, "alpha", "Alpha", "v1");
        let alpha_hash = compute_skill_hash(&store.join("alpha")).unwrap();

        let mut binding = GlobalBinding::default();
        binding.synced_skills.insert(
            "alpha".into(),
            SyncedSkillRecord {
                store_path: "alpha".into(),
                declared_name: "Alpha".into(),
                content_hash: alpha_hash,
                agents: vec!["claude-code".into()],
            },
        );
        let global_slate = GlobalSlate {
            skills: vec!["alpha".into()],
        };

        // Installed in default ~/.claude/skills, NOT in ~/custom-claude/skills
        create_global_skill_for_agents(&home, "Alpha", &["claude-code"], None);
        let plan_with_override = plan_global_sync_with_home(
            &binding,
            &global_slate,
            &store,
            &home,
            Some("~/custom-claude"),
        )
        .unwrap();
        assert_eq!(plan_with_override.updated.len(), 1);
        assert_eq!(plan_with_override.updated[0].declared_name, "Alpha");

        // Now install in ~/custom-claude/skills -> unchanged
        create_global_skill_for_agents(&home, "Alpha", &["claude-code"], Some("~/custom-claude"));
        let plan_present = plan_global_sync_with_home(
            &binding,
            &global_slate,
            &store,
            &home,
            Some("~/custom-claude"),
        )
        .unwrap();
        assert_eq!(plan_present.unchanged, vec!["Alpha"]);
        assert!(plan_present.updated.is_empty());
    }

    #[test]
    fn execute_global_sync_uses_global_flag_none_cwd_and_recovers_from_partial_failure() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let home = tmp.path().join("home");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&home).unwrap();

        write_store_skill(&store, "alpha", "alpha", "v1");
        write_store_skill(&store, "beta", "beta", "v1");

        // Pre-existing external skill in global dir
        create_global_skill_for_agents(&home, "external-one", &["claude-code"], None);

        let binding =
            update_global_config(&state_path, vec!["claude-code".into(), "cursor".into()]).unwrap();

        let global_slate = GlobalSlate {
            skills: vec!["alpha".into(), "beta".into()],
        };

        // First attempt: beta fails, alpha succeeds
        let runner = MockSkillsRunner::new_global(home.clone(), None);
        runner.fail_when_arg_contains("beta");

        let plan1 =
            plan_global_sync_with_home(&binding, &global_slate, &store, &home, None).unwrap();
        assert_eq!(plan1.external, vec!["external-one"]);
        let res1 =
            execute_global_sync_with_home(&state_path, &store, &plan1, &runner, &home, None, |p| {
                fs::remove_dir_all(p)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(res1.succeeded, 1);
        assert_eq!(res1.failed, 1);

        // Verify `-g` flag and `cwd == None`
        let calls1 = runner.recorded_calls();
        assert_eq!(calls1.len(), 2);
        assert_eq!(calls1[0][0], "add");
        assert_eq!(calls1[0][2], "-g");
        assert_eq!(calls1[0][3], "-a");
        assert_eq!(calls1[0][4], "claude-code");
        assert_eq!(calls1[0][5], "cursor");
        assert_eq!(calls1[0][6], "-y");
        assert!(runner.recorded_cwds().iter().all(|c| c.is_none()));

        // Persisted state has alpha, not beta
        let state_after_1 = load_sync_state(&state_path).unwrap();
        let g1 = state_after_1.global.as_ref().unwrap();
        assert!(g1.synced_skills.contains_key("alpha"));
        assert!(!g1.synced_skills.contains_key("beta"));
        assert!(g1.last_synced_at.is_some());

        // Second attempt: clear failure, re-plan -> only beta added
        runner.clear_failures();
        let plan2 = plan_global_sync_with_home(g1, &global_slate, &store, &home, None).unwrap();
        assert_eq!(plan2.unchanged, vec!["alpha"]);
        assert_eq!(plan2.added.len(), 1);
        assert_eq!(plan2.added[0].declared_name, "beta");

        let res2 =
            execute_global_sync_with_home(&state_path, &store, &plan2, &runner, &home, None, |p| {
                fs::remove_dir_all(p)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(res2.succeeded, 1);
        assert_eq!(res2.failed, 0);

        let state_after_2 = load_sync_state(&state_path).unwrap();
        let summary =
            summarize_global_with_home(&state_after_2, &global_slate, &store, &home, None);
        assert_eq!(summary.status, ProjectSyncStatus::UpToDate);
        assert_eq!(summary.pending_added, 0);
        assert_eq!(summary.pending_updated, 0);
        assert_eq!(summary.pending_removed, 0);

        // Now remove beta from global_slate -> verify `skills remove beta -g -a ... -y` with cwd=None
        let reduced_slate = GlobalSlate {
            skills: vec!["alpha".into()],
        };
        let g2 = state_after_2.global.as_ref().unwrap();
        let plan3 = plan_global_sync_with_home(g2, &reduced_slate, &store, &home, None).unwrap();
        assert_eq!(plan3.removed, vec!["beta"]);
        assert_eq!(plan3.external, vec!["external-one"]);

        let res3 =
            execute_global_sync_with_home(&state_path, &store, &plan3, &runner, &home, None, |p| {
                fs::remove_dir_all(p)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(res3.succeeded, 1);
        assert_eq!(res3.failed, 0);
        let calls3 = runner.recorded_calls();
        let remove_call = calls3.last().unwrap();
        assert_eq!(
            remove_call,
            &vec!["remove", "beta", "-g", "-a", "claude-code", "cursor", "-y"]
        );
        assert!(runner.recorded_cwds().iter().all(|c| c.is_none()));
        // External skill still untouched on disk
        assert!(home.join(".claude/skills/external-one").is_dir());
    }

    #[test]
    fn execute_global_sync_marks_empty_never_synced_as_synced_and_rejects_outside_store() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let home = tmp.path().join("home");
        let outside = tmp.path().join("evil-skill");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&home).unwrap();
        write_store_skill(tmp.path(), "evil-skill", "evil", "v1");
        assert!(outside.is_dir());

        let runner = MockSkillsRunner::new_global(home.clone(), None);

        // Empty plan on NeverSynced records last_synced_at
        let empty_plan = GlobalSyncPlan {
            agents: vec!["claude-code".into()],
            added: vec![],
            updated: vec![],
            removed: vec![],
            unchanged: vec![],
            external: vec![],
        };
        let res = execute_global_sync_with_home(
            &state_path,
            &store,
            &empty_plan,
            &runner,
            &home,
            None,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(res.succeeded, 0);
        assert_eq!(res.failed, 0);
        assert!(runner.recorded_calls().is_empty());

        let state = load_sync_state(&state_path).unwrap();
        let summary =
            summarize_global_with_home(&state, &GlobalSlate::default(), &store, &home, None);
        assert_eq!(summary.status, ProjectSyncStatus::UpToDate);
        assert!(summary.last_synced_at.is_some());

        // Tampered abs_store_path outside store_root is rejected before running CLI
        let bad_plan = GlobalSyncPlan {
            agents: vec!["claude-code".into()],
            added: vec![SyncActionItem {
                declared_name: "evil".into(),
                store_path: Some("evil".into()),
                abs_store_path: Some(outside.to_string_lossy().into_owned()),
                content_hash: Some("sha256:abc".into()),
                will_replace: false,
            }],
            updated: vec![],
            removed: vec![],
            unchanged: vec![],
            external: vec![],
        };
        assert!(matches!(
            execute_global_sync_with_home(
                &state_path,
                &store,
                &bad_plan,
                &runner,
                &home,
                None,
                |_| Ok(())
            ),
            Err(CoreError::InvalidPath(_))
        ));
        assert!(runner.recorded_calls().is_empty());
    }

    #[test]
    fn bind_project_still_rejects_home_directory() {
        let Some(home) = dirs::home_dir() else {
            return;
        };
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();

        assert!(matches!(
            bind_project(
                &state_path,
                &store,
                "backend",
                &home,
                vec!["claude-code".into()],
                SyncMode::Managed,
            ),
            Err(CoreError::InvalidPath(_))
        ));
    }

    #[test]
    fn execute_global_sync_removes_stale_agents_on_remove_and_update() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let home = tmp.path().join("home");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&home).unwrap();

        write_store_skill(&store, "alpha", "alpha", "v1");
        write_store_skill(&store, "beta", "beta", "v1");

        // Initial sync with claude-code + cursor + windsurf
        let binding = update_global_config(
            &state_path,
            vec!["claude-code".into(), "cursor".into(), "windsurf".into()],
        )
        .unwrap();
        let initial_slate = GlobalSlate {
            skills: vec!["alpha".into(), "beta".into()],
        };
        let runner = MockSkillsRunner::new_global(home.clone(), None);
        let plan1 =
            plan_global_sync_with_home(&binding, &initial_slate, &store, &home, None).unwrap();
        let res1 =
            execute_global_sync_with_home(&state_path, &store, &plan1, &runner, &home, None, |p| {
                fs::remove_dir_all(p)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(res1.succeeded, 2);
        assert_eq!(res1.failed, 0);

        // Shrink agents to ["claude-code"], keep alpha (update) and remove beta (remove)
        let shrunk_binding = update_global_config(&state_path, vec!["claude-code".into()]).unwrap();
        let reduced_slate = GlobalSlate {
            skills: vec!["alpha".into()],
        };
        let plan2 =
            plan_global_sync_with_home(&shrunk_binding, &reduced_slate, &store, &home, None)
                .unwrap();
        assert_eq!(plan2.removed, vec!["beta"]);
        assert_eq!(plan2.updated.len(), 1);
        assert_eq!(plan2.updated[0].declared_name, "alpha");

        // First test stale-agent cleanup failure for alpha: skips `add` and keeps old synced_skills record
        let fail_runner = MockSkillsRunner::new_global(home.clone(), None);
        fail_runner.fail_when_arg_contains("cursor");
        let fail_plan_update_only = GlobalSyncPlan {
            agents: plan2.agents.clone(),
            added: vec![],
            updated: plan2.updated.clone(),
            removed: vec![],
            unchanged: vec![],
            external: vec![],
        };
        let fail_res = execute_global_sync_with_home(
            &state_path,
            &store,
            &fail_plan_update_only,
            &fail_runner,
            &home,
            None,
            |p| {
                fs::remove_dir_all(p)?;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(fail_res.succeeded, 0);
        assert_eq!(fail_res.failed, 1);
        // Only the stale remove was attempted; `add` was skipped
        assert_eq!(fail_runner.recorded_calls().len(), 1);
        assert_eq!(fail_runner.recorded_calls()[0][0], "remove");
        let state_after_fail = load_sync_state(&state_path).unwrap();
        assert_eq!(
            state_after_fail.global.as_ref().unwrap().synced_skills["alpha"].agents,
            vec!["claude-code", "cursor", "windsurf"]
        );

        // Now run plan2 with a succeeding runner
        let runner2 = MockSkillsRunner::new_global(home.clone(), None);
        let res2 = execute_global_sync_with_home(
            &state_path,
            &store,
            &plan2,
            &runner2,
            &home,
            None,
            |p| {
                fs::remove_dir_all(p)?;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(res2.succeeded, 2);
        assert_eq!(res2.failed, 0);

        let calls = runner2.recorded_calls();
        assert_eq!(calls.len(), 3);
        // 1) Removal of beta receives union of current (claude-code) + previous (cursor, windsurf)
        assert_eq!(
            calls[0],
            vec![
                "remove",
                "beta",
                "-g",
                "-a",
                "claude-code",
                "cursor",
                "windsurf",
                "-y"
            ]
        );
        // 2) Update of alpha first removes stale agents (cursor, windsurf)
        assert_eq!(
            calls[1],
            vec!["remove", "alpha", "-g", "-a", "cursor", "windsurf", "-y"]
        );
        // 3) Update of alpha then installs for the remaining agent (claude-code)
        assert_eq!(calls[2][0], "add");
        assert_eq!(calls[2][2], "-g");
        assert_eq!(calls[2][3], "-a");
        assert_eq!(calls[2][4], "claude-code");
        assert_eq!(calls[2][5], "-y");
        assert!(runner2.recorded_cwds().iter().all(|c| c.is_none()));

        // Verify stale dirs are gone and claude-code dir exists
        assert!(!home.join(".agents/skills/alpha").exists());
        assert!(!home.join(".codeium/windsurf/skills/alpha").exists());
        assert!(home.join(".claude/skills/alpha").exists());
        assert!(!home.join(".agents/skills/beta").exists());
        assert!(!home.join(".claude/skills/beta").exists());
    }

    #[test]
    fn execute_sync_and_global_sync_reject_parent_dir_traversal_in_abs_store_path() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let project = tmp.path().join("proj");
        let home = tmp.path().join("home");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&home).unwrap();
        write_store_skill(&store, "alpha", "alpha", "v1");
        write_store_skill(tmp.path(), "outside-skill", "outside", "v1");

        let traversal_path = resolve_path(&store)
            .join("nonexistent")
            .join("..")
            .join("..")
            .join("outside-skill")
            .to_string_lossy()
            .into_owned();

        let runner = MockSkillsRunner::new(false);

        // Global sync rejects `<store>/nonexistent/../../outside-skill`
        let bad_global_plan = GlobalSyncPlan {
            agents: vec!["claude-code".into()],
            added: vec![SyncActionItem {
                declared_name: "outside".into(),
                store_path: Some("outside".into()),
                abs_store_path: Some(traversal_path.clone()),
                content_hash: Some("sha256:abc".into()),
                will_replace: false,
            }],
            updated: vec![],
            removed: vec![],
            unchanged: vec![],
            external: vec![],
        };
        assert!(matches!(
            execute_global_sync_with_home(
                &state_path,
                &store,
                &bad_global_plan,
                &runner,
                &home,
                None,
                |_| Ok(())
            ),
            Err(CoreError::InvalidPath(_))
        ));
        assert!(runner.recorded_calls().is_empty());

        // Project sync also rejects `<store>/nonexistent/../../outside-skill`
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
        let mut bad_project_plan = plan_sync(&binding, &slate, &store, None).unwrap();
        bad_project_plan.added[0].abs_store_path = Some(traversal_path);
        assert!(matches!(
            execute_sync(&state_path, &store, &binding.id, &bad_project_plan, &runner),
            Err(CoreError::InvalidPath(_))
        ));
        assert!(runner.recorded_calls().is_empty());
    }

    #[test]
    fn f2_global_sync_marks_will_replace_and_trashes_unmanaged_copy_before_add() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let home = tmp.path().join("home");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&home).unwrap();

        write_store_skill(&store, "alpha", "Alpha", "store-v2");
        write_store_skill(&store, "gamma", "Gamma", "store-v1");

        // Pre-existing unmanaged real directory in ~/.claude/skills/alpha
        let existing_alpha = home.join(".claude/skills/alpha");
        fs::create_dir_all(&existing_alpha).unwrap();
        fs::write(
            existing_alpha.join(SKILL_FILE_NAME),
            "---\nname: Alpha\n---\nuser-modified-v1\n",
        )
        .unwrap();

        let binding =
            update_global_config(&state_path, vec!["claude-code".into(), "cursor".into()]).unwrap();
        let global_slate = GlobalSlate {
            skills: vec!["alpha".into(), "gamma".into()],
        };

        let plan =
            plan_global_sync_with_home(&binding, &global_slate, &store, &home, None).unwrap();
        assert_eq!(plan.added.len(), 2);
        let alpha_item = plan
            .added
            .iter()
            .find(|i| i.declared_name == "Alpha")
            .unwrap();
        let gamma_item = plan
            .added
            .iter()
            .find(|i| i.declared_name == "Gamma")
            .unwrap();
        assert!(alpha_item.will_replace);
        assert!(!gamma_item.will_replace);

        // If trashing fails, `skills add -g` must NOT run for that skill.
        let fail_runner = MockSkillsRunner::new_global(home.clone(), None);
        let fail_res = execute_global_sync_with_home(
            &state_path,
            &store,
            &plan,
            &fail_runner,
            &home,
            None,
            |_| Err(CoreError::Io("trash unavailable".to_string())),
        )
        .unwrap();
        assert_eq!(fail_res.succeeded, 1); // gamma succeeded
        assert_eq!(fail_res.failed, 1); // alpha failed at trash step
        assert_eq!(fail_runner.recorded_calls().len(), 1); // only gamma invoked CLI
        assert!(fs::read_to_string(existing_alpha.join(SKILL_FILE_NAME))
            .unwrap()
            .contains("user-modified-v1"));

        // Re-plan: gamma is already synced; alpha is still pending with will_replace = true.
        let state_mid = load_sync_state(&state_path).unwrap();
        let plan2 = plan_global_sync_with_home(
            state_mid.global.as_ref().unwrap(),
            &global_slate,
            &store,
            &home,
            None,
        )
        .unwrap();
        assert_eq!(plan2.added.len(), 1);
        assert_eq!(plan2.added[0].declared_name, "Alpha");
        assert!(plan2.added[0].will_replace);

        // Now execute with working trash_fn: old local real dir is trashed BEFORE `skills add -g`.
        let runner = MockSkillsRunner::new_global(home.clone(), None);
        let mut trashed: Vec<PathBuf> = Vec::new();
        let res =
            execute_global_sync_with_home(&state_path, &store, &plan2, &runner, &home, None, |p| {
                trashed.push(p.to_path_buf());
                fs::remove_dir_all(p)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(res.succeeded, 1);
        assert_eq!(res.failed, 0);
        assert_eq!(trashed, vec![existing_alpha.clone()]);
        assert!(existing_alpha.join(SKILL_FILE_NAME).is_file());
        assert!(home.join(".agents/skills/alpha/SKILL.md").is_file());
    }

    #[test]
    fn f6_effective_dirs_and_sanitize_name_for_global_and_project() {
        assert_eq!(sanitize_skill_name("My Skill"), "my-skill");
        assert_eq!(sanitize_skill_name("foo:bar"), "foo-bar");
        assert_eq!(sanitize_skill_name("My Skill: v2"), "my-skill-v2");
        assert_eq!(sanitize_skill_name("  ..Foo__Bar.baz--  "), "foo__bar.baz");
        assert_eq!(sanitize_skill_name("___"), "___");
        assert_eq!(sanitize_skill_name("---"), "unnamed-skill");
        assert_eq!(sanitize_skill_name(""), "unnamed-skill");
        assert_eq!(sanitize_skill_name("中文技能"), "中文技能");

        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let home = tmp.path().join("home");
        let project = tmp.path().join("proj");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&project).unwrap();

        write_store_skill(&store, "fancy", "My Skill: v2", "body");

        // 1. Global sync with ONLY claude-code: must NOT create ~/.agents/skills and must be UpToDate.
        let binding_claude = update_global_config(&state_path, vec!["claude-code".into()]).unwrap();
        let global_slate = GlobalSlate {
            skills: vec!["fancy".into()],
        };
        let runner_claude = MockSkillsRunner::new_global(home.clone(), None);
        let plan_c =
            plan_global_sync_with_home(&binding_claude, &global_slate, &store, &home, None)
                .unwrap();
        let res_c = execute_global_sync_with_home(
            &state_path,
            &store,
            &plan_c,
            &runner_claude,
            &home,
            None,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(res_c.succeeded, 1);
        assert_eq!(res_c.failed, 0);
        assert!(home.join(".claude/skills/my-skill-v2/SKILL.md").is_file());
        assert!(!home.join(".agents/skills").exists());

        let state_after_c = load_sync_state(&state_path).unwrap();
        let summary_c =
            summarize_global_with_home(&state_after_c, &global_slate, &store, &home, None);
        assert_eq!(summary_c.status, ProjectSyncStatus::UpToDate);
        let replan_c = plan_global_sync_with_home(
            state_after_c.global.as_ref().unwrap(),
            &global_slate,
            &store,
            &home,
            None,
        )
        .unwrap();
        assert_eq!(replan_c.unchanged, vec!["My Skill: v2"]);
        assert!(replan_c.external.is_empty());

        // 2. Global sync with ONLY cursor: writes ~/.agents/skills/my-skill-v2, NOT ~/.cursor/skills.
        let home_cursor = tmp.path().join("home-cursor");
        let state_cursor_path = tmp.path().join("sync-state-cursor.json");
        fs::create_dir_all(&home_cursor).unwrap();
        let binding_cursor =
            update_global_config(&state_cursor_path, vec!["cursor".into()]).unwrap();
        let runner_cursor = MockSkillsRunner::new_global(home_cursor.clone(), None);
        let plan_cur =
            plan_global_sync_with_home(&binding_cursor, &global_slate, &store, &home_cursor, None)
                .unwrap();
        let res_cur = execute_global_sync_with_home(
            &state_cursor_path,
            &store,
            &plan_cur,
            &runner_cursor,
            &home_cursor,
            None,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(res_cur.succeeded, 1);
        assert!(home_cursor
            .join(".agents/skills/my-skill-v2/SKILL.md")
            .is_file());
        assert!(!home_cursor.join(".cursor/skills").exists());

        let state_after_cur = load_sync_state(&state_cursor_path).unwrap();
        let summary_cur =
            summarize_global_with_home(&state_after_cur, &global_slate, &store, &home_cursor, None);
        assert_eq!(summary_cur.status, ProjectSyncStatus::UpToDate);

        // 3. Project sync with ONLY claude-code: writes <project>/.claude/skills/my-skill-v2,
        // does NOT create <project>/.agents/skills, and is UpToDate with empty `external`.
        let proj_binding = bind_project(
            &state_path,
            &store,
            "backend",
            &project,
            vec!["claude-code".into()],
            SyncMode::Managed,
        )
        .unwrap();
        let proj_slate = Slate {
            name: "backend".into(),
            skills: vec!["fancy".into()],
        };
        let proj_runner = MockSkillsRunner::new(true);
        let proj_plan = plan_sync(&proj_binding, &proj_slate, &store, None).unwrap();
        let proj_res = execute_sync(
            &state_path,
            &store,
            &proj_binding.id,
            &proj_plan,
            &proj_runner,
        )
        .unwrap();
        assert_eq!(proj_res.succeeded, 1);
        assert_eq!(proj_res.failed, 0);
        assert!(project
            .join(".claude/skills/my-skill-v2/SKILL.md")
            .is_file());
        assert!(!project.join(".agents/skills").exists());

        let state_after_proj = load_sync_state(&state_path).unwrap();
        let summaries = summarize_projects(&state_after_proj, &proj_slate, &store);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].status, ProjectSyncStatus::UpToDate);
        let proj_replan =
            plan_sync(&state_after_proj.projects[0], &proj_slate, &store, None).unwrap();
        assert_eq!(proj_replan.unchanged, vec!["My Skill: v2"]);
        assert!(proj_replan.external.is_empty());
    }

    #[test]
    fn f7_remove_verifies_disk_and_keeps_synced_record_when_cli_leaves_shared_dir() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let home = tmp.path().join("home");
        let project = tmp.path().join("proj");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&project).unwrap();

        write_store_skill(&store, "alpha", "alpha", "v1");

        // 1. Global sync: install for codex (writes ~/.agents/skills/alpha).
        let binding = update_global_config(&state_path, vec!["codex".into()]).unwrap();
        let slate_with = GlobalSlate {
            skills: vec!["alpha".into()],
        };
        let runner = MockSkillsRunner::new_global(home.clone(), None);
        let plan_add =
            plan_global_sync_with_home(&binding, &slate_with, &store, &home, None).unwrap();
        let res_add = execute_global_sync_with_home(
            &state_path,
            &store,
            &plan_add,
            &runner,
            &home,
            None,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(res_add.succeeded, 1);
        assert!(home.join(".agents/skills/alpha").is_dir());

        // Now remove alpha from GlobalSlate, but CLI exits 0 while leaving ~/.agents/skills/alpha.
        runner.set_keep_shared_on_remove(true);
        let state_before_rm = load_sync_state(&state_path).unwrap();
        let plan_rm = plan_global_sync_with_home(
            state_before_rm.global.as_ref().unwrap(),
            &GlobalSlate::default(),
            &store,
            &home,
            None,
        )
        .unwrap();
        assert_eq!(plan_rm.removed, vec!["alpha"]);

        let res_rm = execute_global_sync_with_home(
            &state_path,
            &store,
            &plan_rm,
            &runner,
            &home,
            None,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(res_rm.succeeded, 0);
        assert_eq!(res_rm.failed, 1);
        assert!(!res_rm.outcomes[0].success);
        assert!(res_rm.outcomes[0]
            .error
            .as_deref()
            .unwrap_or("")
            .contains("still exists on disk"));

        // Crucially, `alpha` must remain in `synced_skills`!
        let state_after_rm = load_sync_state(&state_path).unwrap();
        assert!(state_after_rm
            .global
            .as_ref()
            .unwrap()
            .synced_skills
            .contains_key("alpha"));

        // 2. Project sync: same disk verification when CLI exits 0 but leaves .agents/skills/alpha.
        let proj_binding = bind_project(
            &state_path,
            &store,
            "backend",
            &project,
            vec!["codex".into()],
            SyncMode::Managed,
        )
        .unwrap();
        let proj_runner = MockSkillsRunner::new(true);
        let proj_slate_with = Slate {
            name: "backend".into(),
            skills: vec!["alpha".into()],
        };
        let proj_plan_add = plan_sync(&proj_binding, &proj_slate_with, &store, None).unwrap();
        execute_sync(
            &state_path,
            &store,
            &proj_binding.id,
            &proj_plan_add,
            &proj_runner,
        )
        .unwrap();
        assert!(project.join(".agents/skills/alpha").is_dir());

        proj_runner.set_keep_shared_on_remove(true);
        let proj_state_mid = load_sync_state(&state_path).unwrap();
        let proj_slate_empty = Slate {
            name: "backend".into(),
            skills: vec![],
        };
        let proj_plan_rm =
            plan_sync(&proj_state_mid.projects[0], &proj_slate_empty, &store, None).unwrap();
        assert_eq!(proj_plan_rm.removed, vec!["alpha"]);

        let proj_res_rm = execute_sync(
            &state_path,
            &store,
            &proj_binding.id,
            &proj_plan_rm,
            &proj_runner,
        )
        .unwrap();
        assert_eq!(proj_res_rm.succeeded, 0);
        assert_eq!(proj_res_rm.failed, 1);
        assert!(!proj_res_rm.outcomes[0].success);
        let proj_state_after = load_sync_state(&state_path).unwrap();
        assert!(proj_state_after.projects[0]
            .synced_skills
            .contains_key("alpha"));
    }

    #[test]
    fn remove_and_stale_cleanup_pass_disk_sanitized_name_for_spaced_colon_skills() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let home = tmp.path().join("home");
        let project = tmp.path().join("proj");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&project).unwrap();

        write_store_skill(&store, "fancy", "My Skill: v2", "body");

        // 1. Global sync: install for claude-code + windsurf -> shrinks to claude-code (stale cleanup)
        //    -> then remove from Global completely.
        let binding =
            update_global_config(&state_path, vec!["claude-code".into(), "windsurf".into()])
                .unwrap();
        let slate_with = GlobalSlate {
            skills: vec!["fancy".into()],
        };
        let runner = MockSkillsRunner::new_global(home.clone(), None);
        let plan_add =
            plan_global_sync_with_home(&binding, &slate_with, &store, &home, None).unwrap();
        let res_add = execute_global_sync_with_home(
            &state_path,
            &store,
            &plan_add,
            &runner,
            &home,
            None,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(res_add.succeeded, 1);
        assert!(home.join(".claude/skills/my-skill-v2").is_dir());
        assert!(home.join(".codeium/windsurf/skills/my-skill-v2").is_dir());

        // Shrink agents to ["claude-code"] -> stale cleanup must pass "my-skill-v2" to `skills remove`.
        let shrunk = update_global_config(&state_path, vec!["claude-code".into()]).unwrap();
        let plan_shrink =
            plan_global_sync_with_home(&shrunk, &slate_with, &store, &home, None).unwrap();
        let runner_shrink = MockSkillsRunner::new_global(home.clone(), None);
        let res_shrink = execute_global_sync_with_home(
            &state_path,
            &store,
            &plan_shrink,
            &runner_shrink,
            &home,
            None,
            |path| fs::remove_dir_all(path).map_err(CoreError::from),
        )
        .unwrap();
        assert_eq!(res_shrink.succeeded, 1);
        assert_eq!(res_shrink.failed, 0);
        let shrink_calls = runner_shrink.recorded_calls();
        assert_eq!(
            shrink_calls[0],
            vec!["remove", "my-skill-v2", "-g", "-a", "windsurf", "-y"]
        );
        assert!(!home.join(".codeium/windsurf/skills/my-skill-v2").exists());
        assert!(home.join(".claude/skills/my-skill-v2").is_dir());

        // Remove skill from Global -> `skills remove` must receive "my-skill-v2" and clear synced_skills.
        let state_mid = load_sync_state(&state_path).unwrap();
        let plan_rm = plan_global_sync_with_home(
            state_mid.global.as_ref().unwrap(),
            &GlobalSlate::default(),
            &store,
            &home,
            None,
        )
        .unwrap();
        assert_eq!(plan_rm.removed, vec!["My Skill: v2"]);
        let runner_rm = MockSkillsRunner::new_global(home.clone(), None);
        let res_rm = execute_global_sync_with_home(
            &state_path,
            &store,
            &plan_rm,
            &runner_rm,
            &home,
            None,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(res_rm.succeeded, 1);
        assert_eq!(res_rm.failed, 0);
        assert_eq!(
            runner_rm.recorded_calls()[0],
            vec!["remove", "my-skill-v2", "-g", "-a", "claude-code", "-y"]
        );
        assert!(!home.join(".claude/skills/my-skill-v2").exists());
        let state_after = load_sync_state(&state_path).unwrap();
        assert!(state_after
            .global
            .as_ref()
            .unwrap()
            .synced_skills
            .is_empty());

        // 2. Project sync: install "My Skill: v2", then remove -> passes "my-skill-v2" and cleans synced_skills.
        let proj_binding = bind_project(
            &state_path,
            &store,
            "backend",
            &project,
            vec!["claude-code".into()],
            SyncMode::Managed,
        )
        .unwrap();
        let proj_slate = Slate {
            name: "backend".into(),
            skills: vec!["fancy".into()],
        };
        let proj_runner = MockSkillsRunner::new(true);
        let p_add = plan_sync(&proj_binding, &proj_slate, &store, None).unwrap();
        execute_sync(&state_path, &store, &proj_binding.id, &p_add, &proj_runner).unwrap();
        assert!(project.join(".claude/skills/my-skill-v2").is_dir());

        let proj_state_mid = load_sync_state(&state_path).unwrap();
        let empty_slate = Slate {
            name: "backend".into(),
            skills: vec![],
        };
        let p_rm = plan_sync(&proj_state_mid.projects[0], &empty_slate, &store, None).unwrap();
        let proj_runner_rm = MockSkillsRunner::new(true);
        let p_res_rm = execute_sync(
            &state_path,
            &store,
            &proj_binding.id,
            &p_rm,
            &proj_runner_rm,
        )
        .unwrap();
        assert_eq!(p_res_rm.succeeded, 1);
        assert_eq!(p_res_rm.failed, 0);
        assert_eq!(
            proj_runner_rm.recorded_calls()[0],
            vec!["remove", "my-skill-v2", "-a", "claude-code", "-y"]
        );
        assert!(!project.join(".claude/skills/my-skill-v2").exists());
        assert!(load_sync_state(&state_path).unwrap().projects[0]
            .synced_skills
            .is_empty());
    }

    #[test]
    fn global_sync_update_expanding_agents_marks_will_replace_and_trashes_new_dir_copy() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let home = tmp.path().join("home");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&home).unwrap();

        write_store_skill(&store, "alpha", "alpha", "store-v1");

        // Initial sync for claude-code only.
        let binding = update_global_config(&state_path, vec!["claude-code".into()]).unwrap();
        let global_slate = GlobalSlate {
            skills: vec!["alpha".into()],
        };
        let runner1 = MockSkillsRunner::new_global(home.clone(), None);
        let plan1 =
            plan_global_sync_with_home(&binding, &global_slate, &store, &home, None).unwrap();
        execute_global_sync_with_home(&state_path, &store, &plan1, &runner1, &home, None, |_| {
            Ok(())
        })
        .unwrap();
        assert!(home.join(".claude/skills/alpha").is_dir());

        // Pre-existing unmanaged local real dir in `~/.agents/skills/alpha` (cursor's effective dir).
        let unmanaged_cursor_copy = home.join(".agents/skills/alpha");
        fs::create_dir_all(&unmanaged_cursor_copy).unwrap();
        fs::write(
            unmanaged_cursor_copy.join(SKILL_FILE_NAME),
            "---\nname: alpha\n---\nuser-unmanaged\n",
        )
        .unwrap();

        // Expand global agents to ["claude-code", "cursor"].
        let expanded =
            update_global_config(&state_path, vec!["claude-code".into(), "cursor".into()]).unwrap();
        let plan2 =
            plan_global_sync_with_home(&expanded, &global_slate, &store, &home, None).unwrap();
        assert_eq!(plan2.updated.len(), 1);
        assert_eq!(plan2.updated[0].declared_name, "alpha");
        assert!(plan2.updated[0].will_replace);

        // Execute update: must trash ONLY `~/.agents/skills/alpha`, NOT `~/.claude/skills/alpha`.
        let runner2 = MockSkillsRunner::new_global(home.clone(), None);
        let mut trashed: Vec<PathBuf> = Vec::new();
        let res2 = execute_global_sync_with_home(
            &state_path,
            &store,
            &plan2,
            &runner2,
            &home,
            None,
            |p| {
                trashed.push(p.to_path_buf());
                fs::remove_dir_all(p)?;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(res2.succeeded, 1);
        assert_eq!(res2.failed, 0);
        assert_eq!(trashed, vec![unmanaged_cursor_copy.clone()]);
        assert!(home.join(".claude/skills/alpha").is_dir());
        assert!(home.join(".agents/skills/alpha").is_dir());
    }

    #[test]
    fn project_execute_sync_remove_unions_prev_agents_and_verifies_old_agent_dirs() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let project = tmp.path().join("proj");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&project).unwrap();

        write_store_skill(&store, "alpha", "alpha", "v1");

        // Initial project sync for ["claude-code", "windsurf"].
        let binding = bind_project(
            &state_path,
            &store,
            "backend",
            &project,
            vec!["claude-code".into(), "windsurf".into()],
            SyncMode::Managed,
        )
        .unwrap();
        let slate_with = Slate {
            name: "backend".into(),
            skills: vec!["alpha".into()],
        };
        let runner1 = MockSkillsRunner::new(true);
        let plan1 = plan_sync(&binding, &slate_with, &store, None).unwrap();
        execute_sync(&state_path, &store, &binding.id, &plan1, &runner1).unwrap();
        assert!(project.join(".claude/skills/alpha").is_dir());
        assert!(project.join(".windsurf/skills/alpha").is_dir());

        // Shrink project agents to ["claude-code"] AND remove alpha from slate.
        let shrunk = update_project_config(
            &state_path,
            &binding.id,
            Some(vec!["claude-code".into()]),
            None,
        )
        .unwrap();
        let empty_slate = Slate {
            name: "backend".into(),
            skills: vec![],
        };
        let plan2 = plan_sync(&shrunk, &empty_slate, &store, None).unwrap();
        assert_eq!(plan2.removed, vec!["alpha"]);

        let runner2 = MockSkillsRunner::new(true);
        let res2 = execute_sync(&state_path, &store, &binding.id, &plan2, &runner2).unwrap();
        assert_eq!(res2.succeeded, 1);
        assert_eq!(res2.failed, 0);
        // Must pass union of current (`claude-code`) and previous (`windsurf`) agents to `skills remove`.
        assert_eq!(
            runner2.recorded_calls()[0],
            vec!["remove", "alpha", "-a", "claude-code", "windsurf", "-y"]
        );
        assert!(!project.join(".claude/skills/alpha").exists());
        assert!(!project.join(".windsurf/skills/alpha").exists());
        assert!(load_sync_state(&state_path).unwrap().projects[0]
            .synced_skills
            .is_empty());
    }

    struct GlobalFixture {
        _tmp: TempDir,
        store: PathBuf,
        home: PathBuf,
        state_path: PathBuf,
        trashed: std::cell::RefCell<Vec<PathBuf>>,
    }

    impl GlobalFixture {
        /// A Store with one skill, `alpha`.
        fn new() -> Self {
            let tmp = TempDir::new().unwrap();
            let store = tmp.path().join("store");
            let home = tmp.path().join("home");
            fs::create_dir_all(&home).unwrap();
            write_store_skill(&store, "alpha", "alpha", "v1");
            Self {
                state_path: tmp.path().join("sync-state.json"),
                trashed: Default::default(),
                _tmp: tmp,
                store,
                home,
            }
        }

        fn plan(&self, agents: &[&str], skills: &[&str]) -> GlobalSyncPlan {
            let agents = agents.iter().map(|a| a.to_string()).collect();
            let binding = update_global_config(&self.state_path, agents).unwrap();
            let slate = GlobalSlate {
                skills: skills.iter().map(|s| s.to_string()).collect(),
            };
            plan_global_sync_with_home(&binding, &slate, &self.store, &self.home, None).unwrap()
        }

        fn execute(&self, plan: &GlobalSyncPlan, runner: &MockSkillsRunner) -> GlobalSyncResult {
            execute_global_sync_with_home(
                &self.state_path,
                &self.store,
                plan,
                runner,
                &self.home,
                None,
                |path| {
                    self.trashed.borrow_mut().push(path.to_path_buf());
                    fs::remove_dir_all(path).map_err(CoreError::from)
                },
            )
            .unwrap()
        }

        fn runner(&self) -> MockSkillsRunner {
            MockSkillsRunner::new_global(self.home.clone(), None)
        }

        fn recorded(&self) -> bool {
            load_sync_state(&self.state_path)
                .unwrap()
                .global
                .is_some_and(|g| g.synced_skills.contains_key("alpha"))
        }
    }

    #[test]
    fn global_install_with_several_agents_trashes_own_shared_copy() {
        let fx = GlobalFixture::new();
        write_store_skill(&fx.home.join(".agents/skills"), "alpha", "alpha", "mine");
        let shared = fx.home.join(".agents/skills/alpha");

        // claude-code alone never touches the shared folder; a second target does.
        assert!(!fx.plan(&["claude-code"], &["alpha"]).added[0].will_replace);
        let plan = fx.plan(&["claude-code", "windsurf"], &["alpha"]);
        assert!(plan.added[0].will_replace);
        assert_eq!(fx.execute(&plan, &fx.runner()).failed, 0);
        assert_eq!(*fx.trashed.borrow(), vec![shared]);
        assert_eq!(
            fx.plan(&["claude-code", "windsurf"], &["alpha"]).unchanged,
            vec!["alpha"]
        );
    }

    #[test]
    fn global_update_trashes_own_shared_copy_when_a_second_agent_is_added() {
        let fx = GlobalFixture::new();
        fx.execute(&fx.plan(&["claude-code"], &["alpha"]), &fx.runner());
        write_store_skill(&fx.home.join(".agents/skills"), "alpha", "alpha", "mine");

        let plan = fx.plan(&["claude-code", "windsurf"], &["alpha"]);
        assert!(plan.updated[0].will_replace);
        assert_eq!(fx.execute(&plan, &fx.runner()).failed, 0);
        assert_eq!(
            *fx.trashed.borrow(),
            vec![fx.home.join(".agents/skills/alpha")]
        );
    }

    #[test]
    fn global_remove_keeps_shared_copy_slate_did_not_install() {
        let fx = GlobalFixture::new();
        fx.execute(&fx.plan(&["claude-code"], &["alpha"]), &fx.runner());
        write_store_skill(&fx.home.join(".agents/skills"), "alpha", "alpha", "mine");

        // Also with an agent added since: only the recorded install is removed.
        let runner = fx.runner();
        let res = fx.execute(&fx.plan(&["claude-code", "windsurf"], &[]), &runner);
        assert_eq!((res.succeeded, res.failed), (1, 0));
        assert!(runner.recorded_calls().is_empty());
        assert!(!fx.home.join(".claude/skills/alpha").exists());
        assert!(
            fs::read_to_string(fx.home.join(".agents/skills/alpha/SKILL.md"))
                .unwrap()
                .contains("mine")
        );
        assert!(!fx.recorded());
    }

    #[test]
    fn global_remove_clears_shared_copy_the_cli_keeps_for_other_agents() {
        let fx = GlobalFixture::new();
        let agents = ["claude-code", "windsurf"];
        fx.execute(&fx.plan(&agents, &["alpha"]), &fx.runner());

        let runner = fx.runner();
        runner.set_keep_shared_on_remove(true);
        let res = fx.execute(&fx.plan(&agents, &[]), &runner);
        assert_eq!((res.succeeded, res.failed), (1, 0));
        assert!(!fx.home.join(".agents/skills/alpha").exists());
        assert!(!fx.recorded());
    }

    #[test]
    fn global_remove_refuses_skills_without_a_sync_record() {
        let fx = GlobalFixture::new();
        write_store_skill(&fx.home.join(".claude/skills"), "mine", "mine", "mine");
        let mut plan = fx.plan(&["claude-code"], &[]);
        plan.removed.push("mine".into());

        let runner = fx.runner();
        let res = fx.execute(&plan, &runner);
        assert_eq!((res.succeeded, res.failed), (0, 1));
        assert!(runner.recorded_calls().is_empty());
        assert!(fx.home.join(".claude/skills/mine").is_dir());
    }

    #[test]
    fn identical_copy_is_trashed_only_when_it_holds_files_the_hash_ignores() {
        let tmp = TempDir::new().unwrap();
        write_store_skill(tmp.path(), "alpha", "alpha", "v1");
        let dir = tmp.path().join("alpha");
        fs::write(dir.join(".DS_Store"), "").unwrap();
        let hash = crate::editor::compute_skill_hash(&dir).unwrap();
        let trash = || {
            let mut trashed = 0;
            trash_or_unlink_global_entries(
                "alpha",
                &[tmp.path().to_path_buf()],
                Some(&hash),
                &mut |_| {
                    trashed += 1;
                    Ok(())
                },
            )
            .unwrap();
            trashed
        };
        assert_eq!(trash(), 0);
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(dir.join("scripts/.env"), "KEY=1").unwrap();
        assert_eq!(trash(), 1);
    }
}
