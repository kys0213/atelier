use std::path::{Path, PathBuf};

/// Where the files are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The folders of every version atelier placed, and `current`.
    own: PathBuf,
    /// What Claude Code reads the settings of the user from.
    config_dir: PathBuf,
}

impl Layout {
    /// `atelier_home` is `~/.atelier`.
    pub fn at(atelier_home: &Path, config_dir: &Path) -> Self {
        Layout {
            own: atelier_home.join("agents/claude-code"),
            config_dir: config_dir.to_path_buf(),
        }
    }

    pub fn own(&self) -> &Path {
        &self.own
    }

    pub fn folder(&self, name: &str) -> PathBuf {
        self.own.join(name)
    }

    pub fn current(&self) -> PathBuf {
        self.own.join("current")
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    /// Claude Code loads a folder here as the plugin `atelier@skills-dir`.
    pub fn link(&self) -> PathBuf {
        self.config_dir.join("skills/atelier")
    }

    pub fn claude_md(&self) -> PathBuf {
        self.config_dir.join("CLAUDE.md")
    }

    pub fn policy_rules(&self) -> PathBuf {
        self.config_dir.join("rules/atelier")
    }

    pub fn policy_rule(&self, name: &str) -> PathBuf {
        self.policy_rules().join(name)
    }

    pub fn settings(&self) -> PathBuf {
        self.config_dir.join("settings.json")
    }
}
