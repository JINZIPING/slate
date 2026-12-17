use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::paths::{
    from_posix_subpath, is_same_or_inside_fs, is_symlink_or_junction, posix_is_same_or_inside,
    resolve_path,
};
use crate::runner::CliRunner;
use crate::store::{
    find_skills_under, scan_store, usable_folder_name, usable_name, SKILL_FILE_NAME,
};

static TEMP_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ImportSourceKind {
    LocalPath {
        path: String,
        #[serde(rename = "skillFilter")]
        skill_filter: Option<String>,
    },
    GitRepo {
        url: String,
        name: String,
        #[serde(rename = "skillFilter")]
        skill_filter: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedImportInput {
    pub source: ImportSourceKind,
    pub original: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportChoice {
    Replace,
    Skip,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportItem {
    pub display_name: String,
    pub declared_name: Option<String>,
    pub source_path: String,
    pub destination_store_path: String,
    pub folder_name: String,
    pub is_conflict: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPlan {
    pub items: Vec<ImportItem>,
    pub left_out: Vec<String>,
    pub conflicts: Vec<String>,
    pub temp_dir: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub imported: Vec<String>,
    pub skipped: Vec<String>,
    pub left_out: Vec<String>,
}

/// RAII guard for temporary clone directories so failed or cancelled imports never leak files.
struct TempDirGuard {
    path: Option<PathBuf>,
}

impl TempDirGuard {
    fn create(prefix: &str) -> CoreResult<Self> {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);

        for _ in 0..32 {
            let seq = TEMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
            let candidate = base.join(format!("{prefix}-{pid}-{nanos}-{seq}"));
            match fs::create_dir(&candidate) {
                Ok(()) => {
                    return Ok(Self {
                        path: Some(candidate),
                    });
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(CoreError::Io(err.to_string())),
            }
        }
        Err(CoreError::Io(
            "Failed to allocate a unique temporary directory.".to_string(),
        ))
    }

    fn path(&self) -> &Path {
        self.path.as_deref().expect("TempDirGuard path present")
    }

    fn into_path(mut self) -> PathBuf {
        self.path.take().expect("TempDirGuard path present")
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.path.take() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Removes a temporary directory previously returned in `ImportPlan.temp_dir`.
pub fn cleanup_temp_dir(path: &Path) {
    let _ = fs::remove_dir_all(path);
}

/// Tokenizes a shell-like command string while respecting single and double quotes.
fn tokenize_command(input: &str) -> CoreResult<Vec<String>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '\'' => {
                in_token = true;
                let mut closed = false;
                for c in chars.by_ref() {
                    if c == '\'' {
                        closed = true;
                        break;
                    }
                    current.push(c);
                }
                if !closed {
                    return Err(CoreError::Validation(
                        "Unterminated single quote in import input.".to_string(),
                    ));
                }
            }
            '"' => {
                in_token = true;
                let mut closed = false;
                while let Some(c) = chars.next() {
                    if c == '"' {
                        closed = true;
                        break;
                    }
                    if c == '\\' {
                        if let Some(&next) = chars.peek() {
                            if matches!(next, '"' | '\\') {
                                current.push(chars.next().unwrap());
                                continue;
                            }
                        }
                    }
                    current.push(c);
                }
                if !closed {
                    return Err(CoreError::Validation(
                        "Unterminated double quote in import input.".to_string(),
                    ));
                }
            }
            c if c.is_whitespace() => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            c => {
                in_token = true;
                current.push(c);
            }
        }
    }
    if in_token {
        tokens.push(current);
    }
    Ok(tokens)
}

fn is_skills_bin(token: &str) -> bool {
    token == "skills" || token.starts_with("skills@")
}

fn looks_like_skills_command(trimmed: &str) -> bool {
    let first = trimmed.split_whitespace().next().unwrap_or("");
    matches!(first, "npx" | "pnpx" | "bunx" | "pnpm") || is_skills_bin(first)
}

fn extract_skills_add_args(tokens: &[String]) -> Option<&[String]> {
    if tokens.is_empty() {
        return None;
    }
    let first = tokens[0].as_str();
    if is_skills_bin(first) && tokens.get(1).map(String::as_str) == Some("add") {
        return Some(&tokens[2..]);
    }
    match first {
        "npx" | "pnpx" | "bunx" => {
            let mut idx = 1;
            while idx < tokens.len() && tokens[idx].starts_with('-') {
                idx += 1;
            }
            if tokens.get(idx).map(|t| is_skills_bin(t)).unwrap_or(false)
                && tokens.get(idx + 1).map(String::as_str) == Some("add")
            {
                Some(&tokens[(idx + 2)..])
            } else {
                None
            }
        }
        "pnpm" if tokens.get(1).map(String::as_str) == Some("dlx") => {
            let mut idx = 2;
            while idx < tokens.len() && tokens[idx].starts_with('-') {
                idx += 1;
            }
            if tokens.get(idx).map(|t| is_skills_bin(t)).unwrap_or(false)
                && tokens.get(idx + 1).map(String::as_str) == Some("add")
            {
                Some(&tokens[(idx + 2)..])
            } else {
                None
            }
        }
        _ => None,
    }
}

fn parse_skills_add_command(args: &[String]) -> CoreResult<(String, Option<String>)> {
    let mut source: Option<String> = None;
    let mut skill_filter: Option<String> = None;
    let mut idx = 0;

    while idx < args.len() {
        let arg = args[idx].as_str();
        if arg == "--skill" || arg == "-s" {
            let value = args
                .get(idx + 1)
                .ok_or_else(|| CoreError::Validation(format!("Missing value after `{arg}`.")))?;
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Err(CoreError::Validation(format!(
                    "Empty skill name after `{arg}`."
                )));
            }
            skill_filter = Some(trimmed.to_string());
            idx += 2;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--skill=") {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Err(CoreError::Validation(
                    "Empty skill name after `--skill=`.".to_string(),
                ));
            }
            skill_filter = Some(trimmed.to_string());
            idx += 1;
            continue;
        }
        // Skip flags that take a separate value (e.g. `-a claude-code`, `--agent cursor`)
        if matches!(arg, "-a" | "--agent" | "-m" | "--mode") {
            idx += 2;
            continue;
        }
        if arg.starts_with('-') {
            idx += 1;
            continue;
        }
        if source.is_none() {
            source = Some(arg.to_string());
        }
        idx += 1;
    }

    let source = source.ok_or_else(|| {
        CoreError::Validation("Missing source in `skills add` command.".to_string())
    })?;
    Ok((source, skill_filter))
}

fn looks_like_windows_drive(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || bytes[2] == b'\\' || bytes[2] == b'/')
}

fn expand_tilde(raw: &str) -> String {
    if raw == "~" {
        if let Some(home) = dirs::home_dir() {
            return home.to_string_lossy().into_owned();
        }
    } else if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest).to_string_lossy().into_owned();
        }
    }
    raw.to_string()
}

fn is_explicit_local_path(s: &str) -> bool {
    s == "~"
        || s.starts_with("~/")
        || s.starts_with("~\\")
        || s.starts_with("./")
        || s.starts_with(".\\")
        || s.starts_with("../")
        || s.starts_with("..\\")
        || s.starts_with('/')
        || looks_like_windows_drive(s)
}

fn strip_matching_quotes(s: &str) -> &str {
    if s.len() >= 2 {
        if (s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')) {
            return &s[1..s.len() - 1];
        }
    }
    s
}

fn parse_git_repo_source(raw: &str) -> CoreResult<(String, String)> {
    let text = raw.trim();
    if text.is_empty() {
        return Err(CoreError::Validation(
            "Git repository source cannot be empty.".to_string(),
        ));
    }
    if text.starts_with('-') || text.chars().any(char::is_whitespace) {
        return Err(CoreError::Validation(format!(
            "Invalid Git repository source: \"{text}\"."
        )));
    }

    let parts: Vec<&str> = text.split('/').collect();
    let is_shorthand =
        parts.len() == 2 && !text.contains(':') && parts.iter().all(|p| !p.is_empty());

    if is_shorthand {
        let owner = usable_name(parts[0])
            .ok_or_else(|| CoreError::Validation(format!("Invalid GitHub owner in \"{text}\".")))?;
        let repo_raw = parts[1];
        let repo_stem = repo_raw.strip_suffix(".git").unwrap_or(repo_raw);
        let name = usable_name(repo_stem).ok_or_else(|| {
            CoreError::Validation(format!("Invalid GitHub repository name in \"{text}\"."))
        })?;
        let url = format!("https://github.com/{owner}/{name}.git");
        return Ok((url, name));
    }

    let has_scheme = text.starts_with("https://")
        || text.starts_with("http://")
        || text.starts_with("ssh://")
        || text.starts_with("git://")
        || text.starts_with("file://");
    let is_scp_ssh = !text.contains("://") && text.contains(':') && text.contains('@');

    if !has_scheme && !is_scp_ssh {
        return Err(CoreError::Validation(format!(
            "Unrecognized import source \"{text}\". Provide a local path, `owner/repo`, Git URL, or `npx skills add ...`."
        )));
    }

    let trimmed_url = text.trim_end_matches('/');
    let last = trimmed_url
        .rsplit(|c| c == '/' || c == ':')
        .next()
        .unwrap_or("");
    let stem = last.strip_suffix(".git").unwrap_or(last);
    let name = usable_name(stem).ok_or_else(|| {
        CoreError::Validation(format!(
            "Could not derive a valid folder name from \"{text}\"."
        ))
    })?;

    Ok((text.to_string(), name))
}

/// Parses user import input: `npx skills add ...`, local paths, `owner/repo`, or Git clone URLs.
pub fn parse_import_input(raw: &str) -> CoreResult<ParsedImportInput> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation(
            "Import source cannot be empty.".to_string(),
        ));
    }

    let (candidate, skill_filter) = if looks_like_skills_command(trimmed) {
        let tokens = tokenize_command(trimmed)?;
        if let Some(add_args) = extract_skills_add_args(&tokens) {
            parse_skills_add_command(add_args)?
        } else {
            (strip_matching_quotes(trimmed).trim().to_string(), None)
        }
    } else {
        (strip_matching_quotes(trimmed).trim().to_string(), None)
    };

    if candidate.is_empty() {
        return Err(CoreError::Validation(
            "Import source cannot be empty.".to_string(),
        ));
    }

    let expanded = expand_tilde(&candidate);
    let looks_like_url = candidate.contains("://");
    if is_explicit_local_path(&candidate) || (!looks_like_url && Path::new(&expanded).exists()) {
        return Ok(ParsedImportInput {
            source: ImportSourceKind::LocalPath {
                path: expanded,
                skill_filter,
            },
            original: trimmed.to_string(),
        });
    }

    let (url, name) = parse_git_repo_source(&candidate)?;
    Ok(ParsedImportInput {
        source: ImportSourceKind::GitRepo {
            url,
            name,
            skill_filter,
        },
        original: trimmed.to_string(),
    })
}

/// Plans importing skills from one or more local directories into `store_root` (or `store_root/<group>`).
pub fn plan_import_from_dirs(
    store_root: &Path,
    sources: &[PathBuf],
    group: Option<&str>,
    skill_filter: Option<&str>,
) -> CoreResult<ImportPlan> {
    if sources.is_empty() {
        return Err(CoreError::Validation(
            "No import sources were provided.".to_string(),
        ));
    }

    let mut problems: Vec<String> = Vec::new();
    for source in sources {
        if !source.exists() {
            return Err(CoreError::NotFound(format!(
                "Import source does not exist: {}",
                source.display()
            )));
        }
        if is_same_or_inside_fs(source, store_root) || is_same_or_inside_fs(store_root, source) {
            problems.push(format!(
                "{} is, lies inside, or contains {}.",
                source.display(),
                store_root.display()
            ));
        }
    }

    let normalized_group = match group {
        Some(g) => {
            if usable_folder_name(g).as_deref() != Some(g) {
                problems.push(format!("\"{g}\" cannot be a group name."));
                None
            } else if store_root.join(g).join(SKILL_FILE_NAME).is_file() {
                problems.push(format!("\"{g}\" is a skill in the store, not a group."));
                None
            } else {
                Some(g)
            }
        }
        None => None,
    };

    if !problems.is_empty() {
        return Err(CoreError::Validation(problems.join("\n")));
    }

    let filter_key = skill_filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut items: Vec<ImportItem> = Vec::new();
    let mut left_out: Vec<String> = Vec::new();

    for source in sources {
        for skill in find_skills_under(source, source) {
            let resolved_skill = resolve_path(Path::new(&skill.path));
            if !is_same_or_inside_fs(&resolved_skill, source)
                || is_same_or_inside_fs(&resolved_skill, store_root)
            {
                continue;
            }
            if !seen.insert(resolved_skill) {
                continue;
            }
            if let Some(ref wanted) = filter_key {
                let dir_match = skill.directory_name.to_lowercase() == *wanted;
                let declared_match = skill
                    .declared_name
                    .as_ref()
                    .map(|n| n.to_lowercase() == *wanted)
                    .unwrap_or(false);
                if !dir_match && !declared_match {
                    continue;
                }
            }
            if skill.is_unreadable {
                left_out.push(skill.path);
                continue;
            }
            if usable_folder_name(&skill.directory_name).is_none() {
                problems.push(format!(
                    "\"{}\" cannot be imported as a skill folder name.",
                    skill.directory_name
                ));
                continue;
            }
            let destination_store_path = match normalized_group {
                Some(g) => format!("{g}/{}", skill.directory_name),
                None => skill.directory_name.clone(),
            };
            items.push(ImportItem {
                display_name: skill.display_name,
                declared_name: skill.declared_name,
                source_path: skill.path,
                destination_store_path,
                folder_name: skill.directory_name,
                is_conflict: false,
            });
        }
    }

    if !problems.is_empty() {
        return Err(CoreError::Validation(problems.join("\n")));
    }

    // Reject duplicate destination folder names (case-insensitive) within the same import batch.
    let mut by_dest: BTreeMap<String, Vec<&ImportItem>> = BTreeMap::new();
    for item in &items {
        by_dest
            .entry(item.destination_store_path.to_lowercase())
            .or_default()
            .push(item);
    }
    let mut dup_problems: Vec<String> = Vec::new();
    for group_items in by_dest.values() {
        if group_items.len() > 1 {
            let srcs = group_items
                .iter()
                .map(|i| i.source_path.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            dup_problems.push(format!(
                "{srcs} would all be copied to {}.",
                group_items[0].destination_store_path
            ));
        }
    }
    if !dup_problems.is_empty() {
        dup_problems.sort();
        return Err(CoreError::Conflict(dup_problems.join("\n")));
    }

    if items.is_empty() {
        return Ok(ImportPlan {
            items,
            left_out,
            conflicts: Vec::new(),
            temp_dir: None,
        });
    }

    // Detect conflicts against existing entries in the store.
    let store_snapshot = scan_store(store_root);
    let mut conflicts: Vec<String> = Vec::new();
    let mut group_conflicts: Vec<String> = Vec::new();

    for item in &mut items {
        let dest_abs = from_posix_subpath(store_root, &item.destination_store_path);
        if dest_abs.symlink_metadata().is_ok() {
            let dest_lower = item.destination_store_path.to_lowercase();
            let holds_nested_skills = store_snapshot.skills.iter().any(|existing| {
                existing.store_path.to_lowercase() != dest_lower
                    && posix_is_same_or_inside(&existing.store_path, &item.destination_store_path)
            });
            if holds_nested_skills {
                group_conflicts.push(format!(
                    "{} is a group of skills; a skill cannot replace it.",
                    item.destination_store_path
                ));
            } else {
                item.is_conflict = true;
                conflicts.push(item.destination_store_path.clone());
            }
        }
    }

    if !group_conflicts.is_empty() {
        return Err(CoreError::Conflict(group_conflicts.join("\n")));
    }

    items.sort_by(|a, b| {
        a.folder_name
            .to_lowercase()
            .cmp(&b.folder_name.to_lowercase())
    });
    conflicts.sort_by_key(|c| c.to_lowercase());

    Ok(ImportPlan {
        items,
        left_out,
        conflicts,
        temp_dir: None,
    })
}

pub(crate) fn validate_destination_store_path(
    store_root: &Path,
    store_path: &str,
) -> CoreResult<PathBuf> {
    if store_path.is_empty() || store_path.starts_with('/') || store_path.starts_with('\\') {
        return Err(CoreError::InvalidPath(format!(
            "Invalid destination store path: \"{store_path}\"."
        )));
    }
    for segment in store_path.split('/') {
        if usable_folder_name(segment).as_deref() != Some(segment) {
            return Err(CoreError::InvalidPath(format!(
                "Invalid destination store path segment \"{segment}\" in \"{store_path}\"."
            )));
        }
    }
    let dest = from_posix_subpath(store_root, store_path);
    let resolved_root = resolve_path(store_root);
    let resolved_dest = resolve_path(&dest);
    if resolved_dest == resolved_root || !resolved_dest.starts_with(&resolved_root) {
        return Err(CoreError::InvalidPath(format!(
            "Destination \"{store_path}\" escapes the store directory."
        )));
    }
    Ok(dest)
}

pub(crate) fn remove_existing_entry(path: &Path) -> CoreResult<()> {
    let meta = path.symlink_metadata()?;
    let ft = meta.file_type();
    if is_symlink_or_junction(path) {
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
    } else if ft.is_dir() {
        fs::remove_dir_all(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub(crate) fn copy_dir_skipping_git(
    src: &Path,
    dst: &Path,
    visited: &mut HashSet<PathBuf>,
) -> CoreResult<()> {
    let resolved_src = resolve_path(src);
    if !visited.insert(resolved_src) {
        return Ok(());
    }
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        let src_path = entry.path();
        if is_symlink_or_junction(&src_path) {
            continue;
        }
        let ft = entry.file_type()?;
        let dst_path = dst.join(&name);
        if ft.is_dir() {
            copy_dir_skipping_git(&src_path, &dst_path, visited)?;
        } else if ft.is_file() {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

/// Executes a previously computed `ImportPlan`, copying skills into `store_root` while skipping `.git`.
pub fn execute_import(
    store_root: &Path,
    plan: &ImportPlan,
    choice: ImportChoice,
) -> CoreResult<ImportResult> {
    fs::create_dir_all(store_root)?;

    let conflict_set: HashSet<&str> = plan.conflicts.iter().map(String::as_str).collect();
    let mut imported: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();

    for item in &plan.items {
        let dest = validate_destination_store_path(store_root, &item.destination_store_path)?;
        let is_planned_conflict =
            item.is_conflict || conflict_set.contains(item.destination_store_path.as_str());
        let exists_on_disk = dest.symlink_metadata().is_ok();

        if is_planned_conflict || exists_on_disk {
            if choice == ImportChoice::Skip {
                skipped.push(item.folder_name.clone());
                continue;
            }
            if exists_on_disk {
                remove_existing_entry(&dest)?;
            }
        }

        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut visited = HashSet::new();
        copy_dir_skipping_git(Path::new(&item.source_path), &dest, &mut visited)?;
        imported.push(item.folder_name.clone());
    }

    Ok(ImportResult {
        imported,
        skipped,
        left_out: plan.left_out.clone(),
    })
}

fn clone_git_repo(url: &str, target_dir: &Path, runner: &dyn CliRunner) -> CoreResult<()> {
    let target_str = target_dir.to_string_lossy().into_owned();
    let output = runner.run(
        "git",
        &["clone", "--depth", "1", "--", url, &target_str],
        None,
        &[("GIT_TERMINAL_PROMPT", "0")],
    )?;
    if !output.success() {
        let msg = output.stderr.trim();
        return Err(CoreError::Command(if msg.is_empty() {
            format!("`git clone` failed with exit code {}.", output.status)
        } else {
            msg.to_string()
        }));
    }
    Ok(())
}

/// Parses `raw_input`, clones if it is a Git repo, and returns an `ImportPlan`.
/// If `plan.temp_dir` is `Some`, the caller is responsible for removing it via `cleanup_temp_dir`.
pub fn plan_import_from_input(
    store_root: &Path,
    raw_input: &str,
    group: Option<&str>,
    runner: &dyn CliRunner,
) -> CoreResult<ImportPlan> {
    let parsed = parse_import_input(raw_input)?;
    match parsed.source {
        ImportSourceKind::LocalPath { path, skill_filter } => plan_import_from_dirs(
            store_root,
            &[PathBuf::from(path)],
            group,
            skill_filter.as_deref(),
        ),
        ImportSourceKind::GitRepo {
            url,
            name,
            skill_filter,
        } => {
            let guard = TempDirGuard::create("slate-import")?;
            let clone_dir = guard.path().join(&name);
            clone_git_repo(&url, &clone_dir, runner)?;
            let mut plan =
                plan_import_from_dirs(store_root, &[clone_dir], group, skill_filter.as_deref())?;
            if !plan.items.is_empty() {
                let temp_root = guard.into_path();
                plan.temp_dir = Some(temp_root.to_string_lossy().into_owned());
            }
            Ok(plan)
        }
    }
}

/// Parses `raw_input`, clones into an RAII temp dir if needed, plans, and always cleans up the temp dir.
/// Returns a preview `ImportPlan` with `temp_dir: None`.
pub fn preview_import_from_input(
    store_root: &Path,
    raw_input: &str,
    group: Option<&str>,
    runner: &dyn CliRunner,
) -> CoreResult<ImportPlan> {
    let parsed = parse_import_input(raw_input)?;
    match parsed.source {
        ImportSourceKind::LocalPath { path, skill_filter } => plan_import_from_dirs(
            store_root,
            &[PathBuf::from(path)],
            group,
            skill_filter.as_deref(),
        ),
        ImportSourceKind::GitRepo {
            url,
            name,
            skill_filter,
        } => {
            let guard = TempDirGuard::create("slate-import")?;
            let clone_dir = guard.path().join(&name);
            clone_git_repo(&url, &clone_dir, runner)?;
            let mut plan =
                plan_import_from_dirs(store_root, &[clone_dir], group, skill_filter.as_deref())?;
            plan.temp_dir = None;
            Ok(plan)
        }
    }
}

/// Parses `raw_input`, clones into an RAII temp dir if needed, plans, executes, and cleans up.
pub fn import_from_input(
    store_root: &Path,
    raw_input: &str,
    group: Option<&str>,
    choice: ImportChoice,
    runner: &dyn CliRunner,
) -> CoreResult<ImportResult> {
    let parsed = parse_import_input(raw_input)?;
    match parsed.source {
        ImportSourceKind::LocalPath { path, skill_filter } => {
            let plan = plan_import_from_dirs(
                store_root,
                &[PathBuf::from(path)],
                group,
                skill_filter.as_deref(),
            )?;
            execute_import(store_root, &plan, choice)
        }
        ImportSourceKind::GitRepo {
            url,
            name,
            skill_filter,
        } => {
            let guard = TempDirGuard::create("slate-import")?;
            let clone_dir = guard.path().join(&name);
            clone_git_repo(&url, &clone_dir, runner)?;
            let plan =
                plan_import_from_dirs(store_root, &[clone_dir], group, skill_filter.as_deref())?;
            execute_import(store_root, &plan, choice)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::CommandOutput;
    use tempfile::TempDir;

    fn write_skill(root: &Path, rel: &str, name: &str, body: &str) {
        let dir = from_posix_subpath(root, rel);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(SKILL_FILE_NAME),
            format!("---\nname: {name}\ndescription: test\n---\n{body}\n"),
        )
        .unwrap();
    }

    #[test]
    fn parse_npx_skills_add_with_skill_filter_and_quotes() {
        let parsed = parse_import_input(
            r#"npx skills add vercel-labs/agent-skills --skill "code-review" -g"#,
        )
        .unwrap();
        assert_eq!(
            parsed.source,
            ImportSourceKind::GitRepo {
                url: "https://github.com/vercel-labs/agent-skills.git".to_string(),
                name: "agent-skills".to_string(),
                skill_filter: Some("code-review".to_string()),
            }
        );

        let parsed_short = parse_import_input("pnpx skills add owner/repo -s my-skill").unwrap();
        assert_eq!(
            parsed_short.source,
            ImportSourceKind::GitRepo {
                url: "https://github.com/owner/repo.git".to_string(),
                name: "repo".to_string(),
                skill_filter: Some("my-skill".to_string()),
            }
        );

        let parsed_eq =
            parse_import_input("skills add owner/repo --skill=postgres-schema").unwrap();
        assert_eq!(
            parsed_eq.source,
            ImportSourceKind::GitRepo {
                url: "https://github.com/owner/repo.git".to_string(),
                name: "repo".to_string(),
                skill_filter: Some("postgres-schema".to_string()),
            }
        );
    }

    #[test]
    fn parse_shorthand_urls_and_local_paths() {
        assert_eq!(
            parse_import_input("alice/my-skills").unwrap().source,
            ImportSourceKind::GitRepo {
                url: "https://github.com/alice/my-skills.git".to_string(),
                name: "my-skills".to_string(),
                skill_filter: None,
            }
        );

        assert_eq!(
            parse_import_input("https://github.com/alice/my-skills.git")
                .unwrap()
                .source,
            ImportSourceKind::GitRepo {
                url: "https://github.com/alice/my-skills.git".to_string(),
                name: "my-skills".to_string(),
                skill_filter: None,
            }
        );

        assert_eq!(
            parse_import_input("git@github.com:alice/my-skills.git")
                .unwrap()
                .source,
            ImportSourceKind::GitRepo {
                url: "git@github.com:alice/my-skills.git".to_string(),
                name: "my-skills".to_string(),
                skill_filter: None,
            }
        );

        assert_eq!(
            parse_import_input("./local-skills").unwrap().source,
            ImportSourceKind::LocalPath {
                path: "./local-skills".to_string(),
                skill_filter: None,
            }
        );

        assert_eq!(
            parse_import_input(r"C:\Users\alice\skills").unwrap().source,
            ImportSourceKind::LocalPath {
                path: r"C:\Users\alice\skills".to_string(),
                skill_filter: None,
            }
        );

        assert_eq!(
            parse_import_input("/Users/O'Brien/my-skills")
                .unwrap()
                .source,
            ImportSourceKind::LocalPath {
                path: "/Users/O'Brien/my-skills".to_string(),
                skill_filter: None,
            }
        );

        assert_eq!(
            parse_import_input("npx skills add ./local-skills --skill code-review")
                .unwrap()
                .source,
            ImportSourceKind::LocalPath {
                path: "./local-skills".to_string(),
                skill_filter: Some("code-review".to_string()),
            }
        );

        assert_eq!(
            parse_import_input("npx skills@1.2.3 add owner/repo --skill foo")
                .unwrap()
                .source,
            ImportSourceKind::GitRepo {
                url: "https://github.com/owner/repo.git".to_string(),
                name: "repo".to_string(),
                skill_filter: Some("foo".to_string()),
            }
        );

        assert!(parse_import_input("").is_err());
        assert!(parse_import_input("not-a-valid-source").is_err());
    }

    #[test]
    fn plan_and_execute_skips_git_and_handles_replace_vs_skip() {
        let store_tmp = TempDir::new().unwrap();
        let src_tmp = TempDir::new().unwrap();

        write_skill(src_tmp.path(), "alpha", "alpha-skill", "v1");
        fs::create_dir_all(src_tmp.path().join("alpha/.git/objects")).unwrap();
        fs::write(
            src_tmp.path().join("alpha/.git/HEAD"),
            "ref: refs/heads/main",
        )
        .unwrap();
        fs::write(src_tmp.path().join("alpha/notes.txt"), "extra").unwrap();

        write_skill(src_tmp.path(), "beta", "beta-skill", "beta-v1");

        // Initial import into store root
        let plan = plan_import_from_dirs(
            store_tmp.path(),
            &[src_tmp.path().to_path_buf()],
            None,
            None,
        )
        .unwrap();
        assert_eq!(plan.items.len(), 2);
        assert!(plan.conflicts.is_empty());

        let res = execute_import(store_tmp.path(), &plan, ImportChoice::Replace).unwrap();
        assert_eq!(res.imported, vec!["alpha", "beta"]);
        assert!(res.skipped.is_empty());
        assert!(store_tmp.path().join("alpha/SKILL.md").is_file());
        assert!(store_tmp.path().join("alpha/notes.txt").is_file());
        assert!(!store_tmp.path().join("alpha/.git").exists());

        // Modify source alpha and re-import with Skip
        write_skill(src_tmp.path(), "alpha", "alpha-skill", "v2");
        let plan2 = plan_import_from_dirs(
            store_tmp.path(),
            &[src_tmp.path().to_path_buf()],
            None,
            Some("alpha-skill"),
        )
        .unwrap();
        assert_eq!(plan2.items.len(), 1);
        assert_eq!(plan2.conflicts, vec!["alpha"]);

        let skipped = execute_import(store_tmp.path(), &plan2, ImportChoice::Skip).unwrap();
        assert!(skipped.imported.is_empty());
        assert_eq!(skipped.skipped, vec!["alpha"]);
        let content_after_skip =
            fs::read_to_string(store_tmp.path().join("alpha/SKILL.md")).unwrap();
        assert!(content_after_skip.contains("v1"));

        // Re-import with Replace
        let replaced = execute_import(store_tmp.path(), &plan2, ImportChoice::Replace).unwrap();
        assert_eq!(replaced.imported, vec!["alpha"]);
        let content_after_replace =
            fs::read_to_string(store_tmp.path().join("alpha/SKILL.md")).unwrap();
        assert!(content_after_replace.contains("v2"));
    }

    #[test]
    fn rejects_group_conflict_and_store_inside_source() {
        let store_tmp = TempDir::new().unwrap();
        let src_tmp = TempDir::new().unwrap();

        // Store already has a group `backend` containing a skill
        write_skill(store_tmp.path(), "backend/api", "api", "body");
        // Source has a skill named `backend`
        write_skill(src_tmp.path(), "backend", "backend", "body");

        let err = plan_import_from_dirs(
            store_tmp.path(),
            &[src_tmp.path().to_path_buf()],
            None,
            None,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Conflict(_)));

        // Reject importing the store itself or a folder inside the store
        let err_self = plan_import_from_dirs(
            store_tmp.path(),
            &[store_tmp.path().to_path_buf()],
            None,
            None,
        )
        .unwrap_err();
        assert!(matches!(err_self, CoreError::Validation(_)));

        let err_inside = plan_import_from_dirs(
            store_tmp.path(),
            &[store_tmp.path().join("backend")],
            None,
            None,
        )
        .unwrap_err();
        assert!(matches!(err_inside, CoreError::Validation(_)));
    }

    struct MockCloneRunner;

    impl CliRunner for MockCloneRunner {
        fn run(
            &self,
            program: &str,
            args: &[&str],
            _cwd: Option<&Path>,
            extra_env: &[(&str, &str)],
        ) -> CoreResult<CommandOutput> {
            assert_eq!(program, "git");
            assert!(extra_env.contains(&("GIT_TERMINAL_PROMPT", "0")));
            let target = Path::new(args.last().unwrap());
            write_skill(target, "skills/reviewer", "code-review", "cloned");
            Ok(CommandOutput {
                status: 0,
                stdout: String::new(),
                stderr: String::new(),
            })
        }
    }

    #[test]
    fn import_from_input_clones_filters_and_cleans_up_temp_dir() {
        let store_tmp = TempDir::new().unwrap();
        let runner = MockCloneRunner;

        let res = import_from_input(
            store_tmp.path(),
            "npx skills add acme/skills --skill code-review",
            Some("imported"),
            ImportChoice::Replace,
            &runner,
        )
        .unwrap();

        assert_eq!(res.imported, vec!["reviewer"]);
        assert!(store_tmp
            .path()
            .join("imported/reviewer/SKILL.md")
            .is_file());

        // preview_import_from_input returns preview with temp_dir: None and detects conflict
        let preview = preview_import_from_input(
            store_tmp.path(),
            "npx skills add acme/skills --skill code-review",
            Some("imported"),
            &runner,
        )
        .unwrap();
        assert_eq!(preview.items.len(), 1);
        assert_eq!(preview.conflicts, vec!["imported/reviewer"]);
        assert!(preview.temp_dir.is_none());

        // plan_import_from_input drops temp dir when filter matches nothing
        let empty_plan = plan_import_from_input(
            store_tmp.path(),
            "npx skills add acme/skills --skill nonexistent",
            None,
            &runner,
        )
        .unwrap();
        assert!(empty_plan.items.is_empty());
        assert!(empty_plan.temp_dir.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn execute_import_skips_symlinks_inside_skill() {
        use std::os::unix::fs::symlink;

        let store_tmp = TempDir::new().unwrap();
        let src_tmp = TempDir::new().unwrap();
        let outside_tmp = TempDir::new().unwrap();

        fs::write(outside_tmp.path().join("secret.txt"), "top-secret").unwrap();
        write_skill(src_tmp.path(), "linked", "linked-skill", "body");
        symlink(
            outside_tmp.path().join("secret.txt"),
            src_tmp.path().join("linked/leak.txt"),
        )
        .unwrap();
        symlink(outside_tmp.path(), src_tmp.path().join("linked/leak-dir")).unwrap();

        let plan = plan_import_from_dirs(
            store_tmp.path(),
            &[src_tmp.path().to_path_buf()],
            None,
            None,
        )
        .unwrap();
        execute_import(store_tmp.path(), &plan, ImportChoice::Replace).unwrap();

        assert!(store_tmp.path().join("linked/SKILL.md").is_file());
        assert!(store_tmp
            .path()
            .join("linked/leak.txt")
            .symlink_metadata()
            .is_err());
        assert!(store_tmp
            .path()
            .join("linked/leak-dir")
            .symlink_metadata()
            .is_err());
    }

    #[cfg(unix)]
    #[test]
    fn plan_import_skips_symlinked_skill_dirs_escaping_source_or_targeting_store() {
        use std::os::unix::fs::symlink;

        let store_tmp = TempDir::new().unwrap();
        let src_tmp = TempDir::new().unwrap();
        let outside_tmp = TempDir::new().unwrap();

        // A real skill inside source
        write_skill(src_tmp.path(), "legit", "legit", "legit body");
        // An external skill outside source
        write_skill(outside_tmp.path(), "external-skill", "external", "secret");
        // An existing skill inside store_root
        write_skill(
            store_tmp.path(),
            "existing-store-skill",
            "existing",
            "keep-me",
        );

        // Symlink inside source pointing outside source
        symlink(
            outside_tmp.path().join("external-skill"),
            src_tmp.path().join("escaped-link"),
        )
        .unwrap();
        // Symlink inside source pointing into store_root
        symlink(
            store_tmp.path().join("existing-store-skill"),
            src_tmp.path().join("store-link"),
        )
        .unwrap();

        let plan = plan_import_from_dirs(
            store_tmp.path(),
            &[src_tmp.path().to_path_buf()],
            None,
            None,
        )
        .unwrap();

        let names: Vec<&str> = plan.items.iter().map(|i| i.folder_name.as_str()).collect();
        assert_eq!(names, vec!["legit"]);
    }
}
