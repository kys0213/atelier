use crate::status::core::claude_cli::{ListError, PluginList};
use crate::status::core::semver::Version;
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;

pub const PLUGIN_ID: &str = "atelier@kys-claude-plugin";

/// The first plugin version whose install script leaves a newer CLI in place.
pub const MINIMUM_VERSION: &str = "0.68.1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OldPluginStatus {
    NotInstalled,
    UpToDate,
    Outdated(Vec<InstalledPlugin>),
    Unverified(UnverifiedReason),
}

impl OldPluginStatus {
    /// `None` when it is unknown.
    pub fn is_installed(&self) -> Option<bool> {
        match self {
            OldPluginStatus::NotInstalled => Some(false),
            OldPluginStatus::UpToDate
            | OldPluginStatus::Outdated(_)
            | OldPluginStatus::Unverified(UnverifiedReason::UnreadableVersion(_)) => Some(true),
            OldPluginStatus::Unverified(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnverifiedReason {
    List(ListError),
    UnrecognizedOutput,
    UnreadableVersion(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPlugin {
    pub scope: Scope,
    pub version: String,
    /// Absolute. `None` when the scope has no folder or the list does not name one.
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    User,
    Project,
    Local,
    Managed,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::User => "user",
            Scope::Project => "project",
            Scope::Local => "local",
            Scope::Managed => "managed",
        }
    }

    pub fn is_folder_bound(self) -> bool {
        match self {
            Scope::Project | Scope::Local => true,
            Scope::User | Scope::Managed => false,
        }
    }
}

pub struct OldPluginCheck<'a> {
    plugins: &'a dyn PluginList,
}

impl<'a> OldPluginCheck<'a> {
    pub fn new(plugins: &'a dyn PluginList) -> Self {
        Self { plugins }
    }

    pub fn run(&self) -> OldPluginStatus {
        match self.plugins.read() {
            Ok(output) => judge(&output),
            Err(error) => OldPluginStatus::Unverified(UnverifiedReason::List(error)),
        }
    }
}

#[derive(Deserialize)]
struct ListedId {
    id: String,
}

#[derive(Deserialize)]
struct ListedPlugin {
    #[serde(default)]
    version: Value,
    scope: Scope,
    #[serde(default, rename = "projectPath")]
    project_path: Value,
}

impl ListedPlugin {
    fn folder(&self) -> Option<String> {
        self.project_path
            .as_str()
            .filter(|path| self.scope.is_folder_bound() && Path::new(path).is_absolute())
            .map(str::to_string)
    }
}

enum Entry {
    OtherPlugin,
    Current,
    Old(InstalledPlugin),
}

fn judge(output: &[u8]) -> OldPluginStatus {
    let Ok(entries) = serde_json::from_slice::<Vec<Value>>(output) else {
        return OldPluginStatus::Unverified(UnverifiedReason::UnrecognizedOutput);
    };
    let minimum: Version = MINIMUM_VERSION
        .parse()
        .expect("the minimum version is valid");

    let mut old = Vec::new();
    let mut unverified = None;
    let mut installed = false;
    for entry in &entries {
        match read_entry(entry, &minimum) {
            Ok(Entry::OtherPlugin) => {}
            Ok(Entry::Current) => installed = true,
            Ok(Entry::Old(plugin)) => old.push(plugin),
            Err(reason) => unverified = unverified.or(Some(reason)),
        }
    }

    if !old.is_empty() {
        OldPluginStatus::Outdated(old)
    } else if let Some(reason) = unverified {
        OldPluginStatus::Unverified(reason)
    } else if installed {
        OldPluginStatus::UpToDate
    } else {
        OldPluginStatus::NotInstalled
    }
}

fn read_entry(entry: &Value, minimum: &Version) -> Result<Entry, UnverifiedReason> {
    let ListedId { id } =
        ListedId::deserialize(entry).map_err(|_| UnverifiedReason::UnrecognizedOutput)?;
    if id != PLUGIN_ID {
        return Ok(Entry::OtherPlugin);
    }
    let plugin =
        ListedPlugin::deserialize(entry).map_err(|_| UnverifiedReason::UnrecognizedOutput)?;
    let project_path = plugin.folder();
    let text = match plugin.version {
        Value::String(text) => text,
        other => return Err(UnverifiedReason::UnreadableVersion(other.to_string())),
    };
    match text.parse::<Version>() {
        Ok(version) if version < *minimum => Ok(Entry::Old(InstalledPlugin {
            scope: plugin.scope,
            version: text,
            project_path,
        })),
        Ok(_) => Ok(Entry::Current),
        Err(_) => Err(UnverifiedReason::UnreadableVersion(text)),
    }
}
