//! Types shared by the git commands and core.

use crate::shared::agent::Agent;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CmdResult<T> {
    Ok(T),
    Err(String),
}

impl<T> CmdResult<T> {
    pub fn is_ok(&self) -> bool {
        matches!(self, CmdResult::Ok(_))
    }
}

// ---------------------------------------------------------------------------
// Reviews
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ReviewsInput {
    pub pr_number: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ReviewComment {
    pub author: String,
    pub body: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ReviewThread {
    #[serde(rename = "isResolved")]
    pub is_resolved: bool,
    #[serde(rename = "isOutdated")]
    pub is_outdated: bool,
    pub path: String,
    pub line: i64,
    pub comments: Vec<ReviewComment>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ReviewsOutput {
    #[serde(rename = "prTitle")]
    pub pr_title: String,
    #[serde(rename = "prUrl")]
    pub pr_url: String,
    pub threads: Vec<ReviewThread>,
}

// ---------------------------------------------------------------------------
// Guard
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GuardTargetKind {
    Write,
    Commit,
    Pr,
}

impl GuardTargetKind {
    pub fn parse(name: &str) -> Option<Self> {
        [Self::Write, Self::Commit, Self::Pr]
            .into_iter()
            .find(|kind| kind.as_str() == name)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Write => "write",
            Self::Commit => "commit",
            Self::Pr => "pr",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardTarget {
    Write {
        file_path: Option<String>,
    },
    Commit {
        command: Option<String>,
        /// Shell cwd the hook reported; `None` falls back to the project dir.
        cwd: Option<String>,
    },
    Patch {
        paths: Vec<String>,
        /// Where the relative paths start.
        cwd: String,
    },
    /// The guard cannot ask git about the repositories of another computer.
    RemotePatch,
    RemoteCommand {
        command: String,
        cwd: String,
    },
}

/// Whose hook input the guard reads when it is not Claude Code's.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardInputFormat {
    Codex,
}

/// What the guard does on a protected branch when a command's effect cannot be
/// inspected (scripts, interpreters, unresolvable targets).
#[derive(clap::ValueEnum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OpaqueExecPolicy {
    #[default]
    Block,
    Ask,
    Allow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardCommandTarget {
    Branch(GuardTarget),
    Pr { command: Option<String> },
}

#[derive(Debug, Clone)]
pub struct GuardInput {
    /// The one whose tool call it is.
    pub agent: Agent,
    pub target: GuardTarget,
    pub project_dir: String,
    pub create_branch_script: String,
    pub default_branch: Option<String>,
    pub protected_branches: Option<Vec<String>>,
    pub opaque_exec: OpaqueExecPolicy,
    /// `$HOME` as read by the CLI edge, used to expand `~` in command targets.
    pub home: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GuardVerdict {
    Allow,
    Ask,
    Block,
}

/// Where the protected default branch name came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultBranchSource {
    /// `--default-branch` supplied by the project's guard registration.
    Pinned,
    /// Read from the target repository itself.
    Detected,
}

/// Which protection rule made a branch protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectionRule {
    DefaultBranch { source: DefaultBranchSource },
    Develop,
    Extra,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardOutput {
    pub verdict: GuardVerdict,
    pub reason: Option<String>,
    pub current_branch: Option<String>,
    pub default_branch: Option<String>,
    /// Set wherever the protected-branch gate decided.
    pub rule: Option<ProtectionRule>,
    /// Repository root the verdict was judged in; `None` when no repository was consulted.
    pub repo_root: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardDecision {
    pub verdict: GuardVerdict,
    pub reason: Option<String>,
}

impl GuardDecision {
    /// `2` is the deny signal of a PreToolUse hook, in Claude Code and in Codex.
    pub fn exit_code(&self) -> i32 {
        match self.verdict {
            GuardVerdict::Block => 2,
            GuardVerdict::Allow | GuardVerdict::Ask => 0,
        }
    }

    /// Deny reason for stderr; `None` unless the verdict is `Block`.
    pub fn stderr_message(&self) -> Option<&str> {
        if self.verdict != GuardVerdict::Block {
            return None;
        }
        self.reason.as_deref()
    }

    /// PreToolUse permission JSON for an `Ask` verdict; `None` for the others.
    pub fn ask_stdout(&self) -> Option<String> {
        if self.verdict != GuardVerdict::Ask {
            return None;
        }
        let reason = self.reason.as_deref().unwrap_or_default();
        Some(
            serde_json::json!({
                "hookSpecificOutput": {
                    "hookEventName": "PreToolUse",
                    "permissionDecision": "ask",
                    "permissionDecisionReason": reason,
                    "additionalContext": reason,
                }
            })
            .to_string(),
        )
    }
}

impl From<GuardOutput> for GuardDecision {
    fn from(out: GuardOutput) -> Self {
        GuardDecision {
            verdict: out.verdict,
            reason: out.reason,
        }
    }
}

impl From<PrGuardOutput> for GuardDecision {
    fn from(out: PrGuardOutput) -> Self {
        GuardDecision {
            verdict: if out.allowed {
                GuardVerdict::Allow
            } else {
                GuardVerdict::Block
            },
            reason: out.reason,
        }
    }
}

// ---------------------------------------------------------------------------
// Hook
// ---------------------------------------------------------------------------

/// What Claude Code does with the action when a hook fails or times out.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OnFailure {
    Continue,
    Block,
}

#[derive(Debug, Clone)]
pub struct HookRegisterInput {
    pub hook_type: String,
    pub matcher: String,
    pub command: String,
    pub timeout: Option<i64>,
    pub on_failure: Option<OnFailure>,
    pub project_dir: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HookUnregisterInput {
    pub hook_type: String,
    pub command: String,
    pub project_dir: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HookListInput {
    pub hook_type: Option<String>,
    pub project_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct HookRegisterOutput {
    pub action: String,
    pub command: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct HookUnregisterOutput {
    pub command: String,
}

// ---------------------------------------------------------------------------
// Guard setup
// ---------------------------------------------------------------------------

/// A default-branch name that can stand in a shell command as it is. The name
/// comes from the repository, so it is not trusted.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DetectedBranch(String);

impl DetectedBranch {
    /// `None` for a blank name and for one that would need quoting.
    pub fn new(raw: &str) -> Option<Self> {
        let name = raw.trim();
        let plain = |c: char| c.is_alphanumeric() || "._/+@-".contains(c);
        (!name.is_empty() && name.chars().all(plain)).then(|| DetectedBranch(name.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HookScope {
    User,
    Project,
}

impl HookScope {
    /// A user-scope pin would force one repository's default branch on every project.
    pub fn pins_default_branch(&self) -> bool {
        matches!(self, HookScope::Project)
    }
}

/// What `setup guard` did or, under `--dry-run`, would do.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GuardSetupOutput {
    pub scope: HookScope,
    pub settings_path: String,
    /// What added registrations get. `None` when none was detected, or when the
    /// scope has no pin or nothing is added.
    pub default_branch: Option<String>,
    /// `None` when it was not tried.
    pub origin_head_warmed: Option<bool>,
    /// The guard commands in the settings file afterwards.
    pub commands: Vec<String>,
    /// The guard commands that were there before and no longer are.
    pub removed: Vec<String>,
    pub changes: Vec<GuardChange>,
    /// Commands in the settings file that run a guard in a way atelier did not write.
    pub left_as_is: Vec<String>,
    pub elsewhere: Vec<OtherSettings>,
    /// In the settings file afterwards and in the others Claude Code reads.
    pub invalid_timeouts: Vec<InvalidTimeout>,
    pub dry_run: bool,
    /// For stderr.
    #[serde(skip)]
    pub warnings: Vec<String>,
}

/// The whole hook entry on each side; `None` where there is none.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GuardChange {
    pub guard: GuardTargetKind,
    pub matcher: Option<String>,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

/// A hook whose `timeout` is not a number above 0. Claude Code applies nothing
/// in a settings file with one in `PreToolUse` or `PermissionRequest`. For the
/// other events it skips that hook alone.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InvalidTimeout {
    pub settings_path: String,
    /// For stderr.
    #[serde(skip)]
    pub event: &'static str,
    /// `None` for a hook that runs no command.
    pub command: Option<String>,
    pub timeout: Value,
}

/// Another settings file with guards that are not in the current form, or with
/// any guards when it is one Claude Code does not read because of
/// `CLAUDE_CONFIG_DIR`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OtherSettings {
    pub settings_path: String,
    pub commands: Vec<String>,
    /// Why the file could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------
// PR Guard
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct PrGuardInput {
    pub tool_command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrGuardOutput {
    pub allowed: bool,
    pub reason: Option<String>,
    pub pr_number: Option<i64>,
}

// ---------------------------------------------------------------------------
// Git state
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitSpecialState {
    pub rebase: bool,
    pub merge: bool,
    pub current_branch: String,
}

impl GitSpecialState {
    /// `git branch --show-current` prints nothing on a detached HEAD.
    pub fn detached(&self) -> bool {
        self.current_branch.is_empty()
    }
}

/// How far a branch has drifted from its upstream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Divergence {
    /// Commits present on the upstream but not locally.
    pub behind: u32,
    /// Commits present locally but not on the upstream.
    pub ahead: u32,
}
