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
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const NEW_ID: &str = "atelier@skills-dir";
pub const OLD_REPOSITORY: &str = "kys0213/kys-claude-plugin";
const MARKETPLACES: [&str; 4] = ["plugin", "marketplace", "list", "--json"];
/// An installation can download the marketplace.
const CHANGE_TIMEOUT: Duration = Duration::from_secs(120);

pub trait ClaudeCode {
    /// Raw stdout of `claude plugin list --json`, outside of any project.
    /// `config_dir` takes the place of the folder with the settings.
    fn list(&self, config_dir: Option<&Path>) -> Result<Vec<u8>, ListError>;
    /// Raw stdout of `claude plugin marketplace list --json`.
    fn marketplaces(&self) -> Result<Vec<u8>, ListError>;
    /// Removes the plugin `id` from the settings of the user.
    fn uninstall(&self, id: &str) -> Result<(), ListError>;
    /// `arguments` are those of `claude plugin install`.
    fn install(&self, arguments: &[&str]) -> Result<(), ListError>;
}

pub struct RealClaudeCode {
    pub command: Result<ResolvedCommand, LookupError>,
}

impl RealClaudeCode {
    fn cli(&self, timeout: Duration) -> Result<ClaudeCli, ListError> {
        let command = self.command.clone().map_err(|error| match error {
            LookupError::NoAbsoluteEntry => ListError::NoAbsolutePathEntry,
            LookupError::NotFound => ListError::ClaudeNotFound,
        })?;
        Ok(ClaudeCli::new(command, timeout).in_folder(PathBuf::from("/")))
    }
}

impl ClaudeCode for RealClaudeCode {
    fn list(&self, config_dir: Option<&Path>) -> Result<Vec<u8>, ListError> {
        let cli = self.cli(LIST_TIMEOUT)?;
        cli.with_config_dir(config_dir.map(Path::to_path_buf))
            .read()
    }

    fn marketplaces(&self) -> Result<Vec<u8>, ListError> {
        self.cli(LIST_TIMEOUT)?.ask(&MARKETPLACES)
    }

    fn uninstall(&self, id: &str) -> Result<(), ListError> {
        let arguments = ["plugin", "uninstall", id, "--scope", "user"];
        self.cli(CHANGE_TIMEOUT)?.change(&arguments)
    }

    fn install(&self, arguments: &[&str]) -> Result<(), ListError> {
        let arguments = [&["plugin", "install"], arguments].concat();
        self.cli(CHANGE_TIMEOUT)?.change(&arguments)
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
    /// The old plugin in the settings of the user.
    pub old: Option<OldPlugin>,
    /// The old plugin in the settings of repositories.
    pub old_in_folders: Vec<InFolder>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldPlugin {
    pub version: String,
    /// Also `false` when it is turned on but not loaded.
    pub is_on: bool,
    /// Why some of it is not loaded.
    pub error: Option<String>,
    /// The folder with its files.
    pub folder: Option<String>,
}

impl OldPlugin {
    /// Why it is not what Claude Code loads.
    pub fn problem(&self) -> Option<String> {
        match &self.error {
            Some(why) => Some(format!(
                "Claude Code가 {PLUGIN_ID} 을 온전히 로드하지 못했습니다 ({why})"
            )),
            None if !self.is_on => Some(format!("{PLUGIN_ID} 이 꺼져 있습니다")),
            None => None,
        }
    }
}

/// What the user can run without atelier.
pub fn old_removal_command() -> String {
    format!("claude plugin uninstall {PLUGIN_ID} --scope user")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InFolder {
    pub scope: String,
    pub folder: Option<String>,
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

    /// The ones from a marketplace that cannot be replaced.
    pub fn others(&self) -> Vec<&str> {
        let mut others: Vec<&str> = self.from_marketplaces.iter().map(String::as_str).collect();
        if self.old.is_some() {
            let own = others.iter().position(|id| *id == PLUGIN_ID);
            own.map(|own| others.remove(own));
        }
        others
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
            let error = load_error(&entry);
            if id == NEW_ID {
                plugins.own = Some(match (error, is_on) {
                    (Some(why), _) => Own::Broken(why),
                    (None, true) => Own::On,
                    (None, false) => Own::Off,
                });
                continue;
            }
            let text = |key: &str| entry[key].as_str().map(str::to_string);
            let is_old = id == PLUGIN_ID;
            if ["project", "local"].contains(&scope) {
                if is_old {
                    plugins.old_in_folders.push(InFolder {
                        scope: scope.to_string(),
                        folder: text("projectPath"),
                    });
                }
                continue;
            }
            plugins.from_marketplaces.push(id.to_string());
            if is_old && scope == "user" {
                plugins.old = Some(OldPlugin {
                    version: text("version").unwrap_or_default(),
                    is_on: is_on && error.is_none(),
                    error,
                    folder: text("installPath"),
                });
            }
        }
        Some(plugins)
    }
}

fn load_error(entry: &Value) -> Option<String> {
    let errors = match &entry["errors"] {
        Value::Null => &[][..],
        Value::Array(errors) => errors,
        other => std::slice::from_ref(other),
    };
    let errors = errors.iter();
    let errors: Vec<String> = errors
        .map(|error| error.as_str().map_or(error.to_string(), str::to_string))
        .collect();
    (!errors.is_empty()).then(|| errors.join(", "))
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

/// The settings of a repository that turn the old plugin on or off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldNamed {
    pub files: Vec<PathBuf>,
    pub effect: Effect,
}

/// What a session in the repository does with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    OldRuns,
    NothingLoads,
    /// The old plugin is not installed there. `claude plugin list` has the
    /// skills as not loaded, and a session can load them.
    NotInstalled,
}

impl Plugins {
    /// `None` when the repository around `folder` does not name the old plugin.
    pub fn old_named_around(&self, folder: &Path, config_dir: &Path) -> Option<OldNamed> {
        let root = folder.ancestors().find(|it| it.join(".git").exists());
        let root = root.unwrap_or(folder);
        let folders = || folder.ancestors().take_while(|it| it.starts_with(root));
        let inside = folders().map(|it| it.join(".claude"));
        let inside = inside.filter(|it| it != config_dir);
        // The first one wins in Claude Code.
        let names = ["settings.local.json", "settings.json"];
        let files = inside.flat_map(|it| names.map(|name| it.join(name)));
        let named: Vec<(PathBuf, bool)> = files
            .filter_map(|file| {
                let text = fs::read_to_string(&file).ok()?;
                let settings: Value = serde_json::from_str(&text).ok()?;
                let is_on = settings["enabledPlugins"].get(PLUGIN_ID)?.as_bool()?;
                Some((file, is_on))
            })
            .collect();
        let (_, is_on) = named.first()?;
        let is_here = |plugin: &InFolder| {
            let installed = plugin.folder.as_deref().map(fs::canonicalize);
            installed.is_some_and(|installed| {
                installed.is_ok_and(|installed| {
                    folders().any(|it| fs::canonicalize(it).is_ok_and(|it| it == installed))
                })
            })
        };
        let is_installed = self.has_old() || self.old_in_folders.iter().any(is_here);
        let effect = match (is_installed, is_on) {
            (false, _) => Effect::NotInstalled,
            (true, true) => Effect::OldRuns,
            (true, false) => Effect::NothingLoads,
        };
        let files = named.into_iter().map(|(file, _)| file).collect();
        Some(OldNamed { files, effect })
    }
}

/// The folder of the old marketplace. An error tells how to get it.
pub fn old_marketplace(claude: &dyn ClaudeCode) -> Result<String, String> {
    let output = claude.marketplaces();
    let output = output.map_err(|error| error.told(&MARKETPLACES))?;
    let listed: Vec<Value> = serde_json::from_slice(&output)
        .map_err(|_| "`claude plugin marketplace list --json`의 출력을 해석할 수 없습니다")?;
    let (_, name) = PLUGIN_ID.split_once('@').unwrap_or_default();
    let found = listed.iter().find(|market| market["name"] == name);
    let folder = found.and_then(|market| market["installLocation"].as_str());
    let (gone, way_out) = match (folder, found) {
        (Some(folder), _) if Path::new(folder).is_dir() => return Ok(folder.to_string()),
        (_, Some(_)) => (
            "의 폴더가",
            format!("받으세요: claude plugin marketplace update {name}"),
        ),
        (_, None) => (
            "가",
            format!("더하세요: claude plugin marketplace add {OLD_REPOSITORY}"),
        ),
    };
    Err(format!(
        "마켓플레이스 {name} {gone} 없어서, 옮기다 실패하면 옛 플러그인을 다시 설치할 수 없습니다. 먼저 {way_out}"
    ))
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
