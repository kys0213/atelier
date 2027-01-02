//! What Claude Code says about the plugins of the user.

use crate::plugins::core::folder::PluginFiles;
use crate::shared::executable::{LookupError, ResolvedCommand};
use crate::status::core::claude_cli::{ClaudeCli, ListError, PluginList as _, LIST_TIMEOUT};
use crate::status::core::old_plugin::PLUGIN_ID;
use serde_json::Value;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::os::unix::fs::{symlink, DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const NEW_ID: &str = "atelier@skills-dir";

pub trait ClaudeCode {
    /// Raw stdout of `claude plugin list --json`, outside of any project.
    /// `config_dir` takes the place of the folder with the settings.
    fn list(&self, config_dir: Option<&Path>) -> Result<Vec<u8>, ListError>;
}

pub struct RealClaudeCode {
    pub command: Result<ResolvedCommand, LookupError>,
}

impl ClaudeCode for RealClaudeCode {
    fn list(&self, config_dir: Option<&Path>) -> Result<Vec<u8>, ListError> {
        let command = self.command.clone().map_err(|error| match error {
            LookupError::NoAbsoluteEntry => ListError::NoAbsolutePathEntry,
            LookupError::NotFound => ListError::ClaudeNotFound,
        })?;
        ClaudeCli::new(command, LIST_TIMEOUT)
            .in_folder(PathBuf::from("/"))
            .with_config_dir(config_dir.map(Path::to_path_buf))
            .read()
    }
}

/// The plugins named `atelier` that apply to every project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plugins {
    /// The ID of each from a marketplace, turned off or not. Claude Code then
    /// does not load the one in the skills folder.
    pub from_marketplaces: Vec<String>,
    /// The one in the skills folder.
    pub own: Option<Own>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Own {
    On,
    Off,
    /// Why some of it is not loaded.
    Broken(String),
}

impl Plugins {
    pub fn has_old(&self) -> bool {
        self.from_marketplaces.iter().any(|id| id == PLUGIN_ID)
    }

    fn parse(output: &[u8]) -> Option<Self> {
        let mut plugins = Plugins::default();
        for entry in serde_json::from_slice::<Vec<Value>>(output).ok()? {
            let id = entry.get("id")?.as_str()?;
            if !id.starts_with("atelier@") {
                continue;
            }
            let scope = entry.get("scope")?.as_str()?;
            let is_on = entry.get("enabled")?.as_bool()?;
            if id == NEW_ID {
                let errors = match &entry["errors"] {
                    Value::Null => &[][..],
                    Value::Array(errors) => errors,
                    other => std::slice::from_ref(other),
                };
                let errors = errors.iter();
                let errors: Vec<String> = errors
                    .map(|error| error.as_str().map_or(error.to_string(), str::to_string))
                    .collect();
                plugins.own = Some(match (errors.is_empty(), is_on) {
                    (false, _) => Own::Broken(errors.join(", ")),
                    (true, true) => Own::On,
                    (true, false) => Own::Off,
                });
            } else if !["project", "local"].contains(&scope) {
                plugins.from_marketplaces.push(id.to_string());
            }
        }
        Some(plugins)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listed {
    Plugins(Plugins),
    /// There is no `claude` to ask.
    NoClaude(String),
    Failed(String),
}

impl Listed {
    pub fn by(claude: &dyn ClaudeCode, config_dir: Option<&Path>) -> Self {
        match claude.list(config_dir) {
            Ok(output) => match Plugins::parse(&output) {
                Some(plugins) => Listed::Plugins(plugins),
                None => Listed::Failed(
                    "`claude plugin list --json`의 출력을 해석할 수 없습니다".to_string(),
                ),
            },
            Err(error @ (ListError::ClaudeNotFound | ListError::NoAbsolutePathEntry)) => {
                Listed::NoClaude(error.to_string())
            }
            Err(error) => Listed::Failed(error.to_string()),
        }
    }
}

/// Lets Claude Code load `files` with settings that are thrown away.
pub fn check_loads(claude: &dyn ClaudeCode, files: &PluginFiles) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("임시 폴더를 만들지 못했습니다: {error}");
    let trial = TrialFolder::new().map_err(failed)?;
    let (plugin, config_dir) = (trial.0.join("plugin"), trial.0.join("config"));
    write_folder(&plugin, files).map_err(failed)?;
    fs::create_dir_all(config_dir.join("skills")).map_err(failed)?;
    symlink(&plugin, config_dir.join("skills/atelier")).map_err(failed)?;
    match Listed::by(claude, Some(&config_dir)) {
        Listed::Plugins(Plugins {
            own: Some(Own::On), ..
        }) => Ok(()),
        Listed::Plugins(Plugins {
            own: Some(Own::Broken(why)),
            ..
        }) => Err(format!(
            "Claude Code가 스킬 폴더의 플러그인을 온전히 로드하지 못합니다: {why}"
        )),
        Listed::Plugins(_) => Err(
            "이 Claude Code는 스킬 폴더의 플러그인을 로드하지 않습니다. Claude Code를 업데이트하세요. 조직의 관리 설정이 막았을 수도 있습니다"
                .to_string(),
        ),
        Listed::NoClaude(why) | Listed::Failed(why) => Err(why),
    }
}

/// Scripts can be run.
pub fn write_folder(path: &Path, files: &PluginFiles) -> std::io::Result<()> {
    for (rel, content) in files.iter() {
        let file = path.join(rel);
        fs::create_dir_all(file.parent().unwrap_or(path))?;
        let mode = match content.starts_with("#!") {
            true => 0o777,
            false => 0o666,
        };
        let options = &mut OpenOptions::new();
        let options = options.write(true).create_new(true).mode(mode);
        options.open(file)?.write_all(content.as_bytes())?;
    }
    Ok(())
}

/// Removed when it is dropped.
struct TrialFolder(PathBuf);

impl TrialFolder {
    fn new() -> std::io::Result<Self> {
        loop {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let nanos = now.unwrap_or_default().as_nanos();
            let name = format!("atelier-{}-{nanos}", std::process::id());
            let path = std::env::temp_dir().join(name);
            match DirBuilder::new().mode(0o700).create(&path) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                created => return created.map(|()| TrialFolder(path)),
            }
        }
    }
}

impl Drop for TrialFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
