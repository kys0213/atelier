use crate::shared::text::escape_unprintable;

pub const SOURCE_ROOT_REL: &str = "rules/code-style";
pub const INSTALL_ROOT_REL: &str = ".claude/rules/atelier/code-style";

/// Source subdirectories holding one directory per language / app kind.
pub const LANG_SOURCE_DIR: &str = "lang";
pub const APP_SOURCE_DIR: &str = "app";

pub const RULE_EXT: &str = ".md";

/// Beside the group directories in the install root.
pub const RECORD_FILE: &str = "installed.json";

/// One installable set of rules. Every install brings `Base` along; it is
/// never a `--lang` or `--app` value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Base,
    Lang(String),
    App(String),
}

impl Group {
    /// The directory name the group installs under.
    pub fn name(&self) -> &str {
        match self {
            Group::Base => "base",
            Group::Lang(name) | Group::App(name) => name,
        }
    }
}

/// The languages and apps a command was asked to work on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    pub langs: Vec<String>,
    pub apps: Vec<String>,
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.langs.is_empty() && self.apps.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeStylePaths {
    pub plugin_root: String,
    pub project_dir: String,
}

impl CodeStylePaths {
    pub fn source_root(&self) -> String {
        format!("{}/{SOURCE_ROOT_REL}", self.plugin_root)
    }
    pub fn install_root(&self) -> String {
        format!("{}/{INSTALL_ROOT_REL}", self.project_dir)
    }
    pub fn lang_source_root(&self) -> String {
        format!("{}/{LANG_SOURCE_DIR}", self.source_root())
    }
    pub fn app_source_root(&self) -> String {
        format!("{}/{APP_SOURCE_DIR}", self.source_root())
    }
    pub fn source_dir(&self, group: &Group) -> String {
        match group {
            Group::Base => format!("{}/{}", self.source_root(), group.name()),
            Group::Lang(name) => format!("{}/{name}", self.lang_source_root()),
            Group::App(name) => format!("{}/{name}", self.app_source_root()),
        }
    }
    /// Installed groups sit side by side, whatever their kind.
    pub fn install_dir(&self, group: &Group) -> String {
        format!("{}/{}", self.install_root(), group.name())
    }
    pub fn record_path(&self) -> String {
        format!("{}/{RECORD_FILE}", self.install_root())
    }
}

/// The report name of one rule file — callers branch on this exact string.
pub fn rule_name(group: &Group, file: &str) -> String {
    format!("code-style/{}/{file}", group.name())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleStatus {
    Ok,
    Drifted,
    New,
    Orphaned,
    /// Handed to the project once and deleted there since — left out on purpose.
    Excluded,
}

impl RuleStatus {
    /// The stdout token callers branch on.
    pub fn as_str(&self) -> &'static str {
        match self {
            RuleStatus::Ok => "OK",
            RuleStatus::Drifted => "DRIFTED",
            RuleStatus::New => "NEW",
            RuleStatus::Orphaned => "ORPHANED",
            RuleStatus::Excluded => "EXCLUDED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleFinding {
    pub name: String,
    pub status: RuleStatus,
    pub detail: Option<String>,
}

impl RuleFinding {
    fn render(&self) -> String {
        let name = escape_unprintable(&self.name);
        let status = self.status.as_str();
        match &self.detail {
            Some(detail) => format!("{name}={status} ({})", escape_unprintable(detail)),
            None => format!("{name}={status}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    pub findings: Vec<RuleFinding>,
}

impl CheckReport {
    fn count(&self, status: RuleStatus) -> usize {
        self.findings.iter().filter(|f| f.status == status).count()
    }

    pub fn exit_code(&self) -> i32 {
        let actionable = |status: RuleStatus| match status {
            RuleStatus::Ok | RuleStatus::Excluded => false,
            RuleStatus::Drifted | RuleStatus::New | RuleStatus::Orphaned => true,
        };
        if self.findings.iter().any(|f| actionable(f.status)) {
            1
        } else {
            0
        }
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        for finding in &self.findings {
            out.push_str(&finding.render());
            out.push('\n');
        }
        out.push_str(&format!(
            "→ {} checked, {} drifted, {} new, {} orphaned, {} excluded\n",
            self.findings.len(),
            self.count(RuleStatus::Drifted),
            self.count(RuleStatus::New),
            self.count(RuleStatus::Orphaned),
            self.count(RuleStatus::Excluded)
        ));
        out
    }
}

/// Why a command that works on the installed rules stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstalledError {
    NotInstalled { install_root: String },
    Failed(String),
}

impl InstalledError {
    /// What `check` prints on stdout; only a missing install has a status.
    pub fn render_status(&self) -> String {
        match self {
            InstalledError::NotInstalled { install_root } => {
                format!(
                    "code-style=NOT_INSTALLED ({})\n",
                    escape_unprintable(install_root)
                )
            }
            InstalledError::Failed(_) => String::new(),
        }
    }
}

impl From<String> for InstalledError {
    fn from(message: String) -> Self {
        InstalledError::Failed(message)
    }
}

impl From<InstalledError> for String {
    fn from(error: InstalledError) -> Self {
        match error {
            InstalledError::NotInstalled { install_root } => format!(
                "no code-style language installed in {install_root} — pass --lang or run install"
            ),
            InstalledError::Failed(message) => message,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyAction {
    Installed,
    Synced {
        backup: String,
    },
    Removed {
        backup: String,
    },
    /// Only the symbolic link at the path went, not what it leads to.
    Unlinked {
        target: String,
        backup: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedChange {
    pub path: String,
    pub action: ApplyAction,
}

impl AppliedChange {
    fn render(&self) -> String {
        match &self.action {
            ApplyAction::Installed => format!("installed: {}", self.path),
            ApplyAction::Synced { backup } => {
                let backup = escape_unprintable(backup);
                format!("synced: {} (backup: {backup})", self.path)
            }
            ApplyAction::Removed { backup } => {
                format!("removed: {} (backup: {backup})", self.path)
            }
            ApplyAction::Unlinked { target, backup } => {
                let target = escape_unprintable(target);
                let backup = match backup {
                    Some(backup) => format!(", backup: {backup}"),
                    None => String::new(),
                };
                format!("removed: {} (only the link to {target}{backup})", self.path)
            }
        }
    }
}

/// Why an orphaned rule that is really at `real` stays.
pub fn outside_note(real: &str, is_shipped: bool) -> String {
    let advice = if is_shipped {
        "the plugin has this rule too, so do not delete it".to_string()
    } else {
        format!("other projects may use it; if no one needs it, delete {real} yourself")
    };
    format!("outside the project, so not removed — {advice}")
}

/// An orphaned rule left at `path`; `note` says why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptRule {
    pub path: String,
    pub note: String,
}

impl KeptRule {
    fn render(&self) -> String {
        escape_unprintable(&format!("kept: {} ({})", self.path, self.note))
    }
}

/// The install record at `path`, changed through a link out of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedRecord {
    pub path: String,
    pub backup: String,
}

impl ChangedRecord {
    fn render(&self) -> String {
        escape_unprintable(&format!("updated: {} (backup: {})", self.path, self.backup))
    }
}

/// What a command changed. `unchanged` counts the copies already OK,
/// `excluded` the rules the project left out and that stayed out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApplyReport {
    pub record: Option<ChangedRecord>,
    pub changes: Vec<AppliedChange>,
    pub kept: Vec<KeptRule>,
    pub unchanged: usize,
    pub excluded: usize,
}

impl ApplyReport {
    fn count(&self, pick: fn(&ApplyAction) -> bool) -> usize {
        self.changes.iter().filter(|c| pick(&c.action)).count()
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        if let Some(record) = &self.record {
            out.push_str(&record.render());
            out.push('\n');
        }
        for change in &self.changes {
            out.push_str(&change.render());
            out.push('\n');
        }
        for rule in &self.kept {
            out.push_str(&rule.render());
            out.push('\n');
        }
        let kept = match self.kept.len() {
            0 => String::new(),
            count => format!(", {count} kept"),
        };
        out.push_str(&format!(
            "→ {} installed, {} synced, {} removed, {} unchanged, {} excluded{kept}\n",
            self.count(|a| matches!(a, ApplyAction::Installed)),
            self.count(|a| matches!(a, ApplyAction::Synced { .. })),
            self.count(|a| matches!(
                a,
                ApplyAction::Removed { .. } | ApplyAction::Unlinked { .. }
            )),
            self.unchanged,
            self.excluded
        ));
        out
    }
}
