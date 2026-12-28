use crate::ade::core::facts::Files;
use crate::config::core::key::Key;
use crate::config::core::settings::Settings;
use crate::shared::store::AtelierHome;
use crate::sources::orca::{OrcaCli, APP_PATH};
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

/// The variables that make `orca` answer for another computer.
/// `ORCA_ENVIRONMENT=local` is this one.
pub fn points_elsewhere() -> Vec<&'static str> {
    let given = |name: &&str| match std::env::var_os(name) {
        Some(value) if *name == "ORCA_ENVIRONMENT" => !value.is_empty() && value != "local",
        Some(value) => !value.is_empty(),
        None => false,
    };
    let names = ["ORCA_ENVIRONMENT", "ORCA_PAIRING_CODE"];
    names.into_iter().filter(given).collect()
}

/// Where the files are and the programs run.
pub struct Place {
    pub home: PathBuf,
    pub files: Files,
    /// An existing folder.
    pub folder: PathBuf,
    pub path: Option<OsString>,
}

impl Place {
    pub fn new(own: &AtelierHome, home: PathBuf, path: Option<OsString>) -> Self {
        let folder = own.folder();
        Place {
            files: Files::of(own),
            folder: if folder.is_dir() { folder } else { &home }.to_path_buf(),
            home,
            path,
        }
    }

    /// `None` also for settings with mistakes: the command tells about them
    /// before it starts a program.
    pub fn configured(&self, key: Key) -> Option<String> {
        let document = self.files.config.read().ok().flatten().unwrap_or_default();
        let settings = Settings::from_document(&document).ok()?;
        settings.values(key).into_iter().next()
    }

    pub fn orca(&self, limit: Duration) -> OrcaCli {
        OrcaCli {
            configured: self.configured(Key::OrcaPath),
            path: self.path.clone(),
            app: APP_PATH.to_string(),
            folder: self.folder.clone(),
            limit,
        }
    }
}
