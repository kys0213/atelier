//! The code-style subsystem's filesystem edge. It extends drift's
//! `ArtifactFs` instead of widening it, so drift keeps its own write semantics
//! (no parent creation) and its test doubles stay as they are, while the
//! verbatim-copy judgement drift already owns is reused unchanged.

use crate::code_style::core::obstacle::{Obstacle, Wanted};
use crate::drift::core::artifact::{ArtifactFs, RealArtifactFs};
use crate::shared::access::{check_access, Access};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirEntries {
    /// Regular files directly inside the directory, by name, sorted.
    pub files: Vec<String>,
    /// Subdirectories directly inside the directory, by name, sorted.
    pub dirs: Vec<String>,
    /// Whatever else is directly inside the directory, such as a broken
    /// symbolic link or a pipe, by name, sorted.
    pub others: Vec<String>,
}

pub trait RuleTreeFs: ArtifactFs {
    /// `false` only when nothing is at `path`. What is there but cannot be
    /// read as a file is an error.
    fn has_file(&self, path: &str) -> Result<bool, Obstacle>;
    /// `has_file` for a folder.
    fn has_dir(&self, path: &str) -> Result<bool, Obstacle>;
    fn is_dir(&self, path: &str) -> bool;
    fn list_dir(&self, path: &str) -> Result<DirEntries, String>;
    /// Writes `content`, creating any missing parent directories first.
    fn write_creating_parents(&self, path: &str, content: &str) -> Result<(), String>;
    /// Removes a file, or a symbolic link and not what it leads to.
    fn remove_file(&self, path: &str) -> Result<(), String>;
    /// Where the symbolic link at `path` points, as it is written there.
    fn link_target(&self, path: &str) -> Option<String>;
    /// `path` with every symbolic link on it followed.
    fn real_path(&self, path: &str) -> Result<PathBuf, String>;
    /// Whether both paths lead to one folder, however they are written. `false`
    /// also when that cannot be found out.
    fn is_same_folder(&self, a: &Path, b: &Path) -> bool;
    /// Whether the file at `path` can be written, or for a folder whether
    /// files can be added and removed there. Writes nothing to find out.
    fn check_writable(&self, path: &str) -> std::io::Result<()>;
}

impl RuleTreeFs for RealArtifactFs {
    fn has_file(&self, path: &str) -> Result<bool, Obstacle> {
        let file = Path::new(path);
        let opened = std::fs::metadata(file).and_then(|found| {
            // Opening a pipe waits for its other end.
            if found.is_file() {
                std::fs::File::open(file)?;
            }
            Ok(found)
        });
        match opened {
            Ok(found) if found.is_file() => Ok(true),
            Ok(found) => Err(Obstacle::NotAFile {
                path: file.to_path_buf(),
                is_folder: found.is_dir(),
            }),
            Err(error) => Obstacle::find(file, Wanted::File, &error).map_or(Ok(false), Err),
        }
    }

    fn has_dir(&self, path: &str) -> Result<bool, Obstacle> {
        let dir = Path::new(path);
        let opened = std::fs::metadata(dir).and_then(|found| {
            if found.is_dir() {
                // Listing a folder and reaching what is in it are two permissions.
                std::fs::read_dir(dir)?;
                std::fs::metadata(dir.join("."))?;
            }
            Ok(found)
        });
        match opened {
            Ok(found) if found.is_dir() => Ok(true),
            Ok(_) => Err(Obstacle::NotAFolder(dir.to_path_buf())),
            Err(error) => Obstacle::find(dir, Wanted::Folder, &error).map_or(Ok(false), Err),
        }
    }

    fn is_dir(&self, path: &str) -> bool {
        Path::new(path).is_dir()
    }

    fn list_dir(&self, path: &str) -> Result<DirEntries, String> {
        let mut entries = DirEntries::default();
        for entry in std::fs::read_dir(path).map_err(|e| format!("{path}: {e}"))? {
            let entry = entry.map_err(|e| format!("{path}: {e}"))?;
            let name = entry.file_name().to_string_lossy().to_string();
            // `metadata` follows symlinks, so a linked rule file counts as a file.
            match std::fs::metadata(entry.path()) {
                Ok(meta) if meta.is_file() => entries.files.push(name),
                Ok(meta) if meta.is_dir() => entries.dirs.push(name),
                _ => entries.others.push(name),
            }
        }
        entries.files.sort();
        entries.dirs.sort();
        entries.others.sort();
        Ok(entries)
    }

    fn write_creating_parents(&self, path: &str, content: &str) -> Result<(), String> {
        if let Some(parent) = Path::new(path).parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        self.write(path, content)
    }

    fn remove_file(&self, path: &str) -> Result<(), String> {
        std::fs::remove_file(path).map_err(|e| format!("{path}: {e}"))
    }

    fn link_target(&self, path: &str) -> Option<String> {
        let target = std::fs::read_link(path).ok()?;
        Some(target.to_string_lossy().into_owned())
    }

    fn real_path(&self, path: &str) -> Result<PathBuf, String> {
        std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))
    }

    fn is_same_folder(&self, a: &Path, b: &Path) -> bool {
        let identity = |path| {
            let found = std::fs::metadata(path).ok()?;
            found.is_dir().then(|| (found.dev(), found.ino()))
        };
        identity(a).is_some_and(|folder| identity(b) == Some(folder))
    }

    fn check_writable(&self, path: &str) -> std::io::Result<()> {
        check_access(Path::new(path), Access::Write)
    }
}
