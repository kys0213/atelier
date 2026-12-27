//! The atelier that registered guards start.

use crate::shared::shell::exec;
use std::ffi::OsString;
use std::path::PathBuf;

pub trait InstalledCli {
    /// Why the installed atelier does not run.
    fn check(&self) -> Result<(), String>;
}

pub struct RealInstalledCli {
    home: PathBuf,
}

impl RealInstalledCli {
    pub fn new(home: Option<OsString>) -> Self {
        RealInstalledCli {
            home: home.unwrap_or_default().into(),
        }
    }
}

impl InstalledCli for RealInstalledCli {
    fn check(&self) -> Result<(), String> {
        let program = self.home.join(".local/bin/atelier");
        if !program.is_file() {
            return Err("파일이 없습니다".to_string());
        }
        let result = exec(&[&program.to_string_lossy(), "--version"], None);
        match result.exit_code {
            0 => Ok(()),
            _ if result.stderr.is_empty() => Err("오류 없이 실패했습니다".to_string()),
            _ => Err(result.stderr),
        }
    }
}
