//! The code-style subsystem's filesystem edge. It extends drift's
//! `ArtifactFs` instead of widening it, so drift keeps its own write semantics
//! (no parent creation) and its test doubles stay as they are, while the
//! verbatim-copy judgement drift already owns is reused unchanged.

use crate::code_style::core::obstacle::Obstacle;
use crate::drift::core::artifact::{ArtifactFs, RealArtifactFs};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirEntries {
    /// Regular files directly inside the directory, by name, sorted.
    pub files: Vec<String>,
    /// Subdirectories directly inside the directory, by name, sorted.
    pub dirs: Vec<String>,
}

pub trait RuleTreeFs: ArtifactFs {
    /// `false` only when nothing is at `path`. What is there but cannot be
    /// read as a file is an error.
    fn has_file(&self, path: &str) -> Result<bool, Obstacle>;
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
}

impl RuleTreeFs for RealArtifactFs {
    fn has_file(&self, path: &str) -> Result<bool, Obstacle> {
        let file = Path::new(path);
        let opened = std::fs::metadata(file).and_then(|found| {
            // Opening a pipe waits for its other end.
            if found.is_file() {
                std::fs::File::open(file).map(|_| true)
            } else {
                Ok(false)
            }
        });
        match opened {
            Ok(true) => Ok(true),
            Ok(false) => Err(Obstacle::NotAFile(file.to_path_buf())),
            Err(error) => Obstacle::find(file, &error).map_or(Ok(false), Err),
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
                _ => {}
            }
        }
        entries.files.sort();
        entries.dirs.sort();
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
}
