pub mod check;
pub mod cli;
pub mod sync;

use crate::drift::core::artifact::{ArtifactFs, BackupClock};
use crate::drift::core::types::DriftPaths;

pub struct DriftDeps<'a> {
    pub fs: &'a dyn ArtifactFs,
    pub clock: &'a dyn BackupClock,
}

fn require_source(deps: &DriftDeps, paths: &DriftPaths, rel: &str) -> Result<(), String> {
    if paths.source.has_file(deps.fs, rel) {
        return Ok(());
    }
    Err(format!(
        "plugin source file not found: {}",
        paths.source.locate(rel)
    ))
}

fn scope_installed(deps: &DriftDeps, copies: &[String]) -> bool {
    copies.iter().any(|copy| deps.fs.exists(copy))
}
