use std::ffi::{CString, OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// A PATH value without its relative and empty entries, which name the current
/// folder and may lead to files that are not trusted. Give it to child
/// processes too: `#!/usr/bin/env` looks its interpreter up in PATH.
pub fn absolute_entries(path: &OsStr) -> OsString {
    std::env::join_paths(absolute_dirs(path)).expect("entries split from a PATH have no separator")
}

/// Finds `name` in the absolute entries of a PATH value.
pub fn find_executable(name: &str, path: &OsStr) -> Option<PathBuf> {
    absolute_dirs(path)
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable_file(candidate))
}

fn absolute_dirs(path: &OsStr) -> impl Iterator<Item = PathBuf> + '_ {
    std::env::split_paths(path).filter(|dir| dir.is_absolute())
}

fn is_executable_file(path: &Path) -> bool {
    // macOS may grant X_OK to root for a file that has no execute bit at all.
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        && may_execute(path)
}

fn may_execute(path: &Path) -> bool {
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `path` is a NUL-terminated string that outlives the call.
    unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    struct Dirs(tempfile::TempDir);

    impl Dirs {
        fn new() -> Self {
            let dirs = Self(tempfile::TempDir::new().unwrap());
            for dir in ["a", "b"] {
                std::fs::create_dir(dirs.at(dir)).unwrap();
            }
            dirs
        }

        fn at(&self, rel: &str) -> PathBuf {
            self.0.path().join(rel)
        }

        fn file(&self, rel: &str, mode: u32) {
            std::fs::write(self.at(rel), "").unwrap();
            std::fs::set_permissions(self.at(rel), std::fs::Permissions::from_mode(mode)).unwrap();
        }

        fn find(&self) -> Option<PathBuf> {
            let path = std::env::join_paths([self.at("a"), self.at("b")]).unwrap();
            find_executable("tool", &path)
        }
    }

    #[test]
    fn absolute_entries_keep_their_order_and_spelling() {
        for (path, expected) in [
            (".:/b/:/a:/b/", "/b/:/a:/b/"),
            (":/a//x::bin:../y:/c d:", "/a//x:/c d"),
            ("", ""),
            (".", ""),
        ] {
            assert_eq!(absolute_entries(OsStr::new(path)), expected, "{path:?}");
        }
    }

    #[test]
    fn the_first_entry_wins() {
        let dirs = Dirs::new();
        dirs.file("a/tool", 0o755);
        dirs.file("b/tool", 0o755);
        assert_eq!(dirs.find(), Some(dirs.at("a/tool")));
    }

    #[test]
    fn a_file_without_execute_permission_is_passed_over() {
        let dirs = Dirs::new();
        dirs.file("a/tool", 0o644);
        assert_eq!(dirs.find(), None);
        dirs.file("b/tool", 0o755);
        assert_eq!(dirs.find(), Some(dirs.at("b/tool")));
    }

    #[test]
    fn a_file_only_others_may_execute_is_passed_over_unless_root() {
        let dirs = Dirs::new();
        dirs.file("a/tool", 0o601);
        dirs.file("b/tool", 0o755);
        let id = std::process::Command::new("/usr/bin/id").arg("-u").output();
        let expected = match id.unwrap().stdout.as_slice() {
            b"0\n" => "a/tool",
            _ => "b/tool",
        };
        assert_eq!(dirs.find(), Some(dirs.at(expected)));
    }

    #[test]
    fn a_folder_and_a_broken_symlink_are_passed_over() {
        for make in [
            (|dirs: &Dirs| std::fs::create_dir(dirs.at("a/tool")).unwrap()) as fn(&Dirs),
            |dirs| symlink(dirs.at("missing"), dirs.at("a/tool")).unwrap(),
        ] {
            let dirs = Dirs::new();
            make(&dirs);
            dirs.file("b/tool", 0o755);
            assert_eq!(dirs.find(), Some(dirs.at("b/tool")));
        }
    }

    #[test]
    fn a_symlink_to_an_executable_is_found_under_its_own_path() {
        let dirs = Dirs::new();
        dirs.file("b/real", 0o755);
        symlink(dirs.at("b/real"), dirs.at("a/tool")).unwrap();
        assert_eq!(dirs.find(), Some(dirs.at("a/tool")));
    }
}
