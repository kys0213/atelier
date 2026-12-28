//! Keeps the tests away from the Orca that is installed on this computer. Each
//! test that can start `orca` asks here first which program that would be.
//! `#![allow(dead_code)]` because each test binary uses only a subset.
#![allow(dead_code)]

use crate::fake_command::is_fake;
use atelier::ade::core::facts::Files;
use atelier::config::core::key::Key;
use atelier::config::core::settings::Settings;
use atelier::shared::store::AtelierHome;
use atelier::sources::orca::{OrcaCli, APP_PATH, CALL_LIMIT};
use serde_json::json;
use std::fs;
use std::path::{Component, Path};
use std::process::Command;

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

/// Fails when `command` runs `atelier` in a way that would start an `orca`
/// outside `root`. The command has to have an environment of its own.
#[track_caller]
pub fn assert_command_inside(root: &Path, command: &Command) {
    let given = |name: &str| {
        let mut given = command.get_envs();
        let (_, value) = given.find(|(given, _)| *given == name)?;
        value.map(ToOwned::to_owned)
    };
    let home = given("HOME").expect("a HOME of the test");
    // Without a usable HOME it ends before it looks for `orca`.
    if let Ok(own) = AtelierHome::new(Some(home.clone())) {
        let config = Files::of(&own).config.read().ok().flatten();
        let settings = Settings::from_document(&config.unwrap_or_default());
        let configured = settings.map(|settings| settings.values(Key::OrcaPath));
        let orca = OrcaCli {
            configured: configured.unwrap_or_default().into_iter().next(),
            path: given("PATH"),
            app: APP_PATH.to_string(),
            folder: home.into(),
            limit: CALL_LIMIT,
        };
        assert_inside(root, &orca);
    }
}

/// Settings with which `atelier` finds no `orca` on any computer.
pub fn point_at_no_orca(home: &Path) {
    let folder = home.join(".atelier");
    fs::create_dir_all(&folder).unwrap();
    let settings = json!({"schema": 1, "paths": {"orca": home.join("no/orca")}});
    fs::write(folder.join("config.json"), settings.to_string()).unwrap();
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
