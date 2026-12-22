use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::paths::{from_posix_subpath, posix_is_same_or_inside};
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

/// Why a changed file's text is not included in a diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiffOmission {
    /// Also a tracked file that was over the size limit before it shrank or was deleted.
    Binary,
    TooLarge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiffLineKind {
    /// A `@@` header; `text` is its line ranges, such as `@@ -1,3 +1,4 @@`.
    Hunk,
    Context,
    Added,
    Deleted,
    /// Git's "No newline at end of file" marker.
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFileDiff {
    pub kind: BackupChangeKind,
    /// Path relative to the skills folder.
    pub path: String,
    pub added: u32,
    pub deleted: u32,
    /// Empty when `omitted` is set, or when the file's text did not change.
    pub lines: Vec<DiffLine>,
    pub omitted: Option<DiffOmission>,
}

/// Larger files are not read at all. Git gets the same limit as `core.bigFileThreshold`.
const MAX_DIFF_FILE_BYTES: u64 = 1024 * 1024;
/// Total for one entry, so that opening it stays quick to draw.
const MAX_DIFF_LINES: usize = 3000;

const GIT_ENV: &[(&str, &str)] = &[("GIT_TERMINAL_PROMPT", "0")];

fn run_git_raw(args: &[&str], runner: &dyn CliRunner) -> CoreResult<CommandOutput> {
    runner.run("git", args, None, GIT_ENV)
}

/// Git's own message, or the exit code when it printed none.
fn git_error(command: &str, out: &CommandOutput) -> CoreError {
    let msg = out.stderr.trim();
    CoreError::Command(if msg.is_empty() {
        format!("`{command}` failed with exit code {}.", out.status)
    } else {
        msg.to_string()
    })
}

fn run_git(args: &[&str], runner: &dyn CliRunner) -> CoreResult<String> {
    let out = run_git_raw(args, runner)?;
    if !out.success() {
        return Err(git_error("git", &out));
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

/// Uncommitted files, keyed by the skill folder (or lone file) they are listed under.
struct PendingFiles {
    /// Entry path -> (porcelain status code, file path) pairs.
    by_entry: BTreeMap<String, Vec<(String, String)>>,
    skill_folders: HashSet<String>,
}

fn change_kind(code: &str) -> BackupChangeKind {
    if code.contains('?') || code.contains('A') {
        BackupChangeKind::Added
    } else if code.contains('D') {
        BackupChangeKind::Deleted
    } else {
        BackupChangeKind::Modified
    }
}

fn pending_files(suites_dir: &Path, runner: &dyn CliRunner) -> CoreResult<PendingFiles> {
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
        return Ok(PendingFiles {
            by_entry: BTreeMap::new(),
            skill_folders: HashSet::new(),
        });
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

    let mut by_entry: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for &(code, file_path) in &files {
        let key = folders
            .iter()
            .find(|folder| posix_is_same_or_inside(file_path, folder))
            .cloned()
            .unwrap_or_else(|| file_path.to_string());
        by_entry
            .entry(key)
            .or_default()
            .push((code.to_string(), file_path.to_string()));
    }

    Ok(PendingFiles {
        by_entry,
        skill_folders: folder_set,
    })
}

/// Lists pending backup changes aggregated at the skill-folder level (or file level outside skills).
pub fn backup_changes(suites_dir: &Path, runner: &dyn CliRunner) -> CoreResult<Vec<BackupChange>> {
    let PendingFiles {
        by_entry,
        skill_folders,
    } = pending_files(suites_dir, runner)?;

    let changes = by_entry
        .into_iter()
        .map(|(path, entries)| {
            let is_skill = skill_folders.contains(&path);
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
                let kinds: HashSet<BackupChangeKind> =
                    entries.iter().map(|(code, _)| change_kind(code)).collect();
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

/// Line-by-line changes since the last backup for one entry of [`backup_changes`].
/// Only reads: what is staged and the files themselves stay as they are.
pub fn backup_diff(
    suites_dir: &Path,
    entry: &str,
    runner: &dyn CliRunner,
) -> CoreResult<Vec<BackupFileDiff>> {
    let mut files = pending_files(suites_dir, runner)?
        .by_entry
        .remove(entry)
        .ok_or_else(|| {
            CoreError::NotFound(format!(
                "{entry} has no pending changes any more. Refresh the list."
            ))
        })?;
    files.sort_by(|a, b| a.1.cmp(&b.1));

    let dir_str = suites_dir.to_string_lossy().into_owned();
    let has_head = run_git_raw(
        &["-C", &dir_str, "rev-parse", "--verify", "-q", "HEAD"],
        runner,
    )?
    .success();

    // Before the first backup nothing is committed, so every file counts as new.
    let is_new = |code: &str| code.contains('?') || !has_head;
    let tracked_diff = if files.iter().any(|(code, _)| !is_new(code)) {
        let big_file = format!("core.bigFileThreshold={MAX_DIFF_FILE_BYTES}");
        // `posix_is_same_or_inside` ignores case when it assigns files to an entry.
        let pathspec = format!(":(top,literal,icase){entry}");
        run_git(
            &[
                "-C",
                &dir_str,
                "-c",
                &big_file,
                "-c",
                "core.quotePath=false",
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "HEAD",
                "--",
                &pathspec,
            ],
            runner,
        )?
    } else {
        String::new()
    };
    let tracked = split_by_file(&tracked_diff);

    let mut lines_left = MAX_DIFF_LINES;
    let mut diffs = Vec::with_capacity(files.len());
    for (code, path) in files {
        let on_disk = from_posix_subpath(suites_dir, &path);
        let too_big = fs::symlink_metadata(&on_disk)
            .is_ok_and(|meta| meta.is_file() && meta.len() > MAX_DIFF_FILE_BYTES);
        let content = if too_big {
            Err(DiffOmission::TooLarge)
        } else if is_new(&code) {
            new_file_lines(&on_disk)
                .map_err(|err| CoreError::Io(format!("Couldn't read {path}: {err}")))?
        } else {
            let header = format!("{} {}", header_name("a/", &path), header_name("b/", &path));
            // A file that became a link has two sections: one removes it, one adds the link.
            tracked
                .iter()
                .filter(|(names, _)| *names == header)
                .map(|(_, section)| parse_file_diff(section))
                .collect::<Result<Vec<_>, _>>()
                .map(|sections| sections.concat())
        };

        let mut diff = BackupFileDiff {
            kind: change_kind(&code),
            path,
            added: 0,
            deleted: 0,
            lines: Vec::new(),
            omitted: None,
        };
        match content {
            Err(omission) => diff.omitted = Some(omission),
            Ok(lines) => {
                let count = |kind| lines.iter().filter(|l| l.kind == kind).count() as u32;
                diff.added = count(DiffLineKind::Added);
                diff.deleted = count(DiffLineKind::Deleted);
                if lines.len() > lines_left {
                    diff.omitted = Some(DiffOmission::TooLarge);
                } else {
                    lines_left -= lines.len();
                    diff.lines = lines;
                }
            }
        }
        diffs.push(diff);
    }
    Ok(diffs)
}

/// A new file as the diff Git would print for it. Read directly, because Git needs one
/// process per file to compare a file it does not track.
fn new_file_lines(path: &Path) -> std::io::Result<Result<Vec<DiffLine>, DiffOmission>> {
    let bytes = match fs::symlink_metadata(path) {
        // Like Git, show where a link points and never what is there.
        Ok(meta) if meta.is_symlink() => fs::read_link(path)?
            .to_string_lossy()
            .into_owned()
            .into_bytes(),
        Ok(meta) if meta.is_file() => fs::read(path)?,
        // A nested repository, or a file removed since it was listed.
        _ => return Ok(Ok(Vec::new())),
    };
    // Git's own test for a binary file.
    if bytes.iter().take(8000).any(|&b| b == 0) {
        return Ok(Err(DiffOmission::Binary));
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<DiffLine> = text
        .split_terminator('\n')
        .zip(1u32..)
        .map(|(raw, no)| DiffLine {
            kind: DiffLineKind::Added,
            old_line: None,
            new_line: Some(no),
            text: raw.trim_end_matches('\r').to_string(),
        })
        .collect();
    if lines.is_empty() {
        return Ok(Ok(lines));
    }
    lines.insert(
        0,
        DiffLine {
            kind: DiffLineKind::Hunk,
            old_line: None,
            new_line: None,
            text: format!("@@ -0,0 +1,{} @@", lines.len()),
        },
    );
    if !text.ends_with('\n') {
        lines.push(DiffLine {
            kind: DiffLineKind::Note,
            old_line: None,
            new_line: None,
            text: " No newline at end of file".to_string(),
        });
    }
    Ok(Ok(lines))
}

/// A file name as Git writes it in a `diff --git` line with `core.quotePath=false`: quoted
/// only when it holds a quote, a backslash or a control character.
fn header_name(prefix: &str, path: &str) -> String {
    if !path
        .chars()
        .any(|c| c == '"' || c == '\\' || c.is_ascii_control())
    {
        return format!("{prefix}{path}");
    }
    let mut quoted = format!("\"{prefix}");
    for c in path.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\x07' => quoted.push_str("\\a"),
            '\x08' => quoted.push_str("\\b"),
            '\t' => quoted.push_str("\\t"),
            '\n' => quoted.push_str("\\n"),
            '\x0b' => quoted.push_str("\\v"),
            '\x0c' => quoted.push_str("\\f"),
            '\r' => quoted.push_str("\\r"),
            c if c.is_ascii_control() => quoted.push_str(&format!("\\{:03o}", c as u32)),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// Splits `git diff` output into (`a/<path> b/<path>`, section) pairs. Lines of a file's text
/// always start with a marker, so they cannot be mistaken for a section header.
fn split_by_file(output: &str) -> Vec<(&str, &str)> {
    const HEADER: &str = "diff --git ";
    let mut starts: Vec<usize> = output
        .match_indices(HEADER)
        .map(|(at, _)| at)
        .filter(|&at| at == 0 || output.as_bytes()[at - 1] == b'\n')
        .collect();
    starts.push(output.len());
    starts
        .windows(2)
        .map(|range| {
            let section = &output[range[0]..range[1]];
            let names = section[HEADER.len()..].lines().next().unwrap_or("");
            (names, section)
        })
        .collect()
}

/// Parses the `git diff` output of a single file.
fn parse_file_diff(output: &str) -> Result<Vec<DiffLine>, DiffOmission> {
    let mut lines = Vec::new();
    let mut old_no = 0u32;
    let mut new_no = 0u32;
    // Everything before the first hunk is Git's file header. After it, the first character
    // alone tells what a line is, so text that looks like a header is not mistaken for one.
    let mut in_hunk = false;
    for raw in output.split_terminator('\n') {
        if raw.starts_with("@@ ") {
            (old_no, new_no) = parse_hunk_starts(raw);
            in_hunk = true;
            lines.push(DiffLine {
                kind: DiffLineKind::Hunk,
                old_line: None,
                new_line: None,
                // Git appends a nearby line of the file, which is only noise in prose.
                text: raw
                    .find(" @@")
                    .map_or(raw, |end| &raw[..end + 3])
                    .to_string(),
            });
            continue;
        }
        if !in_hunk {
            if raw.starts_with("Binary files ") {
                return Err(DiffOmission::Binary);
            }
            continue;
        }
        let mut chars = raw.chars();
        let marker = chars.next();
        let text = chars.as_str().trim_end_matches('\r').to_string();
        let (kind, old_line, new_line) = match marker {
            Some('+') => (DiffLineKind::Added, None, Some(new_no)),
            Some('-') => (DiffLineKind::Deleted, Some(old_no), None),
            Some('\\') => (DiffLineKind::Note, None, None),
            _ => (DiffLineKind::Context, Some(old_no), Some(new_no)),
        };
        old_no += u32::from(old_line.is_some());
        new_no += u32::from(new_line.is_some());
        lines.push(DiffLine {
            kind,
            old_line,
            new_line,
            text,
        });
    }
    Ok(lines)
}

/// First old and new line numbers of a `@@ -12,3 +14,5 @@` header.
fn parse_hunk_starts(header: &str) -> (u32, u32) {
    let start = |sign: char| {
        header
            .split(' ')
            .find_map(|part| part.strip_prefix(sign))
            .and_then(|range| range.split(',').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0)
    };
    (start('-'), start('+'))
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
        _ => return Err(git_error("git diff --cached --quiet", &diff_out)),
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

    fn init_repo(dir: &Path, runner: &SystemRunner) -> String {
        let dir_str = dir.to_string_lossy().into_owned();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.email", "test@example.com"],
            &["config", "user.name", "Test User"],
            &["config", "core.autocrlf", "false"],
        ] {
            run_git(&[&["-C", dir_str.as_str()], args].concat(), runner).unwrap();
        }
        dir_str
    }

    fn line(
        kind: DiffLineKind,
        old_line: Option<u32>,
        new_line: Option<u32>,
        text: &str,
    ) -> DiffLine {
        DiffLine {
            kind,
            old_line,
            new_line,
            text: text.to_string(),
        }
    }

    #[test]
    fn backup_diff_shows_each_changed_file_without_staging_anything() {
        let tmp = TempDir::new().unwrap();
        let runner = SystemRunner::default();
        let dir_str = init_repo(tmp.path(), &runner);
        let skill = tmp.path().join("db").join("pg");
        // A skill inside a skill is its own entry, so its files must not show up under `db/pg`.
        let nested = skill.join("inner");
        fs::create_dir_all(&nested).unwrap();
        fs::write(skill.join(SKILL_FILE_NAME), "# PG\n-- old\n  keep\n").unwrap();
        fs::write(nested.join(SKILL_FILE_NAME), "inner\n").unwrap();
        fs::write(skill.join("gone.md"), "bye\n").unwrap();
        fs::write(skill.join("shrunk.md"), "x\n".repeat(600_000)).unwrap();
        fs::write(skill.join("guide.md"), "Look for diff --git a/x b/x\n").unwrap();
        run_git(&["-C", &dir_str, "add", "-A"], &runner).unwrap();
        run_git(&["-C", &dir_str, "commit", "-q", "-m", "initial"], &runner).unwrap();
        // User settings that change what `git diff` prints must not matter.
        fs::write(tmp.path().join(".gitattributes"), "*.md diff=custom\n").unwrap();
        for (key, value) in [
            ("color.ui", "always"),
            ("diff.noprefix", "true"),
            ("diff.custom.textconv", "false"),
        ] {
            run_git(&["-C", &dir_str, "config", key, value], &runner).unwrap();
        }
        run_git(
            &["-C", &dir_str, "config", "diff.external", "false"],
            &runner,
        )
        .unwrap();

        fs::write(skill.join(SKILL_FILE_NAME), "# PG\n++ new\n  keep\n").unwrap();
        fs::write(nested.join(SKILL_FILE_NAME), "inner 2\n").unwrap();
        fs::remove_file(skill.join("gone.md")).unwrap();
        fs::write(skill.join("shrunk.md"), "x\n").unwrap();
        fs::write(skill.join("guide.md"), "Find diff --git a/x b/x\n").unwrap();
        fs::write(skill.join("logo.png"), b"\x89PNG\0\0\x01").unwrap();
        fs::write(skill.join("notes [1].md"), "hello").unwrap();
        fs::write(skill.join("empty.md"), "").unwrap();
        fs::write(skill.join("huge.md"), "x\n".repeat(600_000)).unwrap();
        fs::write(skill.join("long.md"), "x\n".repeat(MAX_DIFF_LINES + 1)).unwrap();

        let staged = || run_git(&["-C", &dir_str, "ls-files", "--stage"], &runner).unwrap();
        let before = staged();
        let diffs = backup_diff(tmp.path(), "db/pg", &runner).unwrap();
        assert_eq!(staged(), before);

        let by_name = |name: &str| {
            let path = format!("db/pg/{name}");
            diffs.iter().find(|d| d.path == path).unwrap()
        };
        assert_eq!(diffs.len(), 9);

        let modified = by_name(SKILL_FILE_NAME);
        assert_eq!(modified.kind, BackupChangeKind::Modified);
        assert_eq!((modified.added, modified.deleted), (1, 1));
        assert_eq!(
            modified.lines,
            vec![
                line(DiffLineKind::Hunk, None, None, "@@ -1,3 +1,3 @@"),
                line(DiffLineKind::Context, Some(1), Some(1), "# PG"),
                line(DiffLineKind::Deleted, Some(2), None, "-- old"),
                line(DiffLineKind::Added, None, Some(2), "++ new"),
                line(DiffLineKind::Context, Some(3), Some(3), "  keep"),
            ]
        );

        assert_eq!(
            by_name("guide.md").lines[1..],
            [
                line(
                    DiffLineKind::Deleted,
                    Some(1),
                    None,
                    "Look for diff --git a/x b/x"
                ),
                line(
                    DiffLineKind::Added,
                    None,
                    Some(1),
                    "Find diff --git a/x b/x"
                ),
            ]
        );
        assert_eq!(by_name("shrunk.md").omitted, Some(DiffOmission::Binary));

        let gone = by_name("gone.md");
        assert_eq!(gone.kind, BackupChangeKind::Deleted);
        assert_eq!((gone.added, gone.deleted), (0, 1));

        let notes = by_name("notes [1].md");
        assert_eq!(notes.kind, BackupChangeKind::Added);
        assert_eq!(
            notes.lines[1..],
            [
                line(DiffLineKind::Added, None, Some(1), "hello"),
                line(DiffLineKind::Note, None, None, " No newline at end of file"),
            ]
        );

        assert_eq!(by_name("logo.png").omitted, Some(DiffOmission::Binary));
        // Never read, so its lines are not even counted.
        let huge = by_name("huge.md");
        assert_eq!(huge.omitted, Some(DiffOmission::TooLarge));
        assert_eq!(huge.added, 0);
        assert_eq!(by_name("long.md").omitted, Some(DiffOmission::TooLarge));
        assert!(by_name("long.md").lines.is_empty());
        let empty = by_name("empty.md");
        assert!(empty.lines.is_empty() && empty.omitted.is_none());

        assert!(backup_diff(tmp.path(), "db/other", &runner).is_err());
        assert!(backup_diff(tmp.path(), "../outside", &runner).is_err());
    }

    #[test]
    fn backup_diff_limits_the_lines_of_a_whole_entry() {
        let tmp = TempDir::new().unwrap();
        let runner = SystemRunner::default();
        init_repo(tmp.path(), &runner);
        let skill = tmp.path().join("pg");
        fs::create_dir_all(&skill).unwrap();
        fs::write(skill.join(SKILL_FILE_NAME), "# PG\n").unwrap();
        for name in ["a.md", "b.md"] {
            fs::write(skill.join(name), "x\n".repeat(MAX_DIFF_LINES / 2 + 1)).unwrap();
        }
        fs::write(skill.join("c.md"), "short\n").unwrap();

        let diffs = backup_diff(tmp.path(), "pg", &runner).unwrap();
        let omitted: Vec<_> = diffs.iter().map(|d| (d.path.as_str(), d.omitted)).collect();
        assert_eq!(
            omitted,
            vec![
                ("pg/SKILL.md", None),
                ("pg/a.md", None),
                ("pg/b.md", Some(DiffOmission::TooLarge)),
                ("pg/c.md", None),
            ]
        );
    }

    #[test]
    fn backup_diff_handles_names_git_treats_specially() {
        let tmp = TempDir::new().unwrap();
        let runner = SystemRunner::default();
        let dir_str = init_repo(tmp.path(), &runner);
        let skill = tmp.path().join("p[1]");
        fs::create_dir_all(&skill).unwrap();
        let mut names = vec![SKILL_FILE_NAME, "n[1].md", "n1.md", "中文 笔记.md"];
        // Windows does not allow these.
        if cfg!(unix) {
            names.extend(["q\"\\.md", "Icon\r", "\t\x1b\x7f.md"]);
        }
        for name in &names {
            fs::write(skill.join(name), format!("{name} old\n")).unwrap();
        }
        run_git(&["-C", &dir_str, "add", "-A"], &runner).unwrap();
        run_git(&["-C", &dir_str, "commit", "-q", "-m", "initial"], &runner).unwrap();
        for name in &names {
            fs::write(skill.join(name), format!("{name} new\n")).unwrap();
        }

        let diffs = backup_diff(tmp.path(), "p[1]", &runner).unwrap();
        assert_eq!(diffs.len(), names.len());
        for diff in diffs {
            let name = diff.path.strip_prefix("p[1]/").unwrap();
            assert_eq!(
                diff.lines[1..],
                [
                    line(DiffLineKind::Deleted, Some(1), None, &format!("{name} old")),
                    line(DiffLineKind::Added, None, Some(1), &format!("{name} new")),
                ]
            );
        }
    }

    #[test]
    fn backup_diff_shows_nothing_for_nested_repositories_and_vanished_files() {
        let tmp = TempDir::new().unwrap();
        let runner = SystemRunner::default();
        let dir_str = init_repo(tmp.path(), &runner);
        let skill = tmp.path().join("pg");
        fs::create_dir_all(skill.join("repo")).unwrap();
        fs::write(skill.join(SKILL_FILE_NAME), "# PG\n").unwrap();
        run_git(&["-C", &dir_str, "add", "-A"], &runner).unwrap();
        run_git(&["-C", &dir_str, "commit", "-q", "-m", "initial"], &runner).unwrap();

        init_repo(&skill.join("repo"), &runner);
        // What a failed commit leaves behind when the file is then deleted.
        fs::write(skill.join("staged.md"), "x\n").unwrap();
        run_git(&["-C", &dir_str, "add", "pg/staged.md"], &runner).unwrap();
        fs::remove_file(skill.join("staged.md")).unwrap();

        let diffs = backup_diff(tmp.path(), "pg", &runner).unwrap();
        let paths: Vec<_> = diffs.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(paths, ["pg/repo/", "pg/staged.md"]);
        assert!(diffs
            .iter()
            .all(|d| d.lines.is_empty() && d.omitted.is_none()));
    }

    #[cfg(unix)]
    #[test]
    fn backup_diff_shows_where_links_point_and_not_what_is_there() {
        use std::os::unix::fs::symlink;

        let tmp = TempDir::new().unwrap();
        let outside = TempDir::new().unwrap();
        let runner = SystemRunner::default();
        let dir_str = init_repo(tmp.path(), &runner);
        let skill = tmp.path().join("pg");
        fs::create_dir_all(&skill).unwrap();
        fs::write(skill.join(SKILL_FILE_NAME), "# PG\n").unwrap();
        fs::write(skill.join("was-file"), "text\n").unwrap();
        run_git(&["-C", &dir_str, "add", "-A"], &runner).unwrap();
        run_git(&["-C", &dir_str, "commit", "-q", "-m", "initial"], &runner).unwrap();

        let secret = outside.path().join("secret.txt");
        fs::write(&secret, "secret\n").unwrap();
        fs::remove_file(skill.join("was-file")).unwrap();
        symlink(&secret, skill.join("was-file")).unwrap();
        symlink(&secret, skill.join("to-file")).unwrap();
        symlink(outside.path(), skill.join("to-folder")).unwrap();
        symlink("/no/such/place", skill.join("to-nowhere")).unwrap();

        let diffs = backup_diff(tmp.path(), "pg", &runner).unwrap();
        let added: Vec<_> = diffs
            .iter()
            .map(|d| {
                let texts: Vec<_> = d
                    .lines
                    .iter()
                    .filter(|l| l.kind == DiffLineKind::Added)
                    .map(|l| l.text.clone())
                    .collect();
                (d.path.clone(), texts)
            })
            .collect();
        let points_to = |name: &str, target: &Path| {
            (
                format!("pg/{name}"),
                vec![target.to_string_lossy().into_owned()],
            )
        };
        assert_eq!(
            added,
            vec![
                points_to("to-file", &secret),
                points_to("to-folder", outside.path()),
                points_to("to-nowhere", Path::new("/no/such/place")),
                points_to("was-file", &secret),
            ]
        );
    }

    #[test]
    fn parse_file_diff_keeps_only_the_ranges_of_a_hunk_header() {
        let lines =
            parse_file_diff("--- a/x\n+++ b/x\n@@ -9 +12,2 @@ Some prose\n-a\n+b\n+c\n").unwrap();
        assert_eq!(
            lines,
            vec![
                line(DiffLineKind::Hunk, None, None, "@@ -9 +12,2 @@"),
                line(DiffLineKind::Deleted, Some(9), None, "a"),
                line(DiffLineKind::Added, None, Some(12), "b"),
                line(DiffLineKind::Added, None, Some(13), "c"),
            ]
        );
    }

    #[test]
    fn backup_diff_works_before_the_first_backup() {
        let tmp = TempDir::new().unwrap();
        let runner = SystemRunner::default();
        let dir_str = init_repo(tmp.path(), &runner);
        fs::write(tmp.path().join("slates.json"), "[]\n").unwrap();
        run_git(&["-C", &dir_str, "add", "-A"], &runner).unwrap();

        let diffs = backup_diff(tmp.path(), "slates.json", &runner).unwrap();
        assert_eq!(diffs.len(), 1);
        assert_eq!((diffs[0].added, diffs[0].deleted), (1, 0));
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
