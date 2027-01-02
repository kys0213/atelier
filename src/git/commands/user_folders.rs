//! Where the settings of the user are.

use crate::git::commands::hook::settings_path;
use std::ffi::{OsStr, OsString};
use std::path::Path;

pub struct UserFolders {
    /// The environment variable `HOME`.
    pub home: Option<OsString>,
    /// The environment variable `CLAUDE_CONFIG_DIR`.
    pub claude_config_dir: Option<OsString>,
}

impl UserFolders {
    pub fn from_env() -> Self {
        UserFolders {
            home: std::env::var_os("HOME"),
            claude_config_dir: std::env::var_os("CLAUDE_CONFIG_DIR"),
        }
    }

    fn home(&self) -> Option<&str> {
        self.home.as_deref().and_then(OsStr::to_str)
    }

    fn config_dir(&self) -> Option<&OsStr> {
        self.claude_config_dir
            .as_deref()
            .filter(|folder| !folder.is_empty())
    }

    /// The settings file unless `CLAUDE_CONFIG_DIR` is set.
    pub fn usual_settings(&self) -> Result<String, String> {
        self.home()
            .map(settings_path)
            .ok_or_else(|| "환경 변수 HOME 이 없거나 UTF-8 이 아닙니다".to_string())
    }

    /// The settings file Claude Code reads.
    pub fn settings(&self) -> Result<String, String> {
        let Some(folder) = self.config_dir() else {
            return self.usual_settings();
        };
        match folder.to_str() {
            Some(folder) if Path::new(folder).is_absolute() => {
                let file = Path::new(folder).join("settings.json");
                Ok(file.to_string_lossy().into())
            }
            _ => Err(format!(
                "환경 변수 CLAUDE_CONFIG_DIR 가 UTF-8 로 적은 절대 경로가 아니라서 개인 설정의 위치를 정할 수 없습니다: {}\n\
                 상대 경로는 실행한 위치에 따라 다른 폴더를 가리키고, 따옴표 안의 `~` 는 홈 폴더로 바뀌지 않습니다. 절대 경로로 정하고 다시 실행하세요.",
                folder.to_string_lossy()
            )),
        }
    }

    /// What to tell when the settings of `project_dir` are the usual file of the
    /// user and Claude Code reads another one.
    pub fn unread_settings_warning(&self, project_dir: &str) -> Option<String> {
        let config_dir = self.config_dir()?;
        let home = self.home().filter(|home| is_same_file(project_dir, home))?;
        let usual = settings_path(home);
        let reason = match self.settings() {
            Ok(read) => {
                let usual_dir = format!("{home}/.claude");
                if is_same_file(&read, &usual) || is_same_file(config_dir.to_str()?, &usual_dir) {
                    return None;
                }
                format!("환경 변수 CLAUDE_CONFIG_DIR 이 있어서 Claude Code 는 개인 설정을 {read} 에서 읽으므로, 그 폴더에는 적용되지 않습니다. 그 파일은 편집기로 고치세요.")
            }
            Err(_) => format!(
                "환경 변수 CLAUDE_CONFIG_DIR 이 UTF-8 로 적은 절대 경로가 아니라서({}) Claude Code 가 읽는 개인 설정의 위치를 정할 수 없습니다. 그 폴더에는 적용되지 않습니다. 절대 경로로 바꾸고, 그 폴더의 settings.json 은 편집기로 고치세요.",
                config_dir.to_string_lossy().escape_debug()
            ),
        };
        Some(format!("이 명령이 다루는 파일은 {usual} 입니다. {reason}"))
    }
}

/// Whether both lead to one file or folder, also through links.
pub fn is_same_file(one: &str, other: &str) -> bool {
    let real = |path: &str| std::fs::canonicalize(path).ok();
    Path::new(one) == Path::new(other) || real(one).is_some_and(|one| real(other) == Some(one))
}
