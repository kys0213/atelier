//! The atelier that registered guards start.

use crate::shared::shell::exec;
use std::ffi::OsString;
use std::path::PathBuf;

pub trait InstalledCli {
    /// Why the installed atelier does not run.
    fn check(&self) -> Result<(), String>;
}

pub struct RealInstalledCli {
    /// `None` when the folder would depend on where atelier was started.
    home: Option<PathBuf>,
}

impl RealInstalledCli {
    pub fn new(home: Option<OsString>) -> Self {
        RealInstalledCli {
            home: home.map(PathBuf::from).filter(|home| home.is_absolute()),
        }
    }
}

impl InstalledCli for RealInstalledCli {
    fn check(&self) -> Result<(), String> {
        let Some(home) = &self.home else {
            return Err(
                "환경 변수 HOME 이 없거나 절대 경로가 아닙니다. 홈 폴더의 절대 경로로 정하고 다시 실행하세요"
                    .to_string(),
            );
        };
        let program = home.join(".local/bin/atelier");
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
