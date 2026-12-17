use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::editor::compute_skill_hash;
use crate::error::{CoreError, CoreResult};
use crate::importer::{
    copy_dir_skipping_git, remove_existing_entry, validate_destination_store_path, ImportChoice,
};
use crate::paths::{
    from_posix_subpath, is_same_or_inside_fs, is_symlink_or_junction, posix_is_same_or_inside,
    resolve_path,
};
use crate::runner::CliRunner;
use crate::slates::{adding_global_skills, load_global_slate, save_global_slate};
use crate::store::{read_skill, scan_store, usable_folder_name, SKILL_FILE_NAME};
use crate::sync_engine::{
    env_claude_config_dir, global_agent_skills_dir, global_install_dirs, load_sync_state,
    normalize_agents, now_iso8601, resolve_home_dir, save_sync_state,
    trash_or_unlink_global_entries, unlink_symlink_path, validate_store_skill_entry, GlobalBinding,
    SyncStepOutcome, SyncedSkillRecord,
};

static MIGRATE_TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

const PRESET_GLOBAL_AGENTS: &[&str] = &[
    "claude-code",
    "cursor",
    "windsurf",
    "antigravity",
    "github-copilot",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalSkillLocation {
    pub agent: String,
    pub path: String,
    pub is_symlink: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnmanagedGlobalSkill {
    pub name: String,
    pub directory_name: String,
    pub declared_name: Option<String>,
    pub description: Option<String>,
    pub real_path: String,
    pub locations: Vec<GlobalSkillLocation>,
    pub is_external_symlink: bool,
    pub existing_store_path: Option<String>,
    pub differs_from_store: bool,
    pub is_unreadable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrateGlobalSkillItem {
    pub source_path: String,
    #[serde(default)]
    pub existing_store_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigratedSkillItem {
    pub name: String,
    pub store_path: String,
    pub copied: bool,
    pub added_to_global: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrateGlobalSkillsResult {
    pub migrated: Vec<MigratedSkillItem>,
    pub sync_outcomes: Vec<SyncStepOutcome>,
    pub sync_succeeded: usize,
    pub sync_failed: usize,
}

struct ScannedGlobalSkill {
    skill: UnmanagedGlobalSkill,
    is_managed: bool,
}

fn global_scan_roots(
    home_dir: &Path,
    claude_config_dir: Option<&str>,
) -> Vec<(&'static str, PathBuf)> {
    let mut roots = Vec::with_capacity(PRESET_GLOBAL_AGENTS.len() + 1);
    roots.push(("shared", home_dir.join(".agents").join("skills")));
    for &agent in PRESET_GLOBAL_AGENTS {
        if let Some(dir) = global_agent_skills_dir(agent, home_dir, claude_config_dir) {
            roots.push((agent, dir));
        }
    }
    roots
}

fn collect_managed_keys(
    store_root: &Path,
    config_path: &Path,
    state_path: &Path,
) -> CoreResult<HashSet<String>> {
    let global_slate = load_global_slate(config_path)?;
    let sync_state = load_sync_state(state_path)?;
    let mut managed = HashSet::new();

    for entry in &global_slate.skills {
        let resolved_declared = validate_store_skill_entry(store_root, entry)
            .ok()
            .filter(|dir| dir.is_dir())
            .and_then(|dir| read_skill(&dir, store_root).declared_name);

        if let Some(declared) = resolved_declared {
            managed.insert(declared.to_lowercase());
        } else if let Some(last) = entry
            .trim()
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
        {
            managed.insert(last.to_lowercase());
        }
    }

    if let Some(global_binding) = sync_state.global {
        for (key, record) in global_binding.synced_skills {
            if !key.trim().is_empty() {
                managed.insert(key.trim().to_lowercase());
            }
            if !record.declared_name.trim().is_empty() {
                managed.insert(record.declared_name.trim().to_lowercase());
            }
        }
    }

    Ok(managed)
}

fn record_global_location(
    by_real_path: &mut BTreeMap<PathBuf, Vec<GlobalSkillLocation>>,
    real_path: PathBuf,
    agent: &str,
    entry_path: &Path,
    is_symlink: bool,
) {
    let loc_path = entry_path.to_string_lossy().into_owned();
    let locs = by_real_path.entry(real_path).or_default();
    if !locs.iter().any(|l| l.agent == agent && l.path == loc_path) {
        locs.push(GlobalSkillLocation {
            agent: agent.to_string(),
            path: loc_path,
            is_symlink,
        });
    }
}

/// Recursively scans a global skills root (e.g. `~/.claude/skills`) to discover both
/// top-level and nested/grouped skills. A directory containing `SKILL.md` is treated as
/// a skill leaf; a directory without `SKILL.md` is walked for nested skills and only
/// emitted as an unreadable top-level entry if it contains no nested skills.
#[allow(clippy::too_many_arguments)]
fn walk_global_root(
    dir: &Path,
    agent: &str,
    store_root: &Path,
    depth: usize,
    ancestor_is_symlink: bool,
    visited: &mut HashSet<PathBuf>,
    by_real_path: &mut BTreeMap<PathBuf, Vec<GlobalSkillLocation>>,
) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let mut dir_entries: Vec<(String, PathBuf, bool)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            let path = entry.path();
            // `is_dir()` follows symlinks and returns false for files and dangling symlinks.
            if !path.is_dir() {
                return None;
            }
            let is_symlink = is_symlink_or_junction(&path);
            Some((name, path, is_symlink))
        })
        .collect();
    dir_entries.sort_by(|a, b| {
        a.0.to_lowercase()
            .cmp(&b.0.to_lowercase())
            .then(a.0.cmp(&b.0))
    });

    let mut found_any = false;
    for (_, entry_path, entry_is_symlink) in dir_entries {
        let real_path = resolve_path(&entry_path);
        if is_same_or_inside_fs(&real_path, store_root) {
            continue;
        }
        let effective_symlink = ancestor_is_symlink || entry_is_symlink;
        if entry_path.join(SKILL_FILE_NAME).is_file() {
            record_global_location(
                by_real_path,
                real_path,
                agent,
                &entry_path,
                effective_symlink,
            );
            found_any = true;
            continue;
        }

        let mut found_nested = false;
        if visited.insert(real_path.clone()) {
            found_nested = walk_global_root(
                &entry_path,
                agent,
                store_root,
                depth + 1,
                effective_symlink,
                visited,
                by_real_path,
            );
            visited.remove(&real_path);
        }

        if found_nested {
            found_any = true;
        } else if depth == 0 {
            // Preserve visibility of genuinely broken top-level directories with no SKILL.md
            // and no nested skills inside.
            record_global_location(
                by_real_path,
                real_path,
                agent,
                &entry_path,
                effective_symlink,
            );
            found_any = true;
        }
    }

    found_any
}

fn scan_all_global_skills_with_home(
    store_root: &Path,
    config_path: &Path,
    state_path: &Path,
    home_dir: &Path,
    claude_config_dir: Option<&str>,
) -> CoreResult<Vec<ScannedGlobalSkill>> {
    let managed_keys = collect_managed_keys(store_root, config_path, state_path)?;
    let scan_roots = global_scan_roots(home_dir, claude_config_dir);

    let mut by_real_path: BTreeMap<PathBuf, Vec<GlobalSkillLocation>> = BTreeMap::new();

    for &(agent, ref root_dir) in &scan_roots {
        let mut visited = HashSet::new();
        visited.insert(resolve_path(root_dir));
        walk_global_root(
            root_dir,
            agent,
            store_root,
            0,
            false,
            &mut visited,
            &mut by_real_path,
        );
    }

    let store_snapshot = scan_store(store_root);
    let mut sorted_store_skills = store_snapshot.skills;
    sorted_store_skills.sort_by(|a, b| {
        a.store_path
            .to_lowercase()
            .cmp(&b.store_path.to_lowercase())
    });
    let mut store_by_declared: HashMap<String, String> = HashMap::new();
    let mut store_unreadable_by_dir: HashMap<String, String> = HashMap::new();
    let mut store_any_by_dir: HashMap<String, String> = HashMap::new();
    for s in &sorted_store_skills {
        if let Some(ref dn) = s.declared_name {
            store_by_declared
                .entry(dn.to_lowercase())
                .or_insert_with(|| s.store_path.clone());
        } else {
            store_unreadable_by_dir
                .entry(s.directory_name.to_lowercase())
                .or_insert_with(|| s.store_path.clone());
        }
        store_any_by_dir
            .entry(s.directory_name.to_lowercase())
            .or_insert_with(|| s.store_path.clone());
    }

    let mut results = Vec::with_capacity(by_real_path.len());
    for (real_path, locations) in by_real_path {
        let skill = read_skill(&real_path, store_root);
        let is_external_symlink = !scan_roots
            .iter()
            .any(|(_, root)| is_same_or_inside_fs(&real_path, root));

        let is_managed = managed_keys.contains(&skill.directory_name.to_lowercase())
            || skill
                .declared_name
                .as_ref()
                .map(|dn| managed_keys.contains(&dn.to_lowercase()))
                .unwrap_or(false)
            || locations.iter().any(|loc| {
                Path::new(&loc.path)
                    .file_name()
                    .map(|n| managed_keys.contains(&n.to_string_lossy().to_lowercase()))
                    .unwrap_or(false)
            });

        let existing_store_path = match skill.declared_name.as_ref() {
            Some(dn) => {
                let dn_key = dn.to_lowercase();
                let dir_key = skill.directory_name.to_lowercase();
                store_by_declared
                    .get(&dn_key)
                    .or_else(|| store_unreadable_by_dir.get(&dir_key))
            }
            None => {
                let dir_key = skill.directory_name.to_lowercase();
                store_by_declared
                    .get(&dir_key)
                    .or_else(|| store_any_by_dir.get(&dir_key))
            }
        }
        .cloned();

        let differs_from_store = match existing_store_path.as_deref() {
            Some(sp) => {
                let store_dir = from_posix_subpath(store_root, sp);
                match (
                    compute_skill_hash(&real_path),
                    compute_skill_hash(&store_dir),
                ) {
                    (Ok(local_hash), Ok(store_hash)) => local_hash != store_hash,
                    _ => true,
                }
            }
            None => false,
        };

        results.push(ScannedGlobalSkill {
            skill: UnmanagedGlobalSkill {
                name: skill.display_name,
                directory_name: skill.directory_name,
                declared_name: skill.declared_name,
                description: skill.description,
                real_path: real_path.to_string_lossy().into_owned(),
                locations,
                is_external_symlink,
                existing_store_path,
                differs_from_store,
                is_unreadable: skill.is_unreadable,
            },
            is_managed,
        });
    }

    results.sort_by(|a, b| {
        a.skill
            .name
            .to_lowercase()
            .cmp(&b.skill.name.to_lowercase())
            .then_with(|| a.skill.real_path.cmp(&b.skill.real_path))
    });

    Ok(results)
}

/// Scans `<home>/.agents/skills` and preset agent global directories, deduplicating by real
/// directory path and excluding skills already managed by Global Slate or `syncedSkills`.
pub fn scan_unmanaged_global_skills_with_home(
    store_root: &Path,
    config_path: &Path,
    state_path: &Path,
    home_dir: &Path,
    claude_config_dir: Option<&str>,
) -> CoreResult<Vec<UnmanagedGlobalSkill>> {
    let all = scan_all_global_skills_with_home(
        store_root,
        config_path,
        state_path,
        home_dir,
        claude_config_dir,
    )?;
    Ok(all
        .into_iter()
        .filter(|entry| !entry.is_managed)
        .map(|entry| entry.skill)
        .collect())
}

pub fn scan_unmanaged_global_skills(
    store_root: &Path,
    config_path: &Path,
    state_path: &Path,
) -> CoreResult<Vec<UnmanagedGlobalSkill>> {
    let home_dir = resolve_home_dir()?;
    let claude_config_dir = env_claude_config_dir();
    scan_unmanaged_global_skills_with_home(
        store_root,
        config_path,
        state_path,
        &home_dir,
        claude_config_dir.as_deref(),
    )
}

enum PlannedMigrationAction {
    ReuseExisting {
        store_path: String,
        store_dir: PathBuf,
    },
    CopyToStore {
        source_dir: PathBuf,
        dest_store_path: String,
        dest_abs: PathBuf,
    },
}

fn unique_sibling_temp_dir(dest_abs: &Path, prefix: &str) -> CoreResult<PathBuf> {
    let parent = dest_abs.parent().ok_or_else(|| {
        CoreError::InvalidPath(format!(
            "Destination path has no parent directory: {}",
            dest_abs.display()
        ))
    })?;
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = MIGRATE_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{prefix}-{pid}-{seq}.tmp"));
        if candidate.symlink_metadata().is_err() {
            return Ok(candidate);
        }
    }
    Err(CoreError::Io(
        "Failed to allocate a unique temporary directory for migration.".to_string(),
    ))
}

/// Copies `source_dir` next to `dest_abs` first, then swaps it in, so a failed copy never leaves a
/// partial skill. A replaced Store skill goes to the system trash via `trash_fn`.
fn atomic_copy_dir_to_store<F, T>(
    source_dir: &Path,
    dest_abs: &Path,
    copy_fn: F,
    trash_fn: &mut T,
) -> CoreResult<()>
where
    F: FnOnce(&Path, &Path) -> CoreResult<()>,
    T: FnMut(&Path) -> CoreResult<()>,
{
    let parent = dest_abs.parent().ok_or_else(|| {
        CoreError::InvalidPath(format!(
            "Destination path has no parent directory: {}",
            dest_abs.display()
        ))
    })?;
    fs::create_dir_all(parent)?;

    let staging_dir = unique_sibling_temp_dir(dest_abs, "slate-migrate")?;
    if let Err(err) = copy_fn(source_dir, &staging_dir) {
        let _ = remove_existing_entry(&staging_dir);
        return Err(err);
    }

    if dest_abs.symlink_metadata().is_ok() {
        if let Err(err) = trash_fn(dest_abs) {
            let _ = remove_existing_entry(&staging_dir);
            return Err(err);
        }
    }
    if let Err(err) = fs::rename(&staging_dir, dest_abs) {
        let _ = remove_existing_entry(&staging_dir);
        return Err(err.into());
    }

    Ok(())
}

/// Migrates one or more unmanaged global skills into the Store, and when `add_to_global` is
/// `true`, adds them to `slates.json`'s `global.skills` and immediately runs `skills add -g`
/// to take over management. When `agents_override` is provided and `add_to_global` is `true`,
/// updates `sync-state.json`'s `global.agents` and installs for those agents. Before `skills
/// add -g` overwrites an existing local real directory with a different version, moves the old
/// local real directory to the system trash via `trash_fn`.
#[allow(clippy::too_many_arguments)]
pub fn migrate_global_skills_with_options<F>(
    store_root: &Path,
    config_path: &Path,
    state_path: &Path,
    items: &[MigrateGlobalSkillItem],
    target_group: Option<&str>,
    conflict_choice: ImportChoice,
    add_to_global: bool,
    agents_override: Option<&[String]>,
    runner: &dyn CliRunner,
    home_dir: &Path,
    claude_config_dir: Option<&str>,
    mut trash_fn: F,
) -> CoreResult<MigrateGlobalSkillsResult>
where
    F: FnMut(&Path) -> CoreResult<()>,
{
    if items.is_empty() {
        return Err(CoreError::Validation(
            "No global skills were provided to migrate.".to_string(),
        ));
    }

    let normalized_group = match target_group {
        Some(g) => {
            if usable_folder_name(g).as_deref() != Some(g) {
                return Err(CoreError::Validation(format!(
                    "\"{g}\" cannot be a group name."
                )));
            }
            if store_root.join(g).join(SKILL_FILE_NAME).is_file() {
                return Err(CoreError::Validation(format!(
                    "\"{g}\" is a skill in the store, not a group."
                )));
            }
            Some(g)
        }
        None => None,
    };

    // Pre-validate config and sync state when adding to Global so corrupt files fail before disk writes.
    let (preloaded_global, preloaded_state, normalized_agents) = if add_to_global {
        let global_slate = load_global_slate(config_path)?;
        let sync_state = load_sync_state(state_path)?;
        let raw_agents = match agents_override {
            Some(override_agents) => override_agents.to_vec(),
            None => sync_state
                .global
                .as_ref()
                .map(|g| g.agents.clone())
                .unwrap_or_else(|| GlobalBinding::default().agents),
        };
        let agents = normalize_agents(&raw_agents)?;
        (Some(global_slate), Some(sync_state), Some(agents))
    } else {
        (None, None, None)
    };

    let store_snapshot = scan_store(store_root);
    let mut seen_dests: HashSet<String> = HashSet::new();
    let mut actions: Vec<PlannedMigrationAction> = Vec::with_capacity(items.len());

    for item in items {
        let src = Path::new(&item.source_path);
        if !src.exists() {
            return Err(CoreError::NotFound(format!(
                "Global skill source does not exist: {}",
                item.source_path
            )));
        }
        if !src.is_dir() {
            return Err(CoreError::InvalidPath(format!(
                "Global skill source is not a directory: {}",
                item.source_path
            )));
        }
        if is_same_or_inside_fs(src, store_root) || is_same_or_inside_fs(store_root, src) {
            return Err(CoreError::InvalidPath(format!(
                "Global skill source \"{}\" cannot be inside or contain the store.",
                item.source_path
            )));
        }

        let validated_existing = match item.existing_store_path.as_deref() {
            Some(raw_existing) => {
                let trimmed = raw_existing.trim();
                let existing_dir = validate_destination_store_path(store_root, trimmed)?;
                if !existing_dir.exists() {
                    return Err(CoreError::NotFound(format!(
                        "Existing store skill \"{trimmed}\" does not exist."
                    )));
                }
                if !existing_dir.is_dir() {
                    return Err(CoreError::Validation(format!(
                        "Existing store path \"{trimmed}\" is not a directory."
                    )));
                }
                if !existing_dir.join(SKILL_FILE_NAME).is_file() {
                    return Err(CoreError::Validation(format!(
                        "Existing store path \"{trimmed}\" is not a skill directory (missing {SKILL_FILE_NAME})."
                    )));
                }
                let existing_lower = trimmed.to_lowercase();
                let holds_nested_skills = store_snapshot.skills.iter().any(|existing| {
                    existing.store_path.to_lowercase() != existing_lower
                        && posix_is_same_or_inside(&existing.store_path, trimmed)
                });
                if holds_nested_skills {
                    return Err(CoreError::Validation(format!(
                        "\"{trimmed}\" is a group directory containing nested skills and cannot be targeted as a skill."
                    )));
                }
                Some((trimmed.to_string(), existing_dir))
            }
            None => None,
        };

        if let Some((existing_store_path, existing_dir)) = validated_existing {
            let dest_lower = existing_store_path.to_lowercase();
            if !seen_dests.insert(dest_lower) {
                return Err(CoreError::Conflict(format!(
                    "Multiple selected skills target \"{existing_store_path}\"."
                )));
            }
            match conflict_choice {
                ImportChoice::Skip => {
                    actions.push(PlannedMigrationAction::ReuseExisting {
                        store_path: existing_store_path,
                        store_dir: existing_dir,
                    });
                }
                ImportChoice::Replace => {
                    actions.push(PlannedMigrationAction::CopyToStore {
                        source_dir: src.to_path_buf(),
                        dest_store_path: existing_store_path,
                        dest_abs: existing_dir,
                    });
                }
            }
            continue;
        }

        let folder_name = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if usable_folder_name(&folder_name).as_deref() != Some(folder_name.as_str()) {
            return Err(CoreError::Validation(format!(
                "\"{folder_name}\" cannot be migrated as a skill folder name."
            )));
        }

        let dest_store_path = match normalized_group {
            Some(g) => format!("{g}/{folder_name}"),
            None => folder_name,
        };
        let dest_abs = validate_destination_store_path(store_root, &dest_store_path)?;

        let dest_lower = dest_store_path.to_lowercase();
        if !seen_dests.insert(dest_lower.clone()) {
            return Err(CoreError::Conflict(format!(
                "Multiple selected skills would be migrated to \"{dest_store_path}\"."
            )));
        }

        if dest_abs.symlink_metadata().is_ok() {
            let holds_nested_skills = store_snapshot.skills.iter().any(|existing| {
                existing.store_path.to_lowercase() != dest_lower
                    && posix_is_same_or_inside(&existing.store_path, &dest_store_path)
            });
            if holds_nested_skills {
                return Err(CoreError::Conflict(format!(
                    "\"{dest_store_path}\" is a group of skills; a skill cannot replace it."
                )));
            }
        }

        actions.push(PlannedMigrationAction::CopyToStore {
            source_dir: src.to_path_buf(),
            dest_store_path,
            dest_abs,
        });
    }

    // F4: Refuse folder-name collision when destination already holds a different skill
    // (both declared_name are Some and differ case-insensitively), regardless of Skip/Replace.
    for action in &actions {
        if let PlannedMigrationAction::CopyToStore {
            source_dir,
            dest_store_path,
            dest_abs,
        } = action
        {
            if dest_abs.is_dir() {
                let dest_skill = read_skill(dest_abs, store_root);
                let src_skill = read_skill(source_dir, store_root);
                if let (Some(dest_dn), Some(src_dn)) =
                    (dest_skill.declared_name, src_skill.declared_name)
                {
                    if dest_dn.to_lowercase() != src_dn.to_lowercase() {
                        return Err(CoreError::Conflict(format!(
                            "Store destination \"{dest_store_path}\" already contains a different skill (\"{dest_dn}\") and cannot be reused or replaced by \"{src_dn}\"."
                        )));
                    }
                }
            }
        }
    }

    if let Some(ref global_slate) = preloaded_global {
        let mut existing_global_names: HashMap<String, String> = HashMap::new();
        for entry in &global_slate.skills {
            if seen_dests.contains(&entry.trim().to_lowercase()) {
                continue;
            }
            if let Ok(skill_dir) = validate_store_skill_entry(store_root, entry) {
                if skill_dir.is_dir() {
                    let skill = read_skill(&skill_dir, store_root);
                    if let Some(dn) = skill.declared_name {
                        existing_global_names.insert(dn.to_lowercase(), entry.clone());
                    }
                }
            }
        }

        let mut batch_declared_names: HashMap<String, String> = HashMap::new();
        for action in &actions {
            let (target_store_path, inspect_dir): (&str, &Path) = match action {
                PlannedMigrationAction::ReuseExisting {
                    store_path,
                    store_dir,
                } => (store_path.as_str(), store_dir.as_path()),
                PlannedMigrationAction::CopyToStore {
                    source_dir,
                    dest_store_path,
                    dest_abs,
                } => {
                    let will_reuse_existing = dest_abs.symlink_metadata().is_ok()
                        && conflict_choice == ImportChoice::Skip;
                    if will_reuse_existing {
                        (dest_store_path.as_str(), dest_abs.as_path())
                    } else {
                        if is_symlink_or_junction(&source_dir.join(SKILL_FILE_NAME)) {
                            return Err(CoreError::Validation(format!(
                                "Skill \"{dest_store_path}\" has a symlinked {SKILL_FILE_NAME} that cannot be copied into Store and added to Global."
                            )));
                        }
                        (dest_store_path.as_str(), source_dir.as_path())
                    }
                }
            };

            let skill = read_skill(inspect_dir, store_root);
            let declared_name = skill.declared_name.ok_or_else(|| {
                CoreError::Validation(format!(
                    "Skill \"{target_store_path}\" has an unreadable or missing {SKILL_FILE_NAME} frontmatter name and cannot be added to Global."
                ))
            })?;

            let key = declared_name.to_lowercase();
            if let Some(prev_target) =
                batch_declared_names.insert(key.clone(), target_store_path.to_string())
            {
                return Err(CoreError::Conflict(format!(
                    "Multiple selected skills declare the same name \"{declared_name}\" ({prev_target} and {target_store_path})."
                )));
            }
            if let Some(existing_entry) = existing_global_names.get(&key) {
                return Err(CoreError::Conflict(format!(
                    "Global already contains a skill named \"{declared_name}\" ({existing_entry}), which conflicts with \"{target_store_path}\"."
                )));
            }
        }
    }

    fs::create_dir_all(store_root)?;

    let mut migrated: Vec<MigratedSkillItem> = Vec::with_capacity(actions.len());
    for action in actions {
        match action {
            PlannedMigrationAction::ReuseExisting {
                store_path,
                store_dir,
            } => {
                let skill = read_skill(&store_dir, store_root);
                migrated.push(MigratedSkillItem {
                    name: skill.display_name,
                    store_path,
                    copied: false,
                    added_to_global: false,
                });
            }
            PlannedMigrationAction::CopyToStore {
                source_dir,
                dest_store_path,
                dest_abs,
            } => {
                let exists_on_disk = dest_abs.symlink_metadata().is_ok();
                let copied = if exists_on_disk && conflict_choice == ImportChoice::Skip {
                    false
                } else {
                    atomic_copy_dir_to_store(
                        &source_dir,
                        &dest_abs,
                        |src, dst| {
                            let mut visited = HashSet::new();
                            copy_dir_skipping_git(src, dst, &mut visited)
                        },
                        &mut trash_fn,
                    )?;
                    true
                };
                let skill = read_skill(&dest_abs, store_root);
                migrated.push(MigratedSkillItem {
                    name: skill.display_name,
                    store_path: dest_store_path,
                    copied,
                    added_to_global: false,
                });
            }
        }
    }

    if !add_to_global {
        return Ok(MigrateGlobalSkillsResult {
            migrated,
            sync_outcomes: Vec::new(),
            sync_succeeded: 0,
            sync_failed: 0,
        });
    }

    let store_paths: Vec<String> = migrated.iter().map(|m| m.store_path.clone()).collect();
    let global_slate = preloaded_global.expect("preloaded global slate");
    let updated_global = adding_global_skills(&global_slate, &store_paths);
    save_global_slate(config_path, &updated_global)?;
    for item in &mut migrated {
        item.added_to_global = true;
    }

    let mut state = preloaded_state.expect("preloaded sync state");
    let agents = normalized_agents.expect("normalized agents");
    if agents_override.is_some() {
        let binding = state.global.get_or_insert_with(GlobalBinding::default);
        binding.agents = agents.clone();
        save_sync_state(state_path, &state)?;
    }
    let mut sorted_agents = agents.clone();
    sorted_agents.sort_by_key(|a| a.to_lowercase());

    let mut sync_outcomes = Vec::with_capacity(migrated.len());
    let mut sync_succeeded = 0usize;
    let mut sync_failed = 0usize;

    for item in &migrated {
        let skill_dir = from_posix_subpath(store_root, &item.store_path);
        let skill = read_skill(&skill_dir, store_root);
        let Some(declared_name) = skill.declared_name else {
            sync_failed += 1;
            sync_outcomes.push(SyncStepOutcome {
                action: "add".to_string(),
                skill_name: item.name.clone(),
                success: false,
                stdout: String::new(),
                stderr: String::new(),
                error: Some(format!(
                    "Skill \"{}\" has an unreadable or missing SKILL.md frontmatter name.",
                    item.store_path
                )),
            });
            continue;
        };

        let content_hash = match compute_skill_hash(&skill_dir) {
            Ok(hash) => hash,
            Err(err) => {
                sync_failed += 1;
                sync_outcomes.push(SyncStepOutcome {
                    action: "add".to_string(),
                    skill_name: declared_name,
                    success: false,
                    stdout: String::new(),
                    stderr: String::new(),
                    error: Some(err.to_string()),
                });
                continue;
            }
        };

        // F3: Before `skills add -g` overwrites an existing local real directory with a
        // different version (e.g. adopting the Store version over a modified local copy),
        // move the old local real directory to the system trash.
        if let Err(err) = trash_or_unlink_global_entries(
            &declared_name,
            &global_install_dirs(&agents, home_dir, claude_config_dir),
            Some(&content_hash),
            &mut trash_fn,
        ) {
            sync_failed += 1;
            sync_outcomes.push(SyncStepOutcome {
                action: "add".to_string(),
                skill_name: declared_name,
                success: false,
                stdout: String::new(),
                stderr: String::new(),
                error: Some(format!(
                    "Failed to move existing global skill to trash before replacing: {err}"
                )),
            });
            continue;
        }

        let abs_store_path = resolve_path(&skill_dir).to_string_lossy().into_owned();
        let mut args: Vec<&str> = Vec::with_capacity(agents.len() + 5);
        args.push("add");
        args.push(&abs_store_path);
        args.push("-g");
        args.push("-a");
        for agent in &agents {
            args.push(agent.as_str());
        }
        args.push("-y");

        match runner.run("skills", &args, None, &[]) {
            Ok(out) if out.success() => {
                sync_succeeded += 1;
                let binding = state.global.get_or_insert_with(|| GlobalBinding {
                    agents: agents.clone(),
                    last_synced_at: None,
                    synced_skills: BTreeMap::new(),
                });
                binding.synced_skills.insert(
                    declared_name.to_lowercase(),
                    SyncedSkillRecord {
                        store_path: item.store_path.clone(),
                        declared_name: declared_name.clone(),
                        content_hash,
                        agents: sorted_agents.clone(),
                    },
                );
                binding.last_synced_at = Some(now_iso8601());
                save_sync_state(state_path, &state)?;
                sync_outcomes.push(SyncStepOutcome {
                    action: "add".to_string(),
                    skill_name: declared_name,
                    success: true,
                    stdout: out.stdout,
                    stderr: out.stderr,
                    error: None,
                });
            }
            Ok(out) => {
                sync_failed += 1;
                sync_outcomes.push(SyncStepOutcome {
                    action: "add".to_string(),
                    skill_name: declared_name,
                    success: false,
                    stdout: out.stdout,
                    stderr: out.stderr,
                    error: Some(format!("`skills add` exited with status {}", out.status)),
                });
            }
            Err(err) => {
                sync_failed += 1;
                sync_outcomes.push(SyncStepOutcome {
                    action: "add".to_string(),
                    skill_name: declared_name,
                    success: false,
                    stdout: String::new(),
                    stderr: String::new(),
                    error: Some(err.to_string()),
                });
            }
        }
    }

    Ok(MigrateGlobalSkillsResult {
        migrated,
        sync_outcomes,
        sync_succeeded,
        sync_failed,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn migrate_global_skills_for_agents(
    store_root: &Path,
    config_path: &Path,
    state_path: &Path,
    items: &[MigrateGlobalSkillItem],
    target_group: Option<&str>,
    conflict_choice: ImportChoice,
    add_to_global: bool,
    agents_override: Option<&[String]>,
    runner: &dyn CliRunner,
) -> CoreResult<MigrateGlobalSkillsResult> {
    let home_dir = resolve_home_dir()?;
    let claude_config_dir = env_claude_config_dir();
    migrate_global_skills_with_options(
        store_root,
        config_path,
        state_path,
        items,
        target_group,
        conflict_choice,
        add_to_global,
        agents_override,
        runner,
        &home_dir,
        claude_config_dir.as_deref(),
        |path| trash::delete(path).map_err(|e| CoreError::Io(e.to_string())),
    )
}

/// Safely removes an unmanaged global skill identified by its scanned `real_path`.
/// Never invokes `skills remove -g -y` (which permanently deletes same-named skills across
/// all agents without using the system trash). Refuses to remove managed skills
/// (`CoreError::Conflict`) or paths outside the scanned global directories
/// (`CoreError::NotFound`). Symlinks are unlinked without touching their target; local real
/// directories are sent to the system trash via `trash_fn`.
#[allow(clippy::too_many_arguments)]
pub fn remove_unmanaged_global_skill_with_home<F>(
    store_root: &Path,
    config_path: &Path,
    state_path: &Path,
    _runner: &dyn CliRunner,
    real_path: &str,
    home_dir: &Path,
    claude_config_dir: Option<&str>,
    mut trash_fn: F,
) -> CoreResult<()>
where
    F: FnMut(&Path) -> CoreResult<()>,
{
    if real_path.trim().is_empty() {
        return Err(CoreError::NotFound(
            "Global skill path cannot be empty.".to_string(),
        ));
    }
    let target_real = resolve_path(Path::new(real_path));
    let all = scan_all_global_skills_with_home(
        store_root,
        config_path,
        state_path,
        home_dir,
        claude_config_dir,
    )?;

    let found = all
        .into_iter()
        .find(|entry| resolve_path(Path::new(&entry.skill.real_path)) == target_real)
        .ok_or_else(|| {
            CoreError::NotFound(format!(
                "Unmanaged global skill not found at \"{real_path}\"."
            ))
        })?;

    if found.is_managed {
        return Err(CoreError::Conflict(format!(
            "Skill \"{}\" is already managed by Global Slate and cannot be removed here.",
            found.skill.name
        )));
    }

    // Refuse removing a skill whose only location is a real subfolder inside an external
    // symlinked parent folder (cannot unlink individually without modifying the external target).
    let has_only_nested_in_external_symlink = found.skill.is_external_symlink
        && found
            .skill
            .locations
            .iter()
            .all(|l| !is_symlink_or_junction(Path::new(&l.path)));
    if has_only_nested_in_external_symlink {
        return Err(CoreError::Validation(format!(
            "Skill \"{}\" lives inside a symlinked external folder and cannot be removed individually.",
            found.skill.name
        )));
    }

    // First pass: unlink any direct symlinks or junctions (never touching symlink targets).
    for loc in &found.skill.locations {
        let loc_path = Path::new(&loc.path);
        if loc_path.symlink_metadata().is_err() {
            continue;
        }
        if is_symlink_or_junction(loc_path) {
            unlink_symlink_path(loc_path)?;
        }
    }

    // Second pass: move any remaining local real directories to the system trash.
    if !found.skill.is_external_symlink {
        for loc in &found.skill.locations {
            let loc_path = Path::new(&loc.path);
            if loc_path.symlink_metadata().is_err() {
                continue;
            }
            if !loc.is_symlink && !is_symlink_or_junction(loc_path) {
                trash_fn(loc_path)?;
            }
        }
    }

    Ok(())
}

pub fn remove_unmanaged_global_skill(
    store_root: &Path,
    config_path: &Path,
    state_path: &Path,
    runner: &dyn CliRunner,
    real_path: &str,
) -> CoreResult<()> {
    let home_dir = resolve_home_dir()?;
    let claude_config_dir = env_claude_config_dir();
    remove_unmanaged_global_skill_with_home(
        store_root,
        config_path,
        state_path,
        runner,
        real_path,
        &home_dir,
        claude_config_dir.as_deref(),
        |path| trash::delete(path).map_err(|e| CoreError::Io(e.to_string())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::CommandOutput;
    use crate::slates::{save_slates_config, GlobalSlate, Slate, SlatesConfig};
    use crate::sync_engine::{update_global_config, SyncStateFile};
    use std::sync::Mutex;
    use tempfile::TempDir;

    /// Runs a migration with a stand-in for the system trash.
    #[allow(clippy::too_many_arguments)]
    fn migrate_global_skills_with_home(
        store_root: &Path,
        config_path: &Path,
        state_path: &Path,
        items: &[MigrateGlobalSkillItem],
        target_group: Option<&str>,
        conflict_choice: ImportChoice,
        add_to_global: bool,
        runner: &dyn CliRunner,
        home_dir: &Path,
        claude_config_dir: Option<&str>,
    ) -> CoreResult<MigrateGlobalSkillsResult> {
        migrate_global_skills_with_options(
            store_root,
            config_path,
            state_path,
            items,
            target_group,
            conflict_choice,
            add_to_global,
            None,
            runner,
            home_dir,
            claude_config_dir,
            |path| fs::remove_dir_all(path).map_err(CoreError::from),
        )
    }

    fn write_skill_md(dir: &Path, name: &str, desc: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join(SKILL_FILE_NAME),
            format!("---\nname: {name}\ndescription: {desc}\n---\n# {name}\nBody\n"),
        )
        .unwrap();
    }

    #[cfg(unix)]
    fn symlink_dir(src: &Path, dst: &Path) {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        std::os::unix::fs::symlink(src, dst).unwrap();
    }

    struct MockGlobalRunner {
        calls: Mutex<Vec<Vec<String>>>,
        cwds: Mutex<Vec<Option<PathBuf>>>,
        fail_on_substr: Mutex<HashSet<String>>,
        missing_cli: bool,
        home_dir: Option<PathBuf>,
    }

    impl MockGlobalRunner {
        fn new(home_dir: Option<PathBuf>) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                cwds: Mutex::new(Vec::new()),
                fail_on_substr: Mutex::new(HashSet::new()),
                missing_cli: false,
                home_dir,
            }
        }

        fn missing_cli() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                cwds: Mutex::new(Vec::new()),
                fail_on_substr: Mutex::new(HashSet::new()),
                missing_cli: true,
                home_dir: None,
            }
        }

        fn fail_when_arg_contains(&self, substr: &str) {
            self.fail_on_substr
                .lock()
                .unwrap()
                .insert(substr.to_string());
        }

        fn recorded_calls(&self) -> Vec<Vec<String>> {
            self.calls.lock().unwrap().clone()
        }

        fn recorded_cwds(&self) -> Vec<Option<PathBuf>> {
            self.cwds.lock().unwrap().clone()
        }
    }

    impl CliRunner for MockGlobalRunner {
        fn run(
            &self,
            program: &str,
            args: &[&str],
            cwd: Option<&Path>,
            _env: &[(&str, &str)],
        ) -> CoreResult<CommandOutput> {
            let mut full = vec![program.to_string()];
            full.extend(args.iter().map(|s| s.to_string()));
            self.calls.lock().unwrap().push(full);
            self.cwds.lock().unwrap().push(cwd.map(Path::to_path_buf));

            if self.missing_cli {
                return Err(CoreError::Command(
                    "skills CLI not found on PATH".to_string(),
                ));
            }

            let fails = self.fail_on_substr.lock().unwrap();
            if args.iter().any(|a| fails.iter().any(|f| a.contains(f))) {
                return Ok(CommandOutput {
                    status: 1,
                    stdout: String::new(),
                    stderr: "simulated failure".to_string(),
                });
            }

            // Simulate `skills remove <name> -g -y` cleaning `~/.agents/skills/<name>`
            // and its claude-code symlink if present.
            if program == "skills" && args.first() == Some(&"remove") && args.contains(&"-g") {
                if let (Some(name), Some(home)) = (args.get(1), self.home_dir.as_ref()) {
                    let shared = home.join(".agents").join("skills").join(name);
                    if shared.symlink_metadata().is_ok() {
                        let _ = remove_existing_entry(&shared);
                    }
                    let claude = home.join(".claude").join("skills").join(name);
                    if claude.symlink_metadata().is_ok() {
                        let _ = remove_existing_entry(&claude);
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
    fn scans_across_dirs_excludes_managed_and_matches_store() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents").join("skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        // Store has:
        // - `backend/code-review` (declared_name: code-review) -> NOT in global slate, matches unmanaged
        // - `managed-in-slate` (declared_name: managed-declared) -> IN global slate
        write_skill_md(
            &store.join("backend/code-review"),
            "code-review",
            "Store CR",
        );
        write_skill_md(
            &store.join("managed-in-slate"),
            "managed-declared",
            "Managed",
        );

        save_slates_config(
            &config_path,
            &SlatesConfig {
                slates: vec![Slate {
                    name: "dev".to_string(),
                    skills: vec!["backend/code-review".to_string()],
                }],
                global: GlobalSlate {
                    skills: vec!["managed-in-slate".to_string()],
                },
            },
        )
        .unwrap();

        // Sync state has `synced-only` in synced_skills (removed from global.skills, pending remove).
        let mut sync_state = SyncStateFile::default();
        let mut gb = GlobalBinding::default();
        gb.synced_skills.insert(
            "synced-only".to_string(),
            SyncedSkillRecord {
                store_path: "synced-only".to_string(),
                declared_name: "synced-only".to_string(),
                content_hash: "abc".to_string(),
                agents: vec!["claude-code".to_string()],
            },
        );
        sync_state.global = Some(gb);
        save_sync_state(&state_path, &sync_state).unwrap();

        // 1. Shared real dir `code-review` -> existing_store_path = Some("backend/code-review").
        let shared_cr = home.join(".agents/skills/code-review");
        write_skill_md(&shared_cr, "code-review", "Global CR");

        // 2. Manual skill placed directly in windsurf -> is_external_symlink = false.
        let windsurf_manual = home.join(".codeium/windsurf/skills/manual-helper");
        write_skill_md(&windsurf_manual, "manual-helper", "Manual");

        // 3. Managed by global.skills (matches declared_name) -> must be excluded.
        write_skill_md(
            &home.join(".agents/skills/managed-declared"),
            "managed-declared",
            "Managed",
        );

        // 4. Managed by synced_skills -> must be excluded.
        write_skill_md(
            &home.join(".agents/skills/synced-only"),
            "synced-only",
            "Synced",
        );

        // 5. Ignored entries: dot dir, regular file.
        fs::create_dir_all(home.join(".agents/skills/.hidden")).unwrap();
        fs::write(home.join(".agents/skills/README.md"), "not a dir").unwrap();

        let found =
            scan_unmanaged_global_skills_with_home(&store, &config_path, &state_path, &home, None)
                .unwrap();

        let names: Vec<&str> = found.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["code-review", "manual-helper"]);

        let cr = &found[0];
        assert_eq!(
            cr.existing_store_path.as_deref(),
            Some("backend/code-review")
        );
        assert!(!cr.is_external_symlink);
        assert_eq!(cr.locations.len(), 1);
        assert_eq!(cr.locations[0].agent, "shared");
        assert!(!cr.locations[0].is_symlink);

        let manual = &found[1];
        assert!(!manual.is_external_symlink);
        assert_eq!(manual.locations.len(), 1);
        assert_eq!(manual.locations[0].agent, "windsurf");
        assert!(!manual.locations[0].is_symlink);
    }

    #[cfg(unix)]
    #[test]
    fn scans_deduplicates_symlinks_marks_external_and_skips_dangling_or_store_links() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents").join("skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        write_skill_md(
            &store.join("backend/code-review"),
            "code-review",
            "Store CR",
        );

        // Shared real dir symlinked into claude-code and cursor -> deduped into 1 item.
        let shared_cr = home.join(".agents/skills/code-review");
        write_skill_md(&shared_cr, "code-review", "Global CR");
        symlink_dir(&shared_cr, &home.join(".claude/skills/code-review"));
        symlink_dir(&shared_cr, &home.join(".cursor/skills/code-review"));

        // External symlink in antigravity pointing to external repo -> is_external_symlink = true.
        let external_repo_skill = tmp.path().join("external-repo/ext-plugin");
        write_skill_md(&external_repo_skill, "ext-plugin", "External");
        symlink_dir(
            &external_repo_skill,
            &home.join(".gemini/config/skills/ext-plugin"),
        );

        // Ignored symlinks: dangling symlink and symlink pointing into store_root.
        symlink_dir(
            &tmp.path().join("does-not-exist"),
            &home.join(".claude/skills/dangling"),
        );
        symlink_dir(
            &store.join("backend/code-review"),
            &home.join(".copilot/skills/store-link"),
        );

        let found =
            scan_unmanaged_global_skills_with_home(&store, &config_path, &state_path, &home, None)
                .unwrap();

        let names: Vec<&str> = found.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["code-review", "ext-plugin"]);

        let cr = &found[0];
        assert_eq!(
            cr.existing_store_path.as_deref(),
            Some("backend/code-review")
        );
        assert!(!cr.is_external_symlink);
        let cr_agents: Vec<&str> = cr.locations.iter().map(|l| l.agent.as_str()).collect();
        assert_eq!(cr_agents, vec!["shared", "claude-code", "cursor"]);
        assert!(!cr.locations[0].is_symlink);
        assert!(cr.locations[1].is_symlink);
        assert!(cr.locations[2].is_symlink);

        let ext = &found[1];
        assert!(ext.is_external_symlink);
        assert_eq!(ext.existing_store_path, None);
        assert_eq!(ext.locations.len(), 1);
        assert_eq!(ext.locations[0].agent, "antigravity");
        assert!(ext.locations[0].is_symlink);
    }

    #[test]
    fn scan_respects_claude_config_dir_with_tilde() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        let custom_claude_skill = home.join("custom-claude/skills/alpha");
        write_skill_md(&custom_claude_skill, "alpha", "Custom Claude");

        let found = scan_unmanaged_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &home,
            Some("~/custom-claude"),
        )
        .unwrap();

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "alpha");
        assert!(!found[0].is_external_symlink);
        assert_eq!(found[0].locations[0].agent, "claude-code");
    }

    #[test]
    fn migrate_to_store_and_global_auto_syncs_and_records_snapshot() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        // Preserve existing named slates and configured global agents.
        save_slates_config(
            &config_path,
            &SlatesConfig {
                slates: vec![Slate {
                    name: "backend".to_string(),
                    skills: vec!["existing".to_string()],
                }],
                global: GlobalSlate::default(),
            },
        )
        .unwrap();
        update_global_config(
            &state_path,
            vec!["cursor".to_string(), "claude-code".to_string()],
        )
        .unwrap();

        let src = home.join(".agents/skills/my-skill");
        write_skill_md(&src, "my-skill", "Desc");
        fs::create_dir_all(src.join(".git")).unwrap();
        fs::write(src.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();

        let runner = MockGlobalRunner::new(Some(home.clone()));
        let res = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: src.to_string_lossy().into_owned(),
                existing_store_path: None,
            }],
            Some("imported"),
            ImportChoice::Skip,
            true,
            &runner,
            &home,
            None,
        )
        .unwrap();

        assert_eq!(res.migrated.len(), 1);
        assert_eq!(res.migrated[0].store_path, "imported/my-skill");
        assert!(res.migrated[0].copied);
        assert!(res.migrated[0].added_to_global);
        assert_eq!(res.sync_succeeded, 1);
        assert_eq!(res.sync_failed, 0);
        assert_eq!(res.sync_outcomes.len(), 1);
        assert!(res.sync_outcomes[0].success);

        // The original holds `.git`, which the Store copy lacks, so it goes to the trash instead of
        // being overwritten by the CLI.
        assert!(!src.exists());
        // Store copy exists and `.git` was skipped.
        assert!(store.join("imported/my-skill/SKILL.md").is_file());
        assert!(!store.join("imported/my-skill/.git").exists());

        // `slates.json` updated with global skill while preserving existing slates.
        let global = load_global_slate(&config_path).unwrap();
        assert_eq!(global.skills, vec!["imported/my-skill"]);
        assert_eq!(
            crate::slates::load_slates(&config_path),
            crate::slates::ConfigState::Loaded(vec![Slate {
                name: "backend".to_string(),
                skills: vec!["existing".to_string()],
            }])
        );

        // `skills add <abs_store_path> -g -a cursor claude-code -y` called with cwd == None.
        let calls = runner.recorded_calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0][0], "skills");
        assert_eq!(calls[0][1], "add");
        assert_eq!(
            calls[0][2],
            resolve_path(&store.join("imported/my-skill"))
                .to_string_lossy()
                .into_owned()
        );
        assert_eq!(&calls[0][3..], &["-g", "-a", "cursor", "claude-code", "-y"]);
        assert_eq!(runner.recorded_cwds(), vec![None]);

        // `sync-state.json` persisted snapshot.
        let state = load_sync_state(&state_path).unwrap();
        let gb = state.global.unwrap();
        assert!(gb.last_synced_at.is_some());
        let rec = gb.synced_skills.get("my-skill").unwrap();
        assert_eq!(rec.store_path, "imported/my-skill");
        assert_eq!(rec.declared_name, "my-skill");
        assert_eq!(rec.agents, vec!["claude-code", "cursor"]);
        assert!(!rec.content_hash.is_empty());
    }

    #[test]
    fn migrate_import_only_does_not_touch_global_or_run_sync() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        let src = home.join(".claude/skills/only-store");
        write_skill_md(&src, "only-store", "Desc");

        let runner = MockGlobalRunner::new(Some(home.clone()));
        let res = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: src.to_string_lossy().into_owned(),
                existing_store_path: None,
            }],
            None,
            ImportChoice::Skip,
            false,
            &runner,
            &home,
            None,
        )
        .unwrap();

        assert_eq!(res.migrated.len(), 1);
        assert!(res.migrated[0].copied);
        assert!(!res.migrated[0].added_to_global);
        assert_eq!(res.sync_succeeded, 0);
        assert_eq!(res.sync_failed, 0);
        assert!(res.sync_outcomes.is_empty());
        assert!(runner.recorded_calls().is_empty());
        assert!(store.join("only-store/SKILL.md").is_file());
        assert!(!config_path.exists());
        assert!(!state_path.exists());
    }

    #[test]
    fn migrate_sync_failure_does_not_rollback_store_or_global() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        let src_ok = home.join(".agents/skills/alpha");
        let src_fail = home.join(".agents/skills/beta");
        write_skill_md(&src_ok, "alpha", "Alpha");
        write_skill_md(&src_fail, "beta", "Beta");

        let runner = MockGlobalRunner::new(Some(home.clone()));
        runner.fail_when_arg_contains("beta");

        let res = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[
                MigrateGlobalSkillItem {
                    source_path: src_ok.to_string_lossy().into_owned(),
                    existing_store_path: None,
                },
                MigrateGlobalSkillItem {
                    source_path: src_fail.to_string_lossy().into_owned(),
                    existing_store_path: None,
                },
            ],
            None,
            ImportChoice::Skip,
            true,
            &runner,
            &home,
            None,
        )
        .unwrap();

        assert_eq!(res.sync_succeeded, 1);
        assert_eq!(res.sync_failed, 1);
        assert!(res.sync_outcomes[0].success);
        assert!(!res.sync_outcomes[1].success);

        // Both copied to Store and added to global.skills.
        assert!(store.join("alpha/SKILL.md").is_file());
        assert!(store.join("beta/SKILL.md").is_file());
        assert_eq!(
            load_global_slate(&config_path).unwrap().skills,
            vec!["alpha", "beta"]
        );

        // Only `alpha` recorded in synced_skills; `beta` remains pending for retry.
        let state = load_sync_state(&state_path).unwrap();
        let gb = state.global.unwrap();
        assert!(gb.synced_skills.contains_key("alpha"));
        assert!(!gb.synced_skills.contains_key("beta"));

        // Missing CLI also records failure without rolling back.
        let src_gamma = home.join(".agents/skills/gamma");
        write_skill_md(&src_gamma, "gamma", "Gamma");
        let missing_runner = MockGlobalRunner::missing_cli();
        let res2 = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: src_gamma.to_string_lossy().into_owned(),
                existing_store_path: None,
            }],
            None,
            ImportChoice::Skip,
            true,
            &missing_runner,
            &home,
            None,
        )
        .unwrap();
        assert_eq!(res2.sync_succeeded, 0);
        assert_eq!(res2.sync_failed, 1);
        assert!(store.join("gamma/SKILL.md").is_file());
        assert!(load_global_slate(&config_path)
            .unwrap()
            .skills
            .contains(&"gamma".to_string()));
    }

    #[test]
    fn migrate_with_existing_store_path_and_skip_adopts_without_copying() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        write_skill_md(
            &store.join("team/code-review"),
            "code-review",
            "Store version",
        );
        let global_dir = home.join(".agents/skills/code-review");
        write_skill_md(&global_dir, "code-review", "Global version");

        let runner = MockGlobalRunner::new(Some(home.clone()));
        let res = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: global_dir.to_string_lossy().into_owned(),
                existing_store_path: Some("team/code-review".to_string()),
            }],
            None,
            ImportChoice::Skip,
            true,
            &runner,
            &home,
            None,
        )
        .unwrap();

        assert_eq!(res.migrated.len(), 1);
        assert_eq!(res.migrated[0].store_path, "team/code-review");
        assert!(!res.migrated[0].copied);
        assert!(res.migrated[0].added_to_global);
        assert_eq!(res.sync_succeeded, 1);

        // Store content was NOT overwritten, and no duplicate root copy was created.
        let store_md = fs::read_to_string(store.join("team/code-review/SKILL.md")).unwrap();
        assert!(store_md.contains("Store version"));
        assert!(!store.join("code-review").exists());
        assert_eq!(
            load_global_slate(&config_path).unwrap().skills,
            vec!["team/code-review"]
        );
    }

    #[test]
    fn migrate_rejects_invalid_group_traversal_and_store_source() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        let global_dir = home.join(".agents/skills/demo");
        write_skill_md(&global_dir, "demo", "Demo");
        write_skill_md(&store.join("in-store"), "in-store", "Store");

        let runner = MockGlobalRunner::new(Some(home.clone()));

        // Invalid group name
        let err = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: global_dir.to_string_lossy().into_owned(),
                existing_store_path: None,
            }],
            Some("../escape"),
            ImportChoice::Skip,
            false,
            &runner,
            &home,
            None,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Validation(_)));

        // Source inside store_root
        let err = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: store.join("in-store").to_string_lossy().into_owned(),
                existing_store_path: None,
            }],
            None,
            ImportChoice::Skip,
            false,
            &runner,
            &home,
            None,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::InvalidPath(_)));

        // Traversal in existing_store_path
        let err = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: global_dir.to_string_lossy().into_owned(),
                existing_store_path: Some("../outside".to_string()),
            }],
            None,
            ImportChoice::Skip,
            false,
            &runner,
            &home,
            None,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::InvalidPath(_)));
    }

    #[test]
    fn migrate_replace_overwrites_existing_store_destination_while_skip_reuses_it() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        write_skill_md(&store.join("alpha"), "alpha", "Old Store");
        let global_dir = home.join(".agents/skills/alpha");
        write_skill_md(&global_dir, "alpha", "New Global");

        let runner = MockGlobalRunner::new(Some(home.clone()));

        // Skip reuses existing destination without overwriting.
        let res_skip = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: global_dir.to_string_lossy().into_owned(),
                existing_store_path: None,
            }],
            None,
            ImportChoice::Skip,
            false,
            &runner,
            &home,
            None,
        )
        .unwrap();
        assert!(!res_skip.migrated[0].copied);
        assert!(fs::read_to_string(store.join("alpha/SKILL.md"))
            .unwrap()
            .contains("Old Store"));

        // Replace overwrites destination with global copy.
        let res_replace = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: global_dir.to_string_lossy().into_owned(),
                existing_store_path: None,
            }],
            None,
            ImportChoice::Replace,
            false,
            &runner,
            &home,
            None,
        )
        .unwrap();
        assert!(res_replace.migrated[0].copied);
        assert!(fs::read_to_string(store.join("alpha/SKILL.md"))
            .unwrap()
            .contains("New Global"));
    }

    #[test]
    fn remove_unmanaged_trashes_selected_copy_without_calling_cli_or_touching_sibling_copy() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        // F1: `~/.agents/skills/foo` and `~/.claude/skills/foo` are independent copies with
        // different content. Removing `~/.agents/skills/foo` must NOT invoke `skills remove`,
        // must move only `~/.agents/skills/foo` to trash, and must leave `~/.claude/skills/foo`
        // intact.
        let shared_foo = home.join(".agents/skills/foo");
        let claude_foo = home.join(".claude/skills/foo");
        write_skill_md(&shared_foo, "foo", "Shared version");
        write_skill_md(&claude_foo, "foo", "Claude independent version");

        let runner = MockGlobalRunner::new(Some(home.clone()));
        let mut trashed: Vec<PathBuf> = Vec::new();
        remove_unmanaged_global_skill_with_home(
            &store,
            &config_path,
            &state_path,
            &runner,
            &resolve_path(&shared_foo).to_string_lossy(),
            &home,
            None,
            |p| {
                trashed.push(p.to_path_buf());
                fs::remove_dir_all(p)?;
                Ok(())
            },
        )
        .unwrap();

        assert!(runner.recorded_calls().is_empty());
        assert_eq!(trashed, vec![shared_foo.clone()]);
        assert!(!shared_foo.exists());
        assert!(claude_foo.join(SKILL_FILE_NAME).is_file());
        assert!(fs::read_to_string(claude_foo.join(SKILL_FILE_NAME))
            .unwrap()
            .contains("Claude independent version"));

        // Manual real directory in cursor -> moved to trash (never calling CLI).
        let manual_skill = home.join(".cursor/skills/manual-cursor");
        write_skill_md(&manual_skill, "manual-cursor", "Manual");
        let runner2 = MockGlobalRunner::new(Some(home.clone()));
        let mut trashed2: Vec<PathBuf> = Vec::new();
        remove_unmanaged_global_skill_with_home(
            &store,
            &config_path,
            &state_path,
            &runner2,
            &resolve_path(&manual_skill).to_string_lossy(),
            &home,
            None,
            |p| {
                trashed2.push(p.to_path_buf());
                fs::remove_dir_all(p)?;
                Ok(())
            },
        )
        .unwrap();

        assert!(runner2.recorded_calls().is_empty());
        assert_eq!(trashed2, vec![manual_skill.clone()]);
        assert!(!manual_skill.exists());
    }

    #[cfg(unix)]
    #[test]
    fn remove_unmanaged_external_symlink_only_unlinks_and_keeps_target() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        // External symlink in claude-code -> ONLY unlinks symlink, target untouched, trash NOT called.
        let external_target = tmp.path().join("my-plugin-repo/ext-skill");
        write_skill_md(&external_target, "ext-skill", "External");
        let ext_link = home.join(".claude/skills/ext-skill");
        symlink_dir(&external_target, &ext_link);

        let runner = MockGlobalRunner::new(Some(home.clone()));
        let mut trashed: Vec<PathBuf> = Vec::new();
        remove_unmanaged_global_skill_with_home(
            &store,
            &config_path,
            &state_path,
            &runner,
            &resolve_path(&external_target).to_string_lossy(),
            &home,
            None,
            |p| {
                trashed.push(p.to_path_buf());
                Ok(())
            },
        )
        .unwrap();

        assert!(runner.recorded_calls().is_empty());
        assert!(trashed.is_empty());
        assert!(ext_link.symlink_metadata().is_err());
        assert!(external_target.join(SKILL_FILE_NAME).is_file());
    }

    #[test]
    fn remove_rejects_managed_skills_and_arbitrary_external_paths() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        write_skill_md(&store.join("managed-skill"), "managed-skill", "Managed");
        save_slates_config(
            &config_path,
            &SlatesConfig {
                slates: vec![],
                global: GlobalSlate {
                    skills: vec!["managed-skill".to_string()],
                },
            },
        )
        .unwrap();

        // Also put `synced-only` in sync-state.json synced_skills.
        let mut sync_state = SyncStateFile::default();
        let mut gb = GlobalBinding::default();
        gb.synced_skills.insert(
            "synced-only".to_string(),
            SyncedSkillRecord {
                store_path: "synced-only".to_string(),
                declared_name: "synced-only".to_string(),
                content_hash: "hash".to_string(),
                agents: vec!["claude-code".to_string()],
            },
        );
        sync_state.global = Some(gb);
        save_sync_state(&state_path, &sync_state).unwrap();

        let managed_global_dir = home.join(".agents/skills/managed-skill");
        write_skill_md(&managed_global_dir, "managed-skill", "Managed");

        let synced_only_dir = home.join(".agents/skills/synced-only");
        write_skill_md(&synced_only_dir, "synced-only", "Synced Only");

        let arbitrary_dir = tmp.path().join("important-user-folder");
        fs::create_dir_all(&arbitrary_dir).unwrap();

        let runner = MockGlobalRunner::new(Some(home.clone()));

        // Managed by global.skills -> Conflict
        let err = remove_unmanaged_global_skill_with_home(
            &store,
            &config_path,
            &state_path,
            &runner,
            &resolve_path(&managed_global_dir).to_string_lossy(),
            &home,
            None,
            |_| panic!("trash must not be called for managed skill"),
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Conflict(_)));
        assert!(managed_global_dir.join(SKILL_FILE_NAME).is_file());

        // Managed by synced_skills -> Conflict
        let err = remove_unmanaged_global_skill_with_home(
            &store,
            &config_path,
            &state_path,
            &runner,
            &resolve_path(&synced_only_dir).to_string_lossy(),
            &home,
            None,
            |_| panic!("trash must not be called for synced skill"),
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Conflict(_)));
        assert!(synced_only_dir.join(SKILL_FILE_NAME).is_file());

        // Arbitrary path outside global dirs -> NotFound
        let err = remove_unmanaged_global_skill_with_home(
            &store,
            &config_path,
            &state_path,
            &runner,
            &resolve_path(&arbitrary_dir).to_string_lossy(),
            &home,
            None,
            |_| panic!("trash must not be called for arbitrary path"),
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::NotFound(_)));
        assert!(arbitrary_dir.is_dir());
    }

    #[test]
    fn migrate_with_existing_store_path_replace_overwrites_in_place_and_rejects_group_or_git() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        write_skill_md(&store.join("team/code-review"), "code-review", "Old Store");
        fs::create_dir_all(store.join(".git")).unwrap();

        let global_dir = home.join(".agents/skills/code-review");
        write_skill_md(&global_dir, "code-review", "New Global");

        let runner = MockGlobalRunner::new(Some(home.clone()));

        // Reject group directory as existing_store_path.
        let err = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: global_dir.to_string_lossy().into_owned(),
                existing_store_path: Some("team".to_string()),
            }],
            None,
            ImportChoice::Replace,
            true,
            &runner,
            &home,
            None,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Validation(_)));

        // Reject `.git` as existing_store_path.
        let err = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: global_dir.to_string_lossy().into_owned(),
                existing_store_path: Some(".git".to_string()),
            }],
            None,
            ImportChoice::Replace,
            true,
            &runner,
            &home,
            None,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::InvalidPath(_)));

        // Replace with valid existing_store_path overwrites `team/code-review` in place without creating a root copy.
        let res = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: global_dir.to_string_lossy().into_owned(),
                existing_store_path: Some("team/code-review".to_string()),
            }],
            None,
            ImportChoice::Replace,
            true,
            &runner,
            &home,
            None,
        )
        .unwrap();

        assert_eq!(res.migrated.len(), 1);
        assert_eq!(res.migrated[0].store_path, "team/code-review");
        assert!(res.migrated[0].copied);
        assert!(res.migrated[0].added_to_global);
        assert_eq!(res.sync_succeeded, 1);

        let store_md = fs::read_to_string(store.join("team/code-review/SKILL.md")).unwrap();
        assert!(store_md.contains("New Global"));
        assert!(!store.join("code-review").exists());
        assert_eq!(
            load_global_slate(&config_path).unwrap().skills,
            vec!["team/code-review"]
        );
    }

    #[test]
    fn migrate_rejects_duplicate_batch_targets_and_declared_name_conflicts() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        // Existing skill in Global with declared_name `shared-name`.
        write_skill_md(&store.join("existing/one"), "shared-name", "Existing");
        save_slates_config(
            &config_path,
            &SlatesConfig {
                slates: vec![],
                global: GlobalSlate {
                    skills: vec!["existing/one".to_string()],
                },
            },
        )
        .unwrap();

        let src_a = home.join(".agents/skills/skill-a");
        let src_b = home.join(".cursor/skills/skill-b");
        write_skill_md(&src_a, "dup-name", "A");
        write_skill_md(&src_b, "DUP-NAME", "B");

        let runner = MockGlobalRunner::new(Some(home.clone()));

        // 1. Batch-internal duplicate `existing_store_path` target (ReuseExisting) -> Conflict.
        let err = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[
                MigrateGlobalSkillItem {
                    source_path: src_a.to_string_lossy().into_owned(),
                    existing_store_path: Some("existing/one".to_string()),
                },
                MigrateGlobalSkillItem {
                    source_path: src_b.to_string_lossy().into_owned(),
                    existing_store_path: Some("EXISTING/ONE".to_string()),
                },
            ],
            None,
            ImportChoice::Skip,
            true,
            &runner,
            &home,
            None,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Conflict(_)));

        // 2. Batch-internal duplicate `declared_name` -> Conflict, no files copied, slates.json unchanged.
        let err = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[
                MigrateGlobalSkillItem {
                    source_path: src_a.to_string_lossy().into_owned(),
                    existing_store_path: None,
                },
                MigrateGlobalSkillItem {
                    source_path: src_b.to_string_lossy().into_owned(),
                    existing_store_path: None,
                },
            ],
            None,
            ImportChoice::Skip,
            true,
            &runner,
            &home,
            None,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Conflict(_)));
        assert!(!store.join("skill-a").exists());
        assert!(!store.join("skill-b").exists());
        assert_eq!(
            load_global_slate(&config_path).unwrap().skills,
            vec!["existing/one"]
        );

        // 3. Conflict with existing `global.skills` declared_name -> Conflict, no files copied or config modified.
        let src_conflict = home.join(".agents/skills/other-folder");
        write_skill_md(&src_conflict, "SHARED-NAME", "Conflicts with existing/one");
        let err = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: src_conflict.to_string_lossy().into_owned(),
                existing_store_path: None,
            }],
            None,
            ImportChoice::Skip,
            true,
            &runner,
            &home,
            None,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Conflict(_)));
        assert!(!store.join("other-folder").exists());
        assert_eq!(
            load_global_slate(&config_path).unwrap().skills,
            vec!["existing/one"]
        );
        assert!(runner.recorded_calls().is_empty());
    }

    #[test]
    fn migrate_rejects_unreadable_skill_for_global_but_allows_store_only_import() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        // Unreadable skill: missing YAML frontmatter `name`.
        let unreadable_src = home.join(".agents/skills/broken-skill");
        fs::create_dir_all(&unreadable_src).unwrap();
        fs::write(unreadable_src.join(SKILL_FILE_NAME), "# No frontmatter\n").unwrap();

        let runner = MockGlobalRunner::new(Some(home.clone()));

        // add_to_global == true -> rejected with Validation, nothing copied or written to slates.json.
        let err = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: unreadable_src.to_string_lossy().into_owned(),
                existing_store_path: None,
            }],
            None,
            ImportChoice::Skip,
            true,
            &runner,
            &home,
            None,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Validation(_)));
        assert!(!store.join("broken-skill").exists());
        assert!(!config_path.exists());
        assert!(runner.recorded_calls().is_empty());

        // add_to_global == false -> allowed to import into Store so user can fix SKILL.md.
        let res = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: unreadable_src.to_string_lossy().into_owned(),
                existing_store_path: None,
            }],
            None,
            ImportChoice::Skip,
            false,
            &runner,
            &home,
            None,
        )
        .unwrap();
        assert_eq!(res.migrated.len(), 1);
        assert!(res.migrated[0].copied);
        assert!(!res.migrated[0].added_to_global);
        assert!(store.join("broken-skill/SKILL.md").is_file());
        assert!(!config_path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn migrate_rejects_symlinked_skill_md_when_adding_to_global() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        let external_md = tmp.path().join("external-SKILL.md");
        fs::write(
            &external_md,
            "---\nname: linked-md\ndescription: External\n---\n# Body\n",
        )
        .unwrap();

        let src = home.join(".agents/skills/linked-md");
        fs::create_dir_all(&src).unwrap();
        std::os::unix::fs::symlink(&external_md, src.join(SKILL_FILE_NAME)).unwrap();

        let runner = MockGlobalRunner::new(Some(home.clone()));
        let err = migrate_global_skills_with_home(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: src.to_string_lossy().into_owned(),
                existing_store_path: None,
            }],
            None,
            ImportChoice::Skip,
            true,
            &runner,
            &home,
            None,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Validation(_)));
        assert!(!store.join("linked-md").exists());
        assert!(!config_path.exists());
        assert!(runner.recorded_calls().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn remove_unmanaged_shared_external_symlink_skips_cli_and_only_unlinks() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        let external_target = tmp.path().join("external-repo/ext-shared");
        write_skill_md(&external_target, "ext-shared", "External Shared");
        let shared_link = home.join(".agents/skills/ext-shared");
        let claude_link = home.join(".claude/skills/ext-shared");
        symlink_dir(&external_target, &shared_link);
        symlink_dir(&external_target, &claude_link);

        let runner = MockGlobalRunner::new(Some(home.clone()));
        let mut trashed: Vec<PathBuf> = Vec::new();
        remove_unmanaged_global_skill_with_home(
            &store,
            &config_path,
            &state_path,
            &runner,
            &resolve_path(&external_target).to_string_lossy(),
            &home,
            None,
            |p| {
                trashed.push(p.to_path_buf());
                Ok(())
            },
        )
        .unwrap();

        // Must NOT invoke `skills remove -g -y` and must NOT trash or delete the external target.
        assert!(runner.recorded_calls().is_empty());
        assert!(trashed.is_empty());
        assert!(shared_link.symlink_metadata().is_err());
        assert!(claude_link.symlink_metadata().is_err());
        assert!(external_target.join(SKILL_FILE_NAME).is_file());
    }

    #[test]
    fn scan_does_not_confuse_folder_name_when_declared_names_differ() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        // 1. Store has `acme/v2` declaring `acme-reviewer`, listed in `global.skills`.
        write_skill_md(&store.join("acme/v2"), "acme-reviewer", "Acme");
        // 2. Store has `team/helper` declaring `team-lint`, NOT in `global.skills`.
        write_skill_md(&store.join("team/helper"), "team-lint", "Team Lint");
        // 3. Store has `broken/no-name` with unreadable SKILL.md (declared_name == None).
        fs::create_dir_all(store.join("broken/no-name")).unwrap();
        fs::write(store.join("broken/no-name/SKILL.md"), "# No frontmatter\n").unwrap();

        save_slates_config(
            &config_path,
            &SlatesConfig {
                slates: vec![],
                global: GlobalSlate {
                    skills: vec!["acme/v2".to_string(), "missing/ghost".to_string()],
                },
            },
        )
        .unwrap();

        // Managed by `acme/v2`'s declared_name -> must be excluded.
        write_skill_md(
            &home.join(".agents/skills/acme-reviewer"),
            "acme-reviewer",
            "Managed Acme",
        );
        // Managed by fallback directory name of missing entry `missing/ghost` -> must be excluded.
        write_skill_md(&home.join(".agents/skills/ghost"), "ghost", "Ghost");

        // Local `~/.claude/skills/v2` declaring `personal-v2` shares folder name `v2` with `acme/v2`,
        // but must NOT be hidden as managed.
        write_skill_md(
            &home.join(".claude/skills/v2"),
            "personal-v2",
            "Personal V2",
        );

        // Local `~/.claude/skills/helper` declaring `personal-helper` shares folder name `helper`
        // with `team/helper` (`team-lint`), so existing_store_path must be None.
        write_skill_md(
            &home.join(".claude/skills/helper"),
            "personal-helper",
            "Personal Helper",
        );

        // Unreadable local `~/.cursor/skills/helper` (declared_name == None) -> may match `team/helper` by dir name.
        fs::create_dir_all(home.join(".cursor/skills/helper")).unwrap();
        fs::write(
            home.join(".cursor/skills/helper/SKILL.md"),
            "# Unreadable\n",
        )
        .unwrap();

        // Readable local `~/.windsurf/skills/no-name` declaring `my-no-name` -> Store's `broken/no-name`
        // has declared_name == None, so matching by directory_name is allowed.
        write_skill_md(
            &home.join(".codeium/windsurf/skills/no-name"),
            "my-no-name",
            "My No Name",
        );

        let found =
            scan_unmanaged_global_skills_with_home(&store, &config_path, &state_path, &home, None)
                .unwrap();

        let by_name: HashMap<&str, &UnmanagedGlobalSkill> =
            found.iter().map(|s| (s.name.as_str(), s)).collect();

        assert!(!by_name.contains_key("acme-reviewer"));
        assert!(!by_name.contains_key("ghost"));
        assert_eq!(found.len(), 4);

        assert_eq!(by_name["personal-v2"].existing_store_path, None);
        assert_eq!(by_name["personal-helper"].existing_store_path, None);
        assert_eq!(
            by_name["helper"].existing_store_path.as_deref(),
            Some("team/helper")
        );
        assert_eq!(
            by_name["my-no-name"].existing_store_path.as_deref(),
            Some("broken/no-name")
        );
    }

    #[test]
    fn scans_nested_global_skills_without_marking_container_unreadable() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");
        fs::create_dir_all(&store).unwrap();

        // Nested grouped skills inside `~/.claude/skills/my-pack/`
        write_skill_md(
            &home.join(".claude/skills/my-pack/skill-a"),
            "skill-a",
            "Nested A",
        );
        write_skill_md(
            &home.join(".claude/skills/my-pack/sub/skill-b"),
            "skill-b",
            "Deep Nested B",
        );
        // Truly broken top-level directory with no SKILL.md and no nested skills
        fs::create_dir_all(home.join(".claude/skills/empty-broken")).unwrap();

        let found =
            scan_unmanaged_global_skills_with_home(&store, &config_path, &state_path, &home, None)
                .unwrap();

        let names: Vec<&str> = found.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["empty-broken", "skill-a", "skill-b"]);

        let by_name: HashMap<&str, &UnmanagedGlobalSkill> =
            found.iter().map(|s| (s.name.as_str(), s)).collect();
        assert!(by_name["empty-broken"].is_unreadable);
        assert!(!by_name["skill-a"].is_unreadable);
        assert!(!by_name["skill-b"].is_unreadable);
        assert_eq!(by_name["skill-a"].locations[0].agent, "claude-code");
        assert_eq!(by_name["skill-b"].locations[0].agent, "claude-code");
    }

    #[test]
    fn f3_scan_exposes_differs_from_store_and_migrate_trashes_modified_local_before_adopt() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        // Store has two skills: `same-skill` (identical to global) and `diff-skill` (different from global).
        write_skill_md(&store.join("same-skill"), "same-skill", "Identical");
        write_skill_md(
            &store.join("team/diff-skill"),
            "diff-skill",
            "Store version",
        );

        let global_same = home.join(".claude/skills/same-skill");
        let global_diff = home.join(".claude/skills/diff-skill");
        let global_new = home.join(".claude/skills/brand-new");
        write_skill_md(&global_same, "same-skill", "Identical");
        write_skill_md(&global_diff, "diff-skill", "User modified local version");
        write_skill_md(&global_new, "brand-new", "Brand new");

        let found =
            scan_unmanaged_global_skills_with_home(&store, &config_path, &state_path, &home, None)
                .unwrap();
        let by_name: HashMap<&str, &UnmanagedGlobalSkill> =
            found.iter().map(|s| (s.name.as_str(), s)).collect();

        assert_eq!(
            by_name["same-skill"].existing_store_path.as_deref(),
            Some("same-skill")
        );
        assert!(!by_name["same-skill"].differs_from_store);

        assert_eq!(
            by_name["diff-skill"].existing_store_path.as_deref(),
            Some("team/diff-skill")
        );
        assert!(by_name["diff-skill"].differs_from_store);

        assert_eq!(by_name["brand-new"].existing_store_path, None);
        assert!(!by_name["brand-new"].differs_from_store);

        // Adopt `team/diff-skill` with `agents_override = ["claude-code", "cursor"]`:
        // 1) updates `sync-state.json` `global.agents`
        // 2) moves modified `~/.claude/skills/diff-skill` to trash BEFORE calling `skills add -g`
        let runner = MockGlobalRunner::new(Some(home.clone()));
        let mut trashed: Vec<PathBuf> = Vec::new();
        let override_agents = vec!["claude-code".to_string(), "cursor".to_string()];
        let res = migrate_global_skills_with_options(
            &store,
            &config_path,
            &state_path,
            &[MigrateGlobalSkillItem {
                source_path: global_diff.to_string_lossy().into_owned(),
                existing_store_path: Some("team/diff-skill".to_string()),
            }],
            None,
            ImportChoice::Skip,
            true,
            Some(&override_agents),
            &runner,
            &home,
            None,
            |p| {
                trashed.push(p.to_path_buf());
                fs::remove_dir_all(p)?;
                Ok(())
            },
        )
        .unwrap();

        assert_eq!(res.sync_succeeded, 1);
        assert_eq!(res.sync_failed, 0);
        assert_eq!(trashed, vec![global_diff.clone()]);

        let calls = runner.recorded_calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(&calls[0][3..], &["-g", "-a", "claude-code", "cursor", "-y"]);

        let state = load_sync_state(&state_path).unwrap();
        assert_eq!(
            state.global.as_ref().unwrap().agents,
            vec!["claude-code", "cursor"]
        );
    }

    #[test]
    fn f4_migrate_rejects_folder_collision_when_declared_names_differ() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let config_path = store.join("slates.json");
        let state_path = tmp.path().join("sync-state.json");

        // Store already has `helper` declaring `store-helper`.
        write_skill_md(&store.join("helper"), "store-helper", "Store Helper");
        // Global has `helper` declaring `personal-helper` (same folder name, different skill!).
        let global_helper = home.join(".claude/skills/helper");
        write_skill_md(&global_helper, "personal-helper", "Personal Helper");

        let runner = MockGlobalRunner::new(Some(home.clone()));

        for choice in [ImportChoice::Skip, ImportChoice::Replace] {
            let err = migrate_global_skills_with_home(
                &store,
                &config_path,
                &state_path,
                &[MigrateGlobalSkillItem {
                    source_path: global_helper.to_string_lossy().into_owned(),
                    existing_store_path: None,
                }],
                None,
                choice,
                true,
                &runner,
                &home,
                None,
            )
            .unwrap_err();
            assert!(
                matches!(err, CoreError::Conflict(_)),
                "expected Conflict for {choice:?}, got {err:?}"
            );
        }

        // Store original skill is completely untouched and no CLI calls were made.
        assert!(fs::read_to_string(store.join("helper/SKILL.md"))
            .unwrap()
            .contains("Store Helper"));
        assert!(runner.recorded_calls().is_empty());
    }

    #[test]
    fn f5_atomic_copy_leaves_no_partial_dir_and_preserves_existing_on_failure() {
        let tmp = TempDir::new().unwrap();
        let store = tmp.path().join("store");
        let src = tmp.path().join("src-skill");
        fs::create_dir_all(&store).unwrap();
        write_skill_md(&src, "my-skill", "New version");

        // 1. Fresh destination: copy writes partial file then fails -> no dest_abs and no temp dirs left.
        let fresh_dest = store.join("fresh-skill");
        let err = atomic_copy_dir_to_store(
            &src,
            &fresh_dest,
            |_src, staging| {
                fs::create_dir_all(staging)?;
                fs::write(staging.join("partial.txt"), "half-written")?;
                Err(CoreError::Io("simulated mid-copy failure".to_string()))
            },
            &mut |_| panic!("nothing to trash"),
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Io(_)));
        assert!(!fresh_dest.exists());
        let leftover: Vec<_> = fs::read_dir(&store).unwrap().collect();
        assert!(
            leftover.is_empty(),
            "expected no leftover temp dirs in store"
        );

        // 2. Replace existing destination: copy fails mid-way -> original destination intact, no temp dirs left.
        let existing_dest = store.join("existing-skill");
        write_skill_md(&existing_dest, "existing-skill", "Original intact");
        let err2 = atomic_copy_dir_to_store(
            &src,
            &existing_dest,
            |_src, staging| {
                fs::create_dir_all(staging)?;
                fs::write(staging.join("partial.txt"), "half-written")?;
                Err(CoreError::Io("simulated replace failure".to_string()))
            },
            &mut |_| panic!("old copy must stay in place"),
        )
        .unwrap_err();
        assert!(matches!(err2, CoreError::Io(_)));
        assert!(fs::read_to_string(existing_dest.join(SKILL_FILE_NAME))
            .unwrap()
            .contains("Original intact"));
        let entries: Vec<String> = fs::read_dir(&store)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["existing-skill"]);
    }

    #[test]
    fn migrate_replace_moves_old_store_copy_to_trash() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let store = home.join(".agents/skills-suites");
        let src = home.join(".claude/skills/alpha");
        write_skill_md(&src, "alpha", "Local version");
        write_skill_md(&store.join("alpha"), "alpha", "Store version");

        let mut trashed = Vec::new();
        migrate_global_skills_with_options(
            &store,
            &store.join("slates.json"),
            &tmp.path().join("sync-state.json"),
            &[MigrateGlobalSkillItem {
                source_path: src.to_string_lossy().into_owned(),
                existing_store_path: Some("alpha".to_string()),
            }],
            None,
            ImportChoice::Replace,
            false,
            None,
            &MockGlobalRunner::new(Some(home.clone())),
            &home,
            None,
            |path| {
                trashed.push(fs::read_to_string(path.join(SKILL_FILE_NAME))?);
                fs::remove_dir_all(path).map_err(CoreError::from)
            },
        )
        .unwrap();

        assert_eq!(trashed.len(), 1);
        assert!(trashed[0].contains("Store version"));
        assert!(fs::read_to_string(store.join("alpha/SKILL.md"))
            .unwrap()
            .contains("Local version"));
        assert!(src.join(SKILL_FILE_NAME).is_file());
    }
}
