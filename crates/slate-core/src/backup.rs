use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::paths::posix_is_same_or_inside;
use crate::runner::{CliRunner, CommandOutput};
use crate::store::{scan_store, usable_name, SKILL_FILE_NAME};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackupChangeKind {
    Added,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupChange {
    pub kind: BackupChangeKind,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupStatus {
    pub connected: bool,
    pub remote_url: Option<String>,
}

const GIT_ENV: &[(&str, &str)] = &[("GIT_TERMINAL_PROMPT", "0")];

fn run_git_raw(args: &[&str], runner: &dyn CliRunner) -> CoreResult<CommandOutput> {
    runner.run("git", args, None, GIT_ENV)
}

fn run_git(args: &[&str], runner: &dyn CliRunner) -> CoreResult<String> {
    let out = run_git_raw(args, runner)?;
    if !out.success() {
        let msg = out.stderr.trim();
        return Err(CoreError::Command(if msg.is_empty() {
            format!("`git` failed with exit code {}.", out.status)
        } else {
            msg.to_string()
        }));
    }
    Ok(out.stdout)
}

/// Parses an SSH Git remote or GitHub `owner/repo` shorthand into an SSH clone URL.
/// Rejects non-SSH URLs (such as `https://...`).
pub fn parse_ssh_remote(input: &str) -> CoreResult<String> {
    let text = input.trim();
    if text.is_empty() {
        return Err(CoreError::Validation(
            "Backup remote URL cannot be empty.".to_string(),
        ));
    }
    if text.starts_with('-') || text.chars().any(char::is_whitespace) {
        return Err(CoreError::Validation(format!(
            "Invalid backup remote \"{text}\"."
        )));
    }

    let parts: Vec<&str> = text.split('/').collect();
    let is_shorthand =
        parts.len() == 2 && !text.contains(':') && parts.iter().all(|p| !p.is_empty());

    if is_shorthand {
        let owner = usable_name(parts[0])
            .ok_or_else(|| CoreError::Validation(format!("Invalid GitHub owner in \"{text}\".")))?;
        let repo_stem = parts[1].strip_suffix(".git").unwrap_or(parts[1]);
        let repo = usable_name(repo_stem).ok_or_else(|| {
            CoreError::Validation(format!("Invalid GitHub repository name in \"{text}\"."))
        })?;
        return Ok(format!("git@github.com:{owner}/{repo}.git"));
    }

    // Reject Windows drive paths like `C:/...` or `C:\...`
    let bytes = text.as_bytes();
    if bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || bytes[2] == b'/' || bytes[2] == b'\\')
    {
        return Err(CoreError::Validation(
            "Backup remote must be an SSH URL or GitHub `owner/repo` shorthand, not a local path."
                .to_string(),
        ));
    }

    let is_ssh_scheme = text.starts_with("ssh://");
    let is_scp_ssh = if !text.contains("://") && text.contains(':') {
        let Some((host_part, path_part)) = text.split_once(':') else {
            return Err(CoreError::Validation(format!(
                "Invalid SSH remote \"{text}\"."
            )));
        };
        let valid_host = !host_part.is_empty()
            && !host_part.contains('/')
            && !host_part.contains('\\')
            && if let Some((user, host)) = host_part.split_once('@') {
                !user.is_empty() && !host.is_empty()
            } else {
                host_part.len() > 1
            };
        valid_host && !path_part.is_empty() && !path_part.contains('\\')
    } else {
        false
    };

    if !is_ssh_scheme && !is_scp_ssh {
        return Err(CoreError::Validation(
            "Backup remote must be an SSH URL (e.g. `git@github.com:owner/repo.git` or `ssh://...`) or GitHub `owner/repo` shorthand.".to_string(),
        ));
    }

    let trimmed = text.trim_end_matches('/');
    let last = trimmed
        .rsplit(|c| c == '/' || c == ':')
        .next()
        .unwrap_or("");
    let stem = last.strip_suffix(".git").unwrap_or(last);
    if usable_name(stem).is_none() {
        return Err(CoreError::Validation(format!(
            "Could not parse repository name from \"{text}\"."
        )));
    }

    Ok(text.to_string())
}

/// Returns whether `suites_dir` is a Git repository with a configured `origin` remote.
pub fn backup_status(suites_dir: &Path, runner: &dyn CliRunner) -> BackupStatus {
    if !suites_dir.join(".git").exists() {
        return BackupStatus {
            connected: false,
            remote_url: None,
        };
    }
    let dir_str = suites_dir.to_string_lossy().into_owned();
    match run_git_raw(&["-C", &dir_str, "remote", "get-url", "origin"], runner) {
        Ok(out) if out.success() => {
            let url = out.stdout.trim().to_string();
            if url.is_empty() {
                BackupStatus {
                    connected: false,
                    remote_url: None,
                }
            } else {
                BackupStatus {
                    connected: true,
                    remote_url: Some(url),
                }
            }
        }
        _ => BackupStatus {
            connected: false,
            remote_url: None,
        },
    }
}

/// Initializes a Git repo in `suites_dir` if needed, ensures `.gitignore`, and configures `origin`.
pub fn backup_connect(
    suites_dir: &Path,
    raw_remote: &str,
    runner: &dyn CliRunner,
) -> CoreResult<String> {
    let remote_url = parse_ssh_remote(raw_remote)?;
    fs::create_dir_all(suites_dir)?;

    let dir_str = suites_dir.to_string_lossy().into_owned();
    if !suites_dir.join(".git").exists() {
        run_git(&["-C", &dir_str, "init", "-b", "main"], runner)?;
    }

    let gitignore = suites_dir.join(".gitignore");
    if !gitignore.exists() {
        fs::write(&gitignore, ".DS_Store\nThumbs.db\n")?;
    }

    let has_origin = matches!(
        run_git_raw(&["-C", &dir_str, "remote", "get-url", "origin"], runner),
        Ok(out) if out.success()
    );
    if has_origin {
        run_git(
            &["-C", &dir_str, "remote", "set-url", "origin", &remote_url],
            runner,
        )?;
    } else {
        run_git(
            &["-C", &dir_str, "remote", "add", "origin", &remote_url],
            runner,
        )?;
    }

    Ok(remote_url)
}

/// Lists pending backup changes aggregated at the skill-folder level (or file level outside skills).
pub fn backup_changes(suites_dir: &Path, runner: &dyn CliRunner) -> CoreResult<Vec<BackupChange>> {
    if !suites_dir.join(".git").exists() {
        return Err(CoreError::Validation(
            "Backup is not connected to a Git repository.".to_string(),
        ));
    }

    let dir_str = suites_dir.to_string_lossy().into_owned();
    let status_out = run_git(
        &[
            "-C",
            &dir_str,
            "status",
            "--porcelain",
            "-z",
            "--untracked-files=all",
            "--no-renames",
        ],
        runner,
    )?;

    let mut files: Vec<(&str, &str)> = Vec::new();
    for entry in status_out.split('\0') {
        if entry.len() < 4 {
            continue;
        }
        let code = &entry[..2];
        let path = &entry[3..];
        if !path.is_empty() {
            files.push((code, path));
        }
    }

    if files.is_empty() {
        return Ok(Vec::new());
    }

    let store_snapshot = scan_store(suites_dir);
    let mut folder_set: HashSet<String> = store_snapshot
        .skills
        .into_iter()
        .map(|s| s.store_path)
        .collect();

    let skill_suffix = format!("/{SKILL_FILE_NAME}");
    for &(_, path) in &files {
        if let Some(parent) = path.strip_suffix(&skill_suffix) {
            if !parent.is_empty() {
                folder_set.insert(parent.to_string());
            }
        }
    }

    let mut folders: Vec<String> = folder_set.iter().cloned().collect();
    folders.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));

    let mut by_entry: BTreeMap<String, Vec<(&str, &str)>> = BTreeMap::new();
    for &(code, file_path) in &files {
        let key = folders
            .iter()
            .find(|folder| posix_is_same_or_inside(file_path, folder))
            .cloned()
            .unwrap_or_else(|| file_path.to_string());
        by_entry.entry(key).or_default().push((code, file_path));
    }

    let changes = by_entry
        .into_iter()
        .map(|(path, entries)| {
            let is_skill = folder_set.contains(&path);
            let kind = if is_skill {
                let skill_md_path = format!("{path}/{SKILL_FILE_NAME}");
                let all_added = entries
                    .iter()
                    .all(|(code, _)| code.contains('?') || code.contains('A'));
                let skill_md_added = entries.iter().any(|(code, p)| {
                    p.eq_ignore_ascii_case(&skill_md_path)
                        && (code.contains('?') || code.contains('A'))
                });
                let all_deleted = entries.iter().all(|(code, _)| code.contains('D'));
                let skill_md_deleted = entries
                    .iter()
                    .any(|(code, p)| p.eq_ignore_ascii_case(&skill_md_path) && code.contains('D'));

                if all_added && skill_md_added {
                    BackupChangeKind::Added
                } else if all_deleted && skill_md_deleted {
                    BackupChangeKind::Deleted
                } else {
                    BackupChangeKind::Modified
                }
            } else {
                let kinds: HashSet<BackupChangeKind> = entries
                    .into_iter()
                    .map(|(code, _)| {
                        if code.contains('?') || code.contains('A') {
                            BackupChangeKind::Added
                        } else if code.contains('D') {
                            BackupChangeKind::Deleted
                        } else {
                            BackupChangeKind::Modified
                        }
                    })
                    .collect();
                if kinds.len() == 1 {
                    *kinds.iter().next().unwrap()
                } else {
                    BackupChangeKind::Modified
                }
            };
            BackupChange { kind, path }
        })
        .collect();

    Ok(changes)
}

fn utc_iso8601_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let time_of_day = secs % 86_400;
    let hour = time_of_day / 3_600;
    let minute = (time_of_day % 3_600) / 60;
    let second = time_of_day % 60;

    // Howard Hinnant's civil-from-days algorithm (UTC Gregorian calendar).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Stages all changes, commits if anything changed, and pushes to `origin HEAD`.
/// Returns `true` if a new commit was created.
pub fn backup_run(suites_dir: &Path, runner: &dyn CliRunner) -> CoreResult<bool> {
    if !suites_dir.join(".git").exists() {
        return Err(CoreError::Validation(
            "Backup is not connected to a Git repository.".to_string(),
        ));
    }

    let dir_str = suites_dir.to_string_lossy().into_owned();
    run_git(&["-C", &dir_str, "add", "-A"], runner)?;

    let diff_out = run_git_raw(&["-C", &dir_str, "diff", "--cached", "--quiet"], runner)?;
    let changed = match diff_out.status {
        0 => false,
        1 => true,
        other => {
            let msg = diff_out.stderr.trim();
            return Err(CoreError::Command(if msg.is_empty() {
                format!("`git diff --cached --quiet` failed with exit code {other}.")
            } else {
                msg.to_string()
            }));
        }
    };

    if changed {
        let message = format!("Back up {}", utc_iso8601_now());
        run_git(&["-C", &dir_str, "commit", "-q", "-m", &message], runner)?;
    } else {
        let head_check = run_git_raw(&["-C", &dir_str, "rev-parse", "--verify", "HEAD"], runner)?;
        if !head_check.success() {
            return Ok(false);
        }
    }

    run_git(
        &["-C", &dir_str, "push", "-q", "-u", "origin", "HEAD"],
        runner,
    )?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::SystemRunner;
    use tempfile::TempDir;

    #[test]
    fn parse_ssh_remote_accepts_shorthand_and_ssh_and_rejects_https() {
        assert_eq!(
            parse_ssh_remote("alice/skills-backup").unwrap(),
            "git@github.com:alice/skills-backup.git"
        );
        assert_eq!(
            parse_ssh_remote("alice/skills-backup.git").unwrap(),
            "git@github.com:alice/skills-backup.git"
        );
        assert_eq!(
            parse_ssh_remote("git@github.com:alice/skills-backup.git").unwrap(),
            "git@github.com:alice/skills-backup.git"
        );
        assert_eq!(
            parse_ssh_remote("ssh://git@gitlab.com/team/skills.git").unwrap(),
            "ssh://git@gitlab.com/team/skills.git"
        );

        assert!(parse_ssh_remote("https://github.com/alice/skills-backup.git").is_err());
        assert!(parse_ssh_remote("http://example.com/repo.git").is_err());
        assert!(parse_ssh_remote("C:/Users/alice/repo").is_err());
        assert!(parse_ssh_remote(r"C:\Users\alice\repo").is_err());
        assert!(parse_ssh_remote("@host:owner/repo.git").is_err());
        assert!(parse_ssh_remote("").is_err());
        assert!(parse_ssh_remote("just-a-word").is_err());
    }

    #[test]
    fn backup_connect_and_changes_aggregate_at_skill_level() {
        let tmp = TempDir::new().unwrap();
        let runner = SystemRunner::default();

        assert!(!backup_status(tmp.path(), &runner).connected);

        let url = backup_connect(tmp.path(), "alice/my-skills", &runner).unwrap();
        assert_eq!(url, "git@github.com:alice/my-skills.git");
        assert!(tmp.path().join(".git").exists());
        assert!(tmp.path().join(".gitignore").is_file());

        let status = backup_status(tmp.path(), &runner);
        assert!(status.connected);
        assert_eq!(
            status.remote_url.as_deref(),
            Some("git@github.com:alice/my-skills.git")
        );

        // Reconnecting updates origin instead of failing
        let url2 = backup_connect(tmp.path(), "bob/other-skills", &runner).unwrap();
        assert_eq!(url2, "git@github.com:bob/other-skills.git");
        assert_eq!(
            backup_status(tmp.path(), &runner).remote_url.as_deref(),
            Some("git@github.com:bob/other-skills.git")
        );

        // Configure git user locally in TempDir and make an initial commit
        let dir_str = tmp.path().to_string_lossy().into_owned();
        run_git(
            &["-C", &dir_str, "config", "user.email", "test@example.com"],
            &runner,
        )
        .unwrap();
        run_git(
            &["-C", &dir_str, "config", "user.name", "Test User"],
            &runner,
        )
        .unwrap();

        let review_dir = tmp.path().join("code-review");
        fs::create_dir_all(&review_dir).unwrap();
        fs::write(
            review_dir.join(SKILL_FILE_NAME),
            "---\nname: code-review\ndescription: Review\n---\n# Review\n",
        )
        .unwrap();
        fs::write(review_dir.join("checklist.md"), "v1").unwrap();

        let deleted_dir = tmp.path().join("db").join("old-skill");
        fs::create_dir_all(&deleted_dir).unwrap();
        fs::write(
            deleted_dir.join(SKILL_FILE_NAME),
            "---\nname: old-skill\ndescription: Old\n---\n# Old\n",
        )
        .unwrap();

        run_git(&["-C", &dir_str, "add", "-A"], &runner).unwrap();
        run_git(&["-C", &dir_str, "commit", "-q", "-m", "initial"], &runner).unwrap();

        // Now:
        // 1. Modify + add file inside `code-review` -> single Modified entry for `code-review`
        fs::write(review_dir.join("checklist.md"), "v2").unwrap();
        fs::write(review_dir.join("extra.md"), "added").unwrap();

        // 2. Delete `db/old-skill` -> single Deleted entry for `db/old-skill`
        fs::remove_dir_all(&deleted_dir).unwrap();

        // 3. Add a new skill `db/postgres` with 2 files -> single Added entry for `db/postgres`
        let pg_dir = tmp.path().join("db").join("postgres");
        fs::create_dir_all(&pg_dir).unwrap();
        fs::write(
            pg_dir.join(SKILL_FILE_NAME),
            "---\nname: postgres\ndescription: PG\n---\n# PG\n",
        )
        .unwrap();
        fs::write(pg_dir.join("notes.md"), "pg notes").unwrap();

        // 4. Add a file outside skills (`slates.json`) -> Added entry for `slates.json`
        fs::write(tmp.path().join("slates.json"), "[]").unwrap();

        let changes = backup_changes(tmp.path(), &runner).unwrap();
        assert_eq!(
            changes,
            vec![
                BackupChange {
                    kind: BackupChangeKind::Modified,
                    path: "code-review".to_string(),
                },
                BackupChange {
                    kind: BackupChangeKind::Deleted,
                    path: "db/old-skill".to_string(),
                },
                BackupChange {
                    kind: BackupChangeKind::Added,
                    path: "db/postgres".to_string(),
                },
                BackupChange {
                    kind: BackupChangeKind::Added,
                    path: "slates.json".to_string(),
                },
            ]
        );
    }

    #[test]
    fn backup_run_commits_and_pushes_to_bare_remote() {
        let remote_tmp = TempDir::new().unwrap();
        let suites_tmp = TempDir::new().unwrap();
        let runner = SystemRunner::default();

        let remote_str = remote_tmp.path().to_string_lossy().into_owned();
        let suites_str = suites_tmp.path().to_string_lossy().into_owned();

        run_git(
            &["-C", &remote_str, "init", "--bare", "-b", "main"],
            &runner,
        )
        .unwrap();
        run_git(&["-C", &suites_str, "init", "-b", "main"], &runner).unwrap();
        run_git(
            &[
                "-C",
                &suites_str,
                "config",
                "user.email",
                "test@example.com",
            ],
            &runner,
        )
        .unwrap();
        run_git(
            &["-C", &suites_str, "config", "user.name", "Test User"],
            &runner,
        )
        .unwrap();
        run_git(
            &["-C", &suites_str, "remote", "add", "origin", &remote_str],
            &runner,
        )
        .unwrap();

        fs::write(suites_tmp.path().join("slates.json"), "[]").unwrap();

        let committed = backup_run(suites_tmp.path(), &runner).unwrap();
        assert!(committed);
        assert!(backup_changes(suites_tmp.path(), &runner)
            .unwrap()
            .is_empty());

        // Second run with no changes does not create a new commit
        let committed_again = backup_run(suites_tmp.path(), &runner).unwrap();
        assert!(!committed_again);
    }

    #[test]
    fn backup_changes_classifies_aux_file_add_or_delete_in_existing_skill_as_modified() {
        let tmp = TempDir::new().unwrap();
        let runner = SystemRunner::default();
        let dir_str = tmp.path().to_string_lossy().into_owned();

        run_git(&["-C", &dir_str, "init", "-b", "main"], &runner).unwrap();
        run_git(
            &["-C", &dir_str, "config", "user.email", "test@example.com"],
            &runner,
        )
        .unwrap();
        run_git(
            &["-C", &dir_str, "config", "user.name", "Test User"],
            &runner,
        )
        .unwrap();

        let skill_a = tmp.path().join("skill-a");
        fs::create_dir_all(&skill_a).unwrap();
        fs::write(
            skill_a.join(SKILL_FILE_NAME),
            "---\nname: skill-a\ndescription: A\n---\n# A\n",
        )
        .unwrap();

        let skill_b = tmp.path().join("skill-b");
        fs::create_dir_all(&skill_b).unwrap();
        fs::write(
            skill_b.join(SKILL_FILE_NAME),
            "---\nname: skill-b\ndescription: B\n---\n# B\n",
        )
        .unwrap();
        fs::write(skill_b.join("helper.md"), "helper").unwrap();

        run_git(&["-C", &dir_str, "add", "-A"], &runner).unwrap();
        run_git(&["-C", &dir_str, "commit", "-q", "-m", "initial"], &runner).unwrap();

        // Only add an auxiliary file inside existing `skill-a` -> Modified (not Added)
        fs::write(skill_a.join("extra.md"), "new").unwrap();
        // Only delete an auxiliary file inside existing `skill-b` -> Modified (not Deleted)
        fs::remove_file(skill_b.join("helper.md")).unwrap();

        let changes = backup_changes(tmp.path(), &runner).unwrap();
        assert_eq!(
            changes,
            vec![
                BackupChange {
                    kind: BackupChangeKind::Modified,
                    path: "skill-a".to_string(),
                },
                BackupChange {
                    kind: BackupChangeKind::Modified,
                    path: "skill-b".to_string(),
                },
            ]
        );
    }

    #[test]
    fn backup_run_returns_false_on_unborn_head_without_changes() {
        let remote_tmp = TempDir::new().unwrap();
        let suites_tmp = TempDir::new().unwrap();
        let runner = SystemRunner::default();

        let remote_str = remote_tmp.path().to_string_lossy().into_owned();
        let suites_str = suites_tmp.path().to_string_lossy().into_owned();

        run_git(
            &["-C", &remote_str, "init", "--bare", "-b", "main"],
            &runner,
        )
        .unwrap();
        run_git(&["-C", &suites_str, "init", "-b", "main"], &runner).unwrap();
        run_git(
            &["-C", &suites_str, "remote", "add", "origin", &remote_str],
            &runner,
        )
        .unwrap();

        // No files, no commits -> unborn HEAD; should return Ok(false) without failing push
        let committed = backup_run(suites_tmp.path(), &runner).unwrap();
        assert!(!committed);
    }
}
