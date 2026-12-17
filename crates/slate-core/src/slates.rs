use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::paths::posix_is_same_or_inside;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

fn unique_temp_path(target: &Path) -> PathBuf {
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "slates.json".to_string());
    let tmp_name = format!(".{file_name}.{pid}.{seq}.tmp");
    match target.parent() {
        Some(parent) => parent.join(tmp_name),
        None => PathBuf::from(tmp_name),
    }
}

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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalSlate {
    #[serde(default)]
    pub skills: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlatesConfig {
    pub slates: Vec<Slate>,
    pub global: GlobalSlate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "data", rename_all = "camelCase")]
pub enum ConfigState {
    Missing,
    Loaded(Vec<Slate>),
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "data", rename_all = "camelCase")]
pub enum SlatesConfigState {
    Missing,
    Loaded(SlatesConfig),
    Invalid(String),
}

#[derive(Debug, Serialize, Deserialize)]
struct SlatesFile {
    slates: Vec<Slate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    global: Option<GlobalSlate>,
}

pub fn load_slates_config(config_path: &Path) -> SlatesConfigState {
    if !config_path.exists() {
        return SlatesConfigState::Missing;
    }
    let raw = match fs::read_to_string(config_path) {
        Ok(s) => s,
        Err(err) => {
            return SlatesConfigState::Invalid(format!(
                "{} cannot be read: {err}",
                config_path.display()
            ));
        }
    };
    let parsed: SlatesFile = match serde_json::from_str(&raw) {
        Ok(f) => f,
        Err(err) => {
            return SlatesConfigState::Invalid(format!(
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
        return SlatesConfigState::Invalid(format!(
            "{} has more than one slate named {}.",
            config_path.display(),
            duplicates.join(", ")
        ));
    }
    SlatesConfigState::Loaded(SlatesConfig {
        slates: parsed.slates,
        global: parsed.global.unwrap_or_default(),
    })
}

pub fn load_slates(config_path: &Path) -> ConfigState {
    match load_slates_config(config_path) {
        SlatesConfigState::Missing => ConfigState::Missing,
        SlatesConfigState::Loaded(config) => ConfigState::Loaded(config.slates),
        SlatesConfigState::Invalid(msg) => ConfigState::Invalid(msg),
    }
}

pub fn load_global_slate(config_path: &Path) -> CoreResult<GlobalSlate> {
    match load_slates_config(config_path) {
        SlatesConfigState::Missing => Ok(GlobalSlate::default()),
        SlatesConfigState::Loaded(config) => Ok(config.global),
        SlatesConfigState::Invalid(msg) => Err(CoreError::Config(msg)),
    }
}

pub fn save_slates_config(config_path: &Path, config: &SlatesConfig) -> CoreResult<()> {
    if let Some(parent) = config_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let payload = SlatesFile {
        slates: config.slates.clone(),
        global: (!config.global.skills.is_empty()).then(|| config.global.clone()),
    };
    let json =
        serde_json::to_string_pretty(&payload).map_err(|e| CoreError::Config(e.to_string()))?;
    let tmp = unique_temp_path(config_path);
    if let Err(err) = fs::write(&tmp, format!("{json}\n")) {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    if let Err(err) = fs::rename(&tmp, config_path) {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

/// Saves named slates while preserving any existing `global` section in `config_path`.
pub fn save_slates(config_path: &Path, slates: &[Slate]) -> CoreResult<()> {
    let existing_global = match load_slates_config(config_path) {
        SlatesConfigState::Missing => GlobalSlate::default(),
        SlatesConfigState::Loaded(config) => config.global,
        SlatesConfigState::Invalid(msg) => return Err(CoreError::Config(msg)),
    };
    save_slates_config(
        config_path,
        &SlatesConfig {
            slates: slates.to_vec(),
            global: existing_global,
        },
    )
}

/// Saves the `global` slate while preserving any existing named `slates` in `config_path`.
pub fn save_global_slate(config_path: &Path, global: &GlobalSlate) -> CoreResult<()> {
    let existing_slates = match load_slates_config(config_path) {
        SlatesConfigState::Missing => Vec::new(),
        SlatesConfigState::Loaded(config) => config.slates,
        SlatesConfigState::Invalid(msg) => return Err(CoreError::Config(msg)),
    };
    save_slates_config(
        config_path,
        &SlatesConfig {
            slates: existing_slates,
            global: global.clone(),
        },
    )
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

/// Rewrites every skill entry at or inside `old_folder` (case-insensitive) to point inside `new_folder`.
fn moving_folder_in_skills(old_folder: &str, new_folder: &str, skills: &[String]) -> Vec<String> {
    skills
        .iter()
        .map(|entry| {
            if posix_is_same_or_inside(entry, old_folder) {
                format!("{new_folder}{}", &entry[old_folder.len()..])
            } else {
                entry.clone()
            }
        })
        .collect()
}

/// Updates every slate entry at or inside `old_folder` (case-insensitive) to point inside `new_folder`.
pub fn moving_folder(old_folder: &str, new_folder: &str, slates: &[Slate]) -> Vec<Slate> {
    slates
        .iter()
        .map(|slate| Slate {
            name: slate.name.clone(),
            skills: moving_folder_in_skills(old_folder, new_folder, &slate.skills),
        })
        .collect()
}

/// Updates every global slate entry at or inside `old_folder` (case-insensitive) to point inside `new_folder`.
pub fn moving_folder_in_global(
    old_folder: &str,
    new_folder: &str,
    global: &GlobalSlate,
) -> GlobalSlate {
    GlobalSlate {
        skills: moving_folder_in_skills(old_folder, new_folder, &global.skills),
    }
}

/// Updates both named slates and the global slate when a store folder or skill moves.
pub fn moving_folder_in_config(
    old_folder: &str,
    new_folder: &str,
    config: &SlatesConfig,
) -> SlatesConfig {
    SlatesConfig {
        slates: moving_folder(old_folder, new_folder, &config.slates),
        global: moving_folder_in_global(old_folder, new_folder, &config.global),
    }
}

fn adding_skill_entries(existing: &[String], entries: &[String]) -> Vec<String> {
    let mut next = existing.to_vec();
    for entry in entries {
        if !next.iter().any(|cur| cur.eq_ignore_ascii_case(entry)) {
            next.push(entry.clone());
        }
    }
    next
}

pub fn adding_skills(slate: &Slate, entries: &[String]) -> Slate {
    Slate {
        name: slate.name.clone(),
        skills: adding_skill_entries(&slate.skills, entries),
    }
}

pub fn removing_skill(slate: &Slate, entry: &str) -> Slate {
    let mut next = slate.clone();
    next.skills.retain(|s| !s.eq_ignore_ascii_case(entry));
    next
}

pub fn adding_global_skills(global: &GlobalSlate, entries: &[String]) -> GlobalSlate {
    GlobalSlate {
        skills: adding_skill_entries(&global.skills, entries),
    }
}

pub fn removing_global_skill(global: &GlobalSlate, entry: &str) -> GlobalSlate {
    let mut next = global.clone();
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
        assert_eq!(load_slates(&cfg), ConfigState::Loaded(slates.clone()));
        assert_eq!(
            load_slates_config(&cfg),
            SlatesConfigState::Loaded(SlatesConfig {
                slates,
                global: GlobalSlate::default(),
            })
        );
        // Legacy format omits empty global field.
        let raw = fs::read_to_string(&cfg).unwrap();
        assert!(!raw.contains("\"global\""));
    }

    #[test]
    fn loads_legacy_slates_json_without_global_field() {
        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("slates.json");
        fs::write(
            &cfg,
            r#"{ "slates": [{ "name": "backend", "skills": ["code-review"] }] }"#,
        )
        .unwrap();

        assert_eq!(
            load_slates_config(&cfg),
            SlatesConfigState::Loaded(SlatesConfig {
                slates: vec![Slate {
                    name: "backend".to_string(),
                    skills: vec!["code-review".to_string()],
                }],
                global: GlobalSlate { skills: vec![] },
            })
        );
        assert_eq!(
            load_global_slate(&cfg).unwrap(),
            GlobalSlate { skills: vec![] }
        );
    }

    #[test]
    fn saving_slates_preserves_global_and_saving_global_preserves_slates() {
        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("slates.json");

        let initial_slates = vec![Slate {
            name: "backend".to_string(),
            skills: vec!["alpha".to_string()],
        }];
        save_slates(&cfg, &initial_slates).unwrap();

        let global = GlobalSlate {
            skills: vec!["code-review".to_string(), "db/postgres".to_string()],
        };
        save_global_slate(&cfg, &global).unwrap();

        // Update named slates via save_slates -> global must remain intact.
        let updated_slates = vec![
            Slate {
                name: "backend".to_string(),
                skills: vec!["alpha".to_string()],
            },
            Slate {
                name: "Global".to_string(),
                skills: vec!["beta".to_string()],
            },
        ];
        save_slates(&cfg, &updated_slates).unwrap();

        assert_eq!(
            load_slates_config(&cfg),
            SlatesConfigState::Loaded(SlatesConfig {
                slates: updated_slates.clone(),
                global: global.clone(),
            })
        );

        // Update global via save_global_slate -> named slates must remain intact.
        let updated_global = removing_global_skill(&global, "CODE-REVIEW");
        save_global_slate(&cfg, &updated_global).unwrap();
        assert_eq!(
            load_slates_config(&cfg),
            SlatesConfigState::Loaded(SlatesConfig {
                slates: updated_slates,
                global: GlobalSlate {
                    skills: vec!["db/postgres".to_string()],
                },
            })
        );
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
    fn moving_folder_in_config_updates_both_slates_and_global() {
        let config = SlatesConfig {
            slates: vec![Slate {
                name: "backend".to_string(),
                skills: vec!["db/postgres".to_string(), "code-review".to_string()],
            }],
            global: GlobalSlate {
                skills: vec![
                    "DB/postgres".to_string(),
                    "db-other/mysql".to_string(),
                    "lint".to_string(),
                ],
            },
        };
        let moved = moving_folder_in_config("db", "database", &config);
        assert_eq!(
            moved.slates[0].skills,
            vec!["database/postgres", "code-review"]
        );
        assert_eq!(
            moved.global.skills,
            vec!["database/postgres", "db-other/mysql", "lint"]
        );
    }

    #[test]
    fn adding_and_removing_global_skills_is_case_insensitive() {
        let g0 = GlobalSlate::default();
        let g1 = adding_global_skills(
            &g0,
            &[
                "code-review".to_string(),
                "Code-Review".to_string(),
                "db/postgres".to_string(),
            ],
        );
        assert_eq!(g1.skills, vec!["code-review", "db/postgres"]);
        let g2 = removing_global_skill(&g1, "DB/POSTGRES");
        assert_eq!(g2.skills, vec!["code-review"]);
    }

    #[test]
    fn save_slates_rejects_corrupt_or_duplicate_config_without_overwriting() {
        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("slates.json");

        // Corrupt JSON must fail with Config error and leave the file untouched.
        let corrupt = "{ not valid json";
        fs::write(&cfg, corrupt).unwrap();
        let err = save_slates(
            &cfg,
            &[Slate {
                name: "backend".to_string(),
                skills: vec![],
            }],
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Config(_)));
        assert_eq!(fs::read_to_string(&cfg).unwrap(), corrupt);

        // Duplicate slate names (which load_slates_config rejects as Invalid) must also not be overwritten.
        let duplicate = r#"{
  "slates": [
    { "name": "Backend", "skills": [] },
    { "name": "backend", "skills": [] }
  ],
  "global": { "skills": ["keep-me"] }
}"#;
        fs::write(&cfg, duplicate).unwrap();
        let err = save_slates(
            &cfg,
            &[Slate {
                name: "other".to_string(),
                skills: vec![],
            }],
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Config(_)));
        assert_eq!(fs::read_to_string(&cfg).unwrap(), duplicate);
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
