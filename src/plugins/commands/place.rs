//! Where the files are, and what the commands use outside of them.

use crate::ade::core::facts::Files;
use crate::drift::core::artifact::{create_backup_clock, LocalClock};
use crate::git::commands::user_folders::{is_same_file, UserFolders};
use crate::git::core::installed_cli::{InstalledCli, RealInstalledCli};
use crate::plugins::core::apply::{Disk, RealDisk};
use crate::plugins::core::claude::{ClaudeCode, RealClaudeCode};
use crate::plugins::core::layout::Layout;
use crate::plugins::core::plan::UNINSTALL;
use crate::plugins::core::record::{self, Record};
use crate::shared::executable::resolve_command;
use crate::shared::store::{AtelierHome, Document, Lock, StoreError, LOCK_WAIT};
use std::path::{Path, PathBuf};

pub struct Tools<'a> {
    pub layout: &'a Layout,
    pub document: &'a Document,
    pub claude: &'a dyn ClaudeCode,
    pub cli: &'a dyn InstalledCli,
    pub disk: &'a dyn Disk,
    /// Where the command runs.
    pub folder: &'a Path,
}

impl Tools<'_> {
    /// An error tells why what was installed is unknown.
    pub fn record(&self) -> Result<Option<Record>, String> {
        let record = record::read(self.document)?;
        match record {
            Some(record) if !self.is_for(&record) => {
                let way_out = match record.is_removed {
                    true => format!("제거하고 남은 것이 있습니다. 환경 변수 CLAUDE_CONFIG_DIR를 설치할 때와 같게 하고 제거를 마치세요: {UNINSTALL}"),
                    false => "환경 변수 CLAUDE_CONFIG_DIR를 설치할 때와 같게 하고 다시 실행하세요".to_string(),
                };
                Err(format!(
                    "설정 폴더가 설치할 때와 다릅니다. 설치한 폴더: {}, 지금 폴더: {}. {way_out}",
                    record.config_dir,
                    self.layout.config_dir().display()
                ))
            }
            record => Ok(record),
        }
    }

    pub fn new_record(&self) -> Record {
        Record::new(self.layout.config_dir().to_string_lossy().into_owned())
    }

    fn is_for(&self, record: &Record) -> bool {
        let config_dir = self.layout.config_dir().to_string_lossy();
        is_same_file(&config_dir, &record.config_dir)
    }
}

/// An error tells which environment variable is wrong.
pub fn layout(home: &AtelierHome, user: &UserFolders) -> Result<Layout, String> {
    let settings = PathBuf::from(user.settings()?);
    let config_dir = settings.parent().unwrap_or(Path::new("/"));
    Ok(Layout::at(home.folder(), config_dir))
}

/// What the commands use on this computer.
pub struct Place {
    pub layout: Layout,
    document: Document,
    claude: RealClaudeCode,
    cli: RealInstalledCli,
    clock: LocalClock,
    folder: PathBuf,
}

impl Place {
    /// An error tells which environment variable is wrong.
    pub fn new(home: &AtelierHome) -> Result<Self, String> {
        let path = std::env::var_os("PATH");
        Ok(Place {
            layout: layout(home, &UserFolders::from_env())?,
            document: Files::of(home).record,
            claude: RealClaudeCode {
                command: resolve_command("claude", path.as_deref()),
            },
            cli: RealInstalledCli::new(std::env::var_os("HOME")),
            clock: create_backup_clock(),
            folder: std::env::current_dir().unwrap_or_default(),
        })
    }

    pub fn with<T>(&self, act: impl FnOnce(&Tools) -> T) -> T {
        let disk = RealDisk {
            document: &self.document,
            clock: &self.clock,
        };
        act(&Tools {
            layout: &self.layout,
            document: &self.document,
            claude: &self.claude,
            cli: &self.cli,
            disk: &disk,
            folder: &self.folder,
        })
    }
}

/// Taken where a command starts and nowhere else: a second one in the same
/// process waits for the first.
pub fn lock(home: &AtelierHome) -> Result<Lock, StoreError> {
    home.lock("plugins", LOCK_WAIT)
}
