use std::path::{Component, Path, PathBuf};

/// SuitePaths mirrors the legacy macOS Slate layout (`~/.agents/skills-suites`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuitePaths {
    pub suites: PathBuf,
}

impl SuitePaths {
    pub fn new(suites: PathBuf) -> Self {
        Self { suites }
    }

    pub fn standard() -> Option<Self> {
        dirs::home_dir().map(|home| Self::new(home.join(".agents").join("skills-suites")))
    }

    pub fn store(&self) -> &Path {
        &self.suites
    }

    pub fn config(&self) -> PathBuf {
        self.suites.join("slates.json")
    }
}

/// Fallback path for `sync-state.json` when Tauri's `app_data_dir()` is unavailable.
/// Never placed inside `~/.agents/skills-suites/`.
pub fn default_sync_state_path() -> Option<PathBuf> {
    dirs::data_local_dir()
        .or_else(dirs::home_dir)
        .map(|base| base.join("Slate").join("sync-state.json"))
}

/// Strips Windows `\\?\` / `\\?\UNC\` verbatim prefixes returned by `fs::canonicalize`
/// so paths remain compatible with external CLIs like `skills`.
pub fn strip_windows_verbatim_prefix(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.to_string()
    }
}

/// Resolves symlinks for the deepest existing ancestor of `path` and appends the remaining suffix.
pub fn resolve_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        #[cfg(windows)]
        {
            return PathBuf::from(strip_windows_verbatim_prefix(&canonical.to_string_lossy()));
        }
        #[cfg(not(windows))]
        return canonical;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if parent != path => resolve_path(parent).join(name),
        _ => path.to_path_buf(),
    }
}

/// Returns `path` relative to `base` joined with POSIX forward slashes `/`.
/// This keeps `slates.json` identical across macOS and Windows.
pub fn posix_subpath(path: &Path, base: &Path) -> Option<String> {
    let rel = path.strip_prefix(base).ok()?;
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    Some(parts.join("/"))
}

/// Converts a POSIX-style relative path (`"db/postgres-schema"`) into a platform `PathBuf`.
pub fn from_posix_subpath(base: &Path, posix: &str) -> PathBuf {
    let mut out = base.to_path_buf();
    for segment in posix.split('/').filter(|s| !s.is_empty()) {
        out.push(segment);
    }
    out
}

/// Case-insensitive POSIX prefix check for slate store entries (`"db"` matches `"db/postgres"`).
pub fn posix_is_same_or_inside(path: &str, ancestor: &str) -> bool {
    let p = path.to_lowercase();
    let a = ancestor.trim_end_matches('/').to_lowercase();
    p == a || p.starts_with(&format!("{a}/"))
}

/// Filesystem path containment check using canonicalized paths.
pub fn is_same_or_inside_fs(path: &Path, ancestor: &Path) -> bool {
    let resolved_path = resolve_path(path);
    let resolved_ancestor = resolve_path(ancestor);
    resolved_path == resolved_ancestor || resolved_path.starts_with(&resolved_ancestor)
}

/// Returns `true` if `path` is a symbolic link or (on Windows) an NTFS directory junction.
pub fn is_symlink_or_junction(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
            && std::fs::read_link(path).is_ok()
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posix_subpath_uses_forward_slashes() {
        let base = Path::new("/tmp/store");
        let target = base.join("db").join("postgres-schema");
        assert_eq!(
            posix_subpath(&target, base).as_deref(),
            Some("db/postgres-schema")
        );
    }

    #[test]
    fn posix_prefix_check_is_case_insensitive_and_boundary_aware() {
        assert!(posix_is_same_or_inside("DB/Postgres", "db"));
        assert!(posix_is_same_or_inside("db", "DB"));
        assert!(!posix_is_same_or_inside("db-extra/foo", "db"));
    }

    #[test]
    fn strips_windows_verbatim_prefixes() {
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\C:\Users\alice\proj"),
            r"C:\Users\alice\proj"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\UNC\server\share\proj"),
            r"\\server\share\proj"
        );
        assert_eq!(
            strip_windows_verbatim_prefix("/Users/alice/proj"),
            "/Users/alice/proj"
        );
    }
}
