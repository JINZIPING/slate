use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::paths::{from_posix_subpath, posix_subpath, resolve_path};

pub const SKILL_FILE_NAME: &str = "SKILL.md";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    /// Absolute filesystem path to the skill directory.
    pub path: String,
    /// Relative POSIX path inside the store (used by `slates.json`).
    pub store_path: String,
    pub directory_name: String,
    pub declared_name: Option<String>,
    pub description: Option<String>,
    pub display_name: String,
    pub is_unreadable: bool,
    pub has_duplicate_name: bool,
}

impl Skill {
    pub fn key(&self) -> Option<String> {
        self.declared_name.as_ref().map(|n| n.to_lowercase())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupedSkill {
    pub skill: Skill,
    /// Extra folders between the top-level group and the skill directory, if nested deeper.
    pub remainder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreGroup {
    /// `None` represents skills placed directly at the root of the store.
    pub name: Option<String>,
    pub skills: Vec<GroupedSkill>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileNode {
    /// Relative POSIX path inside the skill directory.
    pub rel_path: String,
    pub name: String,
    pub is_dir: bool,
    pub children: Option<Vec<FileNode>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreSnapshot {
    pub store_dir: String,
    pub exists: bool,
    pub skills: Vec<Skill>,
    pub groups: Vec<StoreGroup>,
}

pub fn usable_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        return None;
    }
    Some(name.to_string())
}

pub fn usable_folder_name(raw: &str) -> Option<String> {
    usable_name(raw).filter(|name| !name.starts_with('.'))
}

/// Splits YAML front matter between leading `---` lines from the Markdown body.
pub fn split_front_matter(text: &str) -> Option<(String, String)> {
    let content = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let lines: Vec<&str> = content.split('\n').collect();
    let first = lines.first()?.trim();
    if first != "---" {
        return None;
    }
    let end = (1..lines.len()).find(|&idx| {
        let trimmed = lines[idx].trim();
        trimmed == "---" || trimmed == "..."
    })?;
    let yaml = lines[1..end]
        .iter()
        .map(|l| l.trim_end_matches('\r'))
        .collect::<Vec<_>>()
        .join("\n");
    let body = lines[(end + 1)..]
        .iter()
        .map(|l| l.trim_end_matches('\r'))
        .collect::<Vec<_>>()
        .join("\n");
    Some((yaml, body))
}

#[derive(Debug, Deserialize)]
struct FrontMatter {
    name: Option<String>,
    description: Option<String>,
}

pub fn read_skill(dir: &Path, store_root: &Path) -> Skill {
    let skill_md = dir.join(SKILL_FILE_NAME);
    let (declared_name, description) = fs::read_to_string(&skill_md)
        .ok()
        .and_then(|text| split_front_matter(&text))
        .and_then(|(yaml, _)| serde_yaml::from_str::<FrontMatter>(&yaml).ok())
        .map(|fm| {
            let name = fm.name.as_deref().and_then(usable_name);
            let desc = fm.description.map(|d| d.trim().to_string());
            (name, desc)
        })
        .unwrap_or((None, None));

    let directory_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let display_name = declared_name
        .clone()
        .unwrap_or_else(|| directory_name.clone());
    let is_unreadable = declared_name.is_none();
    let store_path = posix_subpath(dir, store_root).unwrap_or_else(|| directory_name.clone());

    Skill {
        path: dir.to_string_lossy().into_owned(),
        store_path,
        directory_name,
        declared_name,
        description,
        display_name,
        is_unreadable,
        has_duplicate_name: false,
    }
}

pub fn find_skills_under(root: &Path, store_root: &Path) -> Vec<Skill> {
    let mut visited = HashSet::new();
    let mut skills = Vec::new();
    walk_skills(root, store_root, &mut visited, &mut skills);
    mark_duplicates(&mut skills);
    skills
}

fn walk_skills(
    dir: &Path,
    store_root: &Path,
    visited: &mut HashSet<PathBuf>,
    skills: &mut Vec<Skill>,
) {
    let resolved = resolve_path(dir);
    if !visited.insert(resolved) {
        return;
    }
    if dir.join(SKILL_FILE_NAME).is_file() {
        skills.push(read_skill(dir, store_root));
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            let path = entry.path();
            path.is_dir().then_some(path)
        })
        .collect();
    subdirs.sort();
    for subdir in subdirs {
        walk_skills(&subdir, store_root, visited, skills);
    }
}

fn mark_duplicates(skills: &mut [Skill]) {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for skill in skills.iter() {
        if let Some(key) = skill.key() {
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    for skill in skills.iter_mut() {
        if let Some(key) = skill.key() {
            skill.has_duplicate_name = counts.get(&key).copied().unwrap_or(0) > 1;
        }
    }
}

fn list_empty_group_folders(store_root: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(store_root) else {
        return Vec::new();
    };
    let mut folders = Vec::new();
    for entry in entries.filter_map(|e| e.ok()) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() && !path.join(SKILL_FILE_NAME).is_file() {
            folders.push(name);
        }
    }
    folders.sort_by_key(|s| s.to_lowercase());
    folders
}

fn place_of(store_path: &str) -> (Option<String>, Option<String>) {
    let segments: Vec<&str> = store_path.split('/').filter(|s| !s.is_empty()).collect();
    if segments.len() <= 1 {
        return (None, None);
    }
    let folders = &segments[..segments.len() - 1];
    let group = Some(folders[0].to_string());
    let remainder = if folders.len() > 1 {
        Some(folders[1..].join("/"))
    } else {
        None
    };
    (group, remainder)
}

pub fn scan_store(store_root: &Path) -> StoreSnapshot {
    if !store_root.is_dir() {
        return StoreSnapshot {
            store_dir: store_root.to_string_lossy().into_owned(),
            exists: false,
            skills: Vec::new(),
            groups: Vec::new(),
        };
    }
    let skills = find_skills_under(store_root, store_root);
    let group_folders = list_empty_group_folders(store_root);

    let mut root_skills: Vec<GroupedSkill> = Vec::new();
    let mut by_group: BTreeMap<String, Vec<GroupedSkill>> = BTreeMap::new();
    for folder in group_folders {
        by_group.entry(folder).or_default();
    }
    for skill in &skills {
        let (group, remainder) = place_of(&skill.store_path);
        let entry = GroupedSkill {
            skill: skill.clone(),
            remainder,
        };
        match group {
            None => root_skills.push(entry),
            Some(g) => by_group.entry(g).or_default().push(entry),
        }
    }

    let sort_grouped = |items: &mut Vec<GroupedSkill>| {
        items.sort_by(|a, b| {
            a.skill
                .display_name
                .to_lowercase()
                .cmp(&b.skill.display_name.to_lowercase())
        });
    };

    let mut groups = Vec::new();
    if !root_skills.is_empty() {
        sort_grouped(&mut root_skills);
        groups.push(StoreGroup {
            name: None,
            skills: root_skills,
        });
    }
    let mut named_groups: Vec<(String, Vec<GroupedSkill>)> = by_group.into_iter().collect();
    named_groups.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    for (name, mut members) in named_groups {
        sort_grouped(&mut members);
        groups.push(StoreGroup {
            name: Some(name),
            skills: members,
        });
    }

    StoreSnapshot {
        store_dir: store_root.to_string_lossy().into_owned(),
        exists: true,
        skills,
        groups,
    }
}

pub fn file_tree(skill_dir: &Path) -> CoreResult<Vec<FileNode>> {
    if !skill_dir.is_dir() {
        return Err(CoreError::NotFound(format!(
            "Skill directory not found: {}",
            skill_dir.display()
        )));
    }
    let mut visited = HashSet::new();
    visited.insert(resolve_path(skill_dir));
    Ok(walk_file_tree(skill_dir, skill_dir, &mut visited))
}

fn walk_file_tree(dir: &Path, root: &Path, visited: &mut HashSet<PathBuf>) -> Vec<FileNode> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items: Vec<(String, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            Some((name, entry.path()))
        })
        .collect();
    items.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));

    let mut nodes = Vec::new();
    for (name, path) in items {
        let rel_path = posix_subpath(&path, root).unwrap_or_else(|| name.clone());
        if path.is_dir() {
            let children = if visited.insert(resolve_path(&path)) {
                walk_file_tree(&path, root, visited)
            } else {
                Vec::new()
            };
            nodes.push(FileNode {
                rel_path,
                name,
                is_dir: true,
                children: Some(children),
            });
        } else {
            nodes.push(FileNode {
                rel_path,
                name,
                is_dir: false,
                children: None,
            });
        }
    }
    nodes
}

pub fn create_group(store_root: &Path, raw_name: &str) -> CoreResult<String> {
    let name = usable_folder_name(raw_name)
        .ok_or_else(|| CoreError::Validation(format!("\"{raw_name}\" cannot be a group name.")))?;
    fs::create_dir_all(store_root)?;
    let target = store_root.join(&name);
    if target.exists() {
        return Err(CoreError::Conflict(format!(
            "A folder named \"{name}\" already exists."
        )));
    }
    fs::create_dir(&target)?;
    Ok(name)
}

pub fn rename_group(store_root: &Path, old_name: &str, new_raw: &str) -> CoreResult<String> {
    let new_name = usable_folder_name(new_raw)
        .ok_or_else(|| CoreError::Validation(format!("\"{new_raw}\" cannot be a group name.")))?;
    let from = store_root.join(old_name);
    if !from.is_dir() {
        return Err(CoreError::NotFound(format!(
            "Group \"{old_name}\" does not exist."
        )));
    }
    let to = store_root.join(&new_name);
    if old_name.to_lowercase() != new_name.to_lowercase() && to.exists() {
        return Err(CoreError::Conflict(format!(
            "A folder named \"{new_name}\" already exists."
        )));
    }
    fs::rename(&from, &to)?;
    Ok(new_name)
}

pub fn move_skill(
    store_root: &Path,
    skill_store_path: &str,
    target_group: Option<&str>,
) -> CoreResult<String> {
    let from = from_posix_subpath(store_root, skill_store_path);
    if !from.is_dir() {
        return Err(CoreError::NotFound(format!(
            "Skill \"{skill_store_path}\" does not exist."
        )));
    }
    let dir_name = from
        .file_name()
        .ok_or_else(|| CoreError::InvalidPath(skill_store_path.to_string()))?
        .to_string_lossy()
        .into_owned();

    let dest_parent = match target_group {
        Some(group) => {
            let valid = usable_folder_name(group).ok_or_else(|| {
                CoreError::Validation(format!("\"{group}\" cannot be a group name."))
            })?;
            let folder = store_root.join(valid);
            fs::create_dir_all(&folder)?;
            folder
        }
        None => store_root.to_path_buf(),
    };
    let to = dest_parent.join(&dir_name);
    if to.exists() {
        return Err(CoreError::Conflict(format!(
            "\"{}\" already exists at destination.",
            to.display()
        )));
    }
    fs::rename(&from, &to)?;
    posix_subpath(&to, store_root)
        .ok_or_else(|| CoreError::InvalidPath(to.to_string_lossy().into_owned()))
}

pub fn trash_store_entry(store_root: &Path, entry_store_path: &str) -> CoreResult<()> {
    let target = from_posix_subpath(store_root, entry_store_path);
    if !target.exists() {
        return Err(CoreError::NotFound(format!(
            "\"{entry_store_path}\" does not exist."
        )));
    }
    let resolved_root = resolve_path(store_root);
    let resolved_target = resolve_path(&target);
    if resolved_target == resolved_root || !resolved_target.starts_with(&resolved_root) {
        return Err(CoreError::InvalidPath(
            "Refusing to trash path outside the store.".to_string(),
        ));
    }
    trash::delete(&target).map_err(|e| CoreError::Io(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write_skill(root: &Path, rel: &str, name: &str, desc: &str) {
        let dir = from_posix_subpath(root, rel);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(SKILL_FILE_NAME),
            format!("---\nname: {name}\ndescription: {desc}\n---\n# {name}\nHello\n"),
        )
        .unwrap();
    }

    #[test]
    fn scans_root_and_grouped_skills_and_marks_duplicates() {
        let tmp = TempDir::new().unwrap();
        write_skill(tmp.path(), "code-review", "code-review", "Review code");
        write_skill(tmp.path(), "db/postgres", "postgres-schema", "PG helper");
        write_skill(tmp.path(), "alt/postgres", "postgres-schema", "Alt PG");
        fs::create_dir_all(tmp.path().join("empty-group")).unwrap();
        fs::create_dir_all(tmp.path().join(".git")).unwrap();

        let snap = scan_store(tmp.path());
        assert!(snap.exists);
        assert_eq!(snap.skills.len(), 3);
        let dups: Vec<_> = snap
            .skills
            .iter()
            .filter(|s| s.has_duplicate_name)
            .collect();
        assert_eq!(dups.len(), 2);
        // Root group first, then alt, db, empty-group
        let group_names: Vec<Option<&str>> =
            snap.groups.iter().map(|g| g.name.as_deref()).collect();
        assert_eq!(
            group_names,
            vec![None, Some("alt"), Some("db"), Some("empty-group")]
        );
    }

    #[test]
    fn handles_utf8_bom_and_crlf_frontmatter() {
        let text = "\u{FEFF}---\r\nname: my-skill\r\ndescription: test\r\n---\r\nBody";
        let (yaml, body) = split_front_matter(text).unwrap();
        assert!(yaml.contains("name: my-skill"));
        assert_eq!(body, "Body");
    }

    #[test]
    fn create_rename_and_move_skill() {
        let tmp = TempDir::new().unwrap();
        write_skill(tmp.path(), "review", "review", "desc");
        create_group(tmp.path(), "backend").unwrap();
        let moved = move_skill(tmp.path(), "review", Some("backend")).unwrap();
        assert_eq!(moved, "backend/review");
        rename_group(tmp.path(), "backend", "server").unwrap();
        assert!(tmp.path().join("server/review/SKILL.md").is_file());
    }
}
