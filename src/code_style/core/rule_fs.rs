//! The code-style subsystem's filesystem edge. It extends drift's
//! `ArtifactFs` instead of widening it, so drift keeps its own write semantics
//! (no parent creation) and its test doubles stay as they are, while the
//! verbatim-copy judgement drift already owns is reused unchanged.

use crate::code_style::core::obstacle::{Obstacle, Wanted};
use crate::drift::core::artifact::{ArtifactFs, RealArtifactFs};
use std::io::ErrorKind;
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirEntries {
    /// Regular files directly inside the directory, by name, sorted.
    pub files: Vec<String>,
    /// Subdirectories directly inside the directory, by name, sorted.
    pub dirs: Vec<String>,
    /// Symbolic links to nothing directly inside the directory, by name, sorted.
    pub broken_links: Vec<String>,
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
    fn remove_file(&self, path: &str) -> Result<(), String>;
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
            Err(error) => Obstacle::find(file, Wanted::File, &error).map_or(Ok(false), Err),
        }
    }

    fn has_dir(&self, path: &str) -> Result<bool, Obstacle> {
        let dir = Path::new(path);
        match std::fs::metadata(dir) {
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
                Err(e) if e.kind() == ErrorKind::NotFound => entries.broken_links.push(name),
                _ => {}
            }
        }
        entries.files.sort();
        entries.dirs.sort();
        entries.broken_links.sort();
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
}
