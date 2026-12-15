use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::{CoreError, CoreResult};
use crate::paths::{from_posix_subpath, posix_subpath, resolve_path};

fn validated_skill_file(skill_dir: &Path, rel_posix: &str) -> CoreResult<PathBuf> {
    if rel_posix.trim().is_empty() || rel_posix.starts_with('/') || rel_posix.contains("..") {
        return Err(CoreError::InvalidPath(format!(
            "Invalid relative file path: \"{rel_posix}\""
        )));
    }
    let resolved_root = resolve_path(skill_dir);
    if !resolved_root.is_dir() {
        return Err(CoreError::NotFound(format!(
            "Skill directory not found: {}",
            skill_dir.display()
        )));
    }
    let candidate = from_posix_subpath(&resolved_root, rel_posix);
    let resolved_target = resolve_path(&candidate);
    if !resolved_target.starts_with(&resolved_root) || resolved_target == resolved_root {
        return Err(CoreError::InvalidPath(format!(
            "Refusing to access path outside skill directory: \"{rel_posix}\""
        )));
    }
    Ok(resolved_target)
}

pub fn read_skill_file(skill_dir: &Path, rel_posix: &str) -> CoreResult<String> {
    let target = validated_skill_file(skill_dir, rel_posix)?;
    if !target.is_file() {
        return Err(CoreError::NotFound(format!(
            "File not found: \"{rel_posix}\""
        )));
    }
    Ok(fs::read_to_string(target)?)
}

/// Atomically writes `content` to a file inside `skill_dir` using a same-directory temp file.
pub fn write_skill_file(skill_dir: &Path, rel_posix: &str, content: &str) -> CoreResult<()> {
    let target = validated_skill_file(skill_dir, rel_posix)?;
    let parent = target
        .parent()
        .ok_or_else(|| CoreError::InvalidPath(rel_posix.to_string()))?;
    fs::create_dir_all(parent)?;
    let file_name = target
        .file_name()
        .ok_or_else(|| CoreError::InvalidPath(rel_posix.to_string()))?
        .to_string_lossy();
    let tmp = parent.join(format!(".{file_name}.slate-tmp"));
    fs::write(&tmp, content)?;
    fs::rename(&tmp, &target)?;
    Ok(())
}

/// Computes a deterministic SHA-256 content hash over all non-dot files in `skill_dir`.
pub fn compute_skill_hash(skill_dir: &Path) -> CoreResult<String> {
    if !skill_dir.is_dir() {
        return Err(CoreError::NotFound(format!(
            "Skill directory not found: {}",
            skill_dir.display()
        )));
    }
    let mut files = Vec::new();
    collect_files(skill_dir, skill_dir, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut hasher = Sha256::new();
    for (rel, path) in files {
        hasher.update(rel.as_bytes());
        hasher.update(b"\0");
        let bytes = fs::read(&path)?;
        hasher.update(&bytes);
        hasher.update(b"\0");
    }
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("sha256:{hex}"))
}

fn collect_files(dir: &Path, root: &Path, out: &mut Vec<(String, PathBuf)>) -> CoreResult<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, root, out)?;
        } else if path.is_file() {
            if let Some(rel) = posix_subpath(&path, root) {
                out.push((rel, path));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn writes_reads_and_updates_hash_atomically() {
        let tmp = TempDir::new().unwrap();
        write_skill_file(tmp.path(), "SKILL.md", "---\nname: demo\n---\nv1").unwrap();
        assert_eq!(
            read_skill_file(tmp.path(), "SKILL.md").unwrap(),
            "---\nname: demo\n---\nv1"
        );
        let h1 = compute_skill_hash(tmp.path()).unwrap();

        write_skill_file(tmp.path(), "SKILL.md", "---\nname: demo\n---\nv2").unwrap();
        let h2 = compute_skill_hash(tmp.path()).unwrap();
        assert_ne!(h1, h2);
    }

    #[test]
    fn blocks_path_traversal() {
        let tmp = TempDir::new().unwrap();
        assert!(write_skill_file(tmp.path(), "../escape.txt", "nope").is_err());
        assert!(read_skill_file(tmp.path(), "/etc/passwd").is_err());
    }
}
