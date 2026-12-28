//! Keeps the tests away from the Orca that is installed on this computer. Each
//! test that can start `orca` asks here first which program that would be.
//! `#![allow(dead_code)]` because each test binary uses only a subset.
#![allow(dead_code)]

use crate::fake_command::is_fake;
use atelier::sources::orca::OrcaCli;
use std::fs;
use std::path::{Component, Path};

/// Fails when `orca` would start a program outside `root`.
#[track_caller]
pub fn assert_inside(root: &Path, orca: &OrcaCli) {
    if let Ok(program) = orca.program() {
        assert!(
            is_inside(root, &program),
            "{} is outside the test",
            program.display()
        );
    }
}

/// A program that does not exist also has to be inside.
fn is_inside(root: &Path, program: &Path) -> bool {
    let folder = program.parent().unwrap();
    match fs::canonicalize(folder) {
        Ok(folder) => {
            let is_ours = !program.is_symlink() || is_fake(program);
            folder.starts_with(fs::canonicalize(root).unwrap()) && is_ours
        }
        Err(_) => {
            let climbs = program
                .components()
                .any(|part| part == Component::ParentDir);
            program.starts_with(root) && !climbs
        }
    }
}
