use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::paths::posix_is_same_or_inside;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slate {
    pub name: String,
    pub skills: Vec<String>,
}

impl Slate {
    pub fn key(&self) -> String {
        self.name.to_lowercase()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "data", rename_all = "camelCase")]
pub enum ConfigState {
    Missing,
    Loaded(Vec<Slate>),
    Invalid(String),
}

#[derive(Debug, Serialize, Deserialize)]
struct SlatesFile {
    slates: Vec<Slate>,
}

pub fn load_slates(config_path: &Path) -> ConfigState {
    if !config_path.exists() {
        return ConfigState::Missing;
    }
    let raw = match fs::read_to_string(config_path) {
        Ok(s) => s,
        Err(err) => {
            return ConfigState::Invalid(format!(
                "{} cannot be read: {err}",
                config_path.display()
            ));
        }
    };
    let parsed: SlatesFile = match serde_json::from_str(&raw) {
        Ok(f) => f,
        Err(err) => {
            return ConfigState::Invalid(format!(
                "{} is not a valid slate configuration: {err}",
                config_path.display()
            ));
        }
    };
    let mut seen = HashSet::new();
    let mut duplicates = Vec::new();
    for slate in &parsed.slates {
        let key = slate.key();
        if !seen.insert(key) {
            duplicates.push(format!("\"{}\"", slate.name));
        }
    }
    if !duplicates.is_empty() {
        duplicates.sort();
        duplicates.dedup();
        return ConfigState::Invalid(format!(
            "{} has more than one slate named {}.",
            config_path.display(),
            duplicates.join(", ")
        ));
    }
    ConfigState::Loaded(parsed.slates)
}

pub fn save_slates(config_path: &Path, slates: &[Slate]) -> CoreResult<()> {
    if let Some(parent) = config_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let payload = SlatesFile {
        slates: slates.to_vec(),
    };
    let json = serde_json::to_string_pretty(&payload)
        .map_err(|e| CoreError::Config(e.to_string()))?;
    let tmp = config_path.with_extension("json.tmp");
    fs::write(&tmp, format!("{json}\n"))?;
    fs::rename(&tmp, config_path)?;
    Ok(())
}

pub fn validate_slate_name(
    raw: &str,
    slates: &[Slate],
    excluding_index: Option<usize>,
) -> CoreResult<String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(CoreError::Validation(
            "A slate name cannot be empty.".to_string(),
        ));
    }
    let key = name.to_lowercase();
    for (idx, existing) in slates.iter().enumerate() {
        if Some(idx) != excluding_index && existing.key() == key {
            return Err(CoreError::Conflict(format!(
                "A slate named \"{}\" already exists.",
                existing.name
            )));
        }
    }
    Ok(name.to_string())
}

pub fn untitled_name(slates: &[Slate]) -> String {
    let keys: HashSet<String> = slates.iter().map(Slate::key).collect();
    if !keys.contains("untitled") {
        return "Untitled".to_string();
    }
    let mut n = 2;
    while keys.contains(&format!("untitled {n}")) {
        n += 1;
    }
    format!("Untitled {n}")
}

/// Updates every slate entry at or inside `old_folder` (case-insensitive) to point inside `new_folder`.
pub fn moving_folder(old_folder: &str, new_folder: &str, slates: &[Slate]) -> Vec<Slate> {
    slates
        .iter()
        .map(|slate| {
            let skills = slate
                .skills
                .iter()
                .map(|entry| {
                    if posix_is_same_or_inside(entry, old_folder) {
                        format!("{new_folder}{}", &entry[old_folder.len()..])
                    } else {
                        entry.clone()
                    }
                })
                .collect();
            Slate {
                name: slate.name.clone(),
                skills,
            }
        })
        .collect()
}

pub fn adding_skills(slate: &Slate, entries: &[String]) -> Slate {
    let mut next = slate.clone();
    for entry in entries {
        if !next
            .skills
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(entry))
        {
            next.skills.push(entry.clone());
        }
    }
    next
}

pub fn removing_skill(slate: &Slate, entry: &str) -> Slate {
    let mut next = slate.clone();
    next.skills.retain(|s| !s.eq_ignore_ascii_case(entry));
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn round_trips_legacy_slates_json() {
        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("slates.json");
        let slates = vec![Slate {
            name: "backend".to_string(),
            skills: vec!["code-review".to_string(), "db/postgres-schema".to_string()],
        }];
        save_slates(&cfg, &slates).unwrap();
        assert_eq!(load_slates(&cfg), ConfigState::Loaded(slates));
    }

    #[test]
    fn moving_folder_rewrites_matching_entries_only() {
        let slates = vec![Slate {
            name: "backend".to_string(),
            skills: vec![
                "db/postgres".to_string(),
                "db-other/mysql".to_string(),
                "code-review".to_string(),
            ],
        }];
        let moved = moving_folder("db", "database", &slates);
        assert_eq!(
            moved[0].skills,
            vec!["database/postgres", "db-other/mysql", "code-review"]
        );
    }

    #[test]
    fn rejects_duplicate_slate_names_case_insensitively() {
        let slates = vec![Slate {
            name: "Backend".to_string(),
            skills: vec![],
        }];
        assert!(validate_slate_name("backend", &slates, None).is_err());
        assert!(validate_slate_name("backend", &slates, Some(0)).is_ok());
    }
}
