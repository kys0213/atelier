//! Replacing a file that other programs also edit, such as Claude Code's
//! settings.

use crate::shared::store::{put, resolve, StoreError};
use std::fs;
use std::path::{Path, PathBuf};

/// Puts `after` in place of `before`, which is `None` when the file did not
/// exist. Keeps the file's permissions, and the link when `path` is one. There
/// is no lock: a lock file would stay behind in a folder that is not ours.
pub fn replace_file(path: &Path, before: Option<&str>, after: &str) -> Result<(), StoreError> {
    let target = target_of(path)?;
    replace_target(path, &target, before, after)
}

/// Makes a file with the permissions of `like`, or the usual ones when that is
/// not there. Fails when `path` exists.
pub fn create_file(path: &Path, like: &Path, content: &str) -> Result<(), StoreError> {
    let target = target_of(path)?;
    put_in_place(path, &target, None, content, like)
}

/// The file that `path` leads to, in a folder that is there.
fn target_of(path: &Path) -> Result<PathBuf, StoreError> {
    let io_error = |source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    };
    if let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(folder).map_err(io_error)?;
    }
    resolve(path).map_err(io_error)
}

fn replace_target(
    path: &Path,
    target: &Path,
    before: Option<&str>,
    after: &str,
) -> Result<(), StoreError> {
    put_in_place(path, target, before, after, target)
}

fn put_in_place(
    path: &Path,
    target: &Path,
    before: Option<&str>,
    after: &str,
    like: &Path,
) -> Result<(), StoreError> {
    put(
        &sibling(target, &format!(".atelier-tmp-{}", std::process::id())),
        path,
        target,
        before.map(str::as_bytes),
        after.as_bytes(),
        fs::metadata(like)
            .ok()
            .map(|metadata| metadata.permissions()),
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
    use std::os::unix::fs::symlink;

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

    /// `old.json` and `new.json`, and `settings.json` linked to the old one.
    fn linked(new: &str) -> (tempfile::TempDir, [PathBuf; 3]) {
        let folder = tempfile::TempDir::new().unwrap();
        let real = folder.path().canonicalize().unwrap();
        let paths = ["settings.json", "old.json", "new.json"].map(|name| real.join(name));
        fs::write(&paths[1], "same").unwrap();
        fs::write(&paths[2], new).unwrap();
        symlink(&paths[1], &paths[0]).unwrap();
        (folder, paths)
    }

    fn relink(link: &Path, target: &Path) {
        fs::remove_file(link).unwrap();
        symlink(target, link).unwrap();
    }

    #[test]
    fn a_link_moved_between_the_read_and_the_call_is_followed_or_refused() {
        let (_folder, [link, old, new]) = linked("same");
        relink(&link, &new);
        replace_file(&link, Some("same"), "ours").unwrap();
        assert_eq!(fs::read_to_string(&old).unwrap(), "same");
        assert_eq!(fs::read_to_string(&new).unwrap(), "ours");

        let (_folder, [link, old, new]) = linked("theirs");
        relink(&link, &new);
        let result = replace_file(&link, Some("same"), "ours");
        assert!(matches!(result, Err(StoreError::FileChanged { .. })));
        assert_eq!(fs::read_to_string(&old).unwrap(), "same");
        assert_eq!(fs::read_to_string(&new).unwrap(), "theirs");
    }

    #[test]
    fn a_link_moved_during_the_call_is_refused() {
        type Move = fn(&Path, &Path);
        let moves: [Move; 2] = [relink, |link, _| {
            fs::remove_file(link).unwrap();
            fs::write(link, "same").unwrap();
        }];
        for moved in moves {
            let (folder, [link, old, new]) = linked("same");
            let target = resolve(&link).unwrap();
            moved(&link, &new);
            let result = replace_target(&link, &target, Some("same"), "ours");
            assert!(matches!(result, Err(StoreError::FileChanged { .. })));
            for path in [&link, &old, &new] {
                assert_eq!(fs::read_to_string(path).unwrap(), "same");
            }
            assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 3);
        }
    }

    #[test]
    fn a_linked_folder_moved_during_the_call_is_refused() {
        let folder = tempfile::TempDir::new().unwrap();
        let [link, old, new] = [".claude", "old", "new"].map(|name| folder.path().join(name));
        for real in [&old, &new] {
            fs::create_dir(real).unwrap();
        }
        symlink(&old, &link).unwrap();
        let path = link.join("settings.json");
        for before in [None, Some("same")] {
            if let Some(before) = before {
                fs::write(old.join("settings.json"), before).unwrap();
                relink(&link, &old);
            }
            let target = resolve(&path).unwrap();
            relink(&link, &new);
            let result = replace_target(&path, &target, before, "ours");
            assert!(matches!(result, Err(StoreError::FileChanged { .. })));
            let kept = fs::read_to_string(old.join("settings.json")).ok();
            assert_eq!(kept.as_deref(), before);
            assert_eq!(fs::read_dir(&new).unwrap().count(), 0);
        }
    }
}
