use std::ffi::{CString, OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const PATH_WHEN_UNSET: &str = "/usr/bin:/bin";

/// A program and the PATH to start it with. `#!/usr/bin/env` and the program
/// itself look other programs up in that PATH.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedCommand {
    pub program: PathBuf,
    pub path: OsString,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookupError {
    /// PATH is set, but every entry depends on the current folder.
    NoAbsoluteEntry,
    NotFound,
}

/// Looks `name` up in the absolute entries of a PATH value. The others depend
/// on the current folder, whose files may not be trusted. A `name` with a slash
/// is used as it is.
pub fn resolve_command(name: &str, path: Option<&OsStr>) -> Result<ResolvedCommand, LookupError> {
    let dirs: Vec<PathBuf> = absolute_dirs(path.unwrap_or(OsStr::new(PATH_WHEN_UNSET)));
    if dirs.is_empty() {
        return Err(LookupError::NoAbsoluteEntry);
    }
    let program = if name.contains('/') {
        PathBuf::from(name)
    } else {
        dirs.iter()
            .map(|dir| dir.join(name))
            .find(|candidate| is_executable_file(candidate))
            .ok_or(LookupError::NotFound)?
    };
    let path = std::env::join_paths(dirs).expect("entries split from a PATH have no separator");
    Ok(ResolvedCommand { program, path })
}

fn absolute_dirs(path: &OsStr) -> Vec<PathBuf> {
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .collect()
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
            match resolve_command("tool", Some(&path)) {
                Ok(command) => Some(command.program),
                Err(LookupError::NotFound) => None,
                Err(e) => panic!("{e:?}"),
            }
        }
    }

    #[test]
    fn absolute_entries_keep_their_order_and_spelling() {
        for (path, expected) in [
            (".:/b/:/a:/b/", "/b/:/a:/b/"),
            (":/a//x::bin:../y:/c d:", "/a//x:/c d"),
        ] {
            let command = resolve_command("./tool", Some(OsStr::new(path))).unwrap();
            assert_eq!(command.path, expected, "{path:?}");
            assert_eq!(command.program, Path::new("./tool"));
        }
    }

    #[test]
    fn a_path_without_an_absolute_entry_resolves_nothing() {
        for path in ["", ".", ":", "bin:../x"] {
            for name in ["tool", "/bin/sh"] {
                assert_eq!(
                    resolve_command(name, Some(OsStr::new(path))),
                    Err(LookupError::NoAbsoluteEntry),
                    "{path:?} {name}"
                );
            }
        }
    }

    #[test]
    fn an_unset_path_means_the_system_folders() {
        let command = resolve_command("sh", None).unwrap();
        assert_eq!(command.path, "/usr/bin:/bin");
        assert!(["/usr/bin/sh", "/bin/sh"]
            .map(Path::new)
            .contains(&&*command.program));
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
