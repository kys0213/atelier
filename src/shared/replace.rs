//! Replacing a file that other programs also edit, such as Claude Code's
//! settings.

use crate::shared::store::{put, StoreError};
use std::fs;
use std::path::{Path, PathBuf};

/// Puts `after` in place of `before`, which is `None` when the file did not
/// exist. Keeps the file's permissions, and the link when `path` is one. There
/// is no lock: a lock file would stay behind in a folder that is not ours.
pub fn replace_file(path: &Path, before: Option<&str>, after: &str) -> Result<(), StoreError> {
    let io_error = |source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    };
    let existing = fs::metadata(path).ok();
    let target = match existing {
        Some(_) => fs::canonicalize(path).map_err(io_error)?,
        None => path.to_path_buf(),
    };
    if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(io_error)?;
    }
    put(
        &sibling(&target, &format!(".atelier-tmp-{}", std::process::id())),
        &target,
        before.map(str::as_bytes),
        after.as_bytes(),
        existing.map(|metadata| metadata.permissions()),
    )
}

pub fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::TempDir::new().unwrap();
        let path = folder.path().join("settings.json");
        (folder, path)
    }

    fn assert_only(folder: &tempfile::TempDir, path: &Path, content: &str) {
        assert_eq!(fs::read_to_string(path).unwrap(), content);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_file_changed_after_it_was_read_is_kept() {
        let (folder, path) = folder();
        fs::write(&path, "theirs").unwrap();
        for before in [Some("read earlier"), None] {
            let result = replace_file(&path, before, "ours");
            assert!(matches!(result, Err(StoreError::FileChanged { .. })));
            assert_only(&folder, &path, "theirs");
        }
    }

    #[test]
    fn a_file_deleted_after_it_was_read_stays_deleted() {
        let (folder, path) = folder();
        assert!(replace_file(&path, Some("read earlier"), "ours").is_err());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn what_a_killed_process_left_does_not_block_the_next_write() {
        let (folder, path) = folder();
        fs::write(&path, "old").unwrap();
        fs::write(
            sibling(&path, &format!(".atelier-tmp-{}", std::process::id())),
            "half of a longer content",
        )
        .unwrap();
        replace_file(&path, Some("old"), "new").unwrap();
        assert_only(&folder, &path, "new");
    }
}
