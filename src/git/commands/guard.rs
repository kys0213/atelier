//! `guard` command — routes each target to its guard.

use crate::git::core::guard::GuardService;
use crate::git::core::pr_guard::PrGuardService;
pub use crate::git::types::GuardTargetKind;
use crate::git::types::{
    GuardCommandTarget, GuardDecision, GuardInput, GuardTarget, OpaqueExecPolicy, PrGuardInput,
};
use crate::shared::agent::Agent;

/// The PreToolUse payload fields the guards use. A payload that cannot be parsed
/// has none of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HookPayload {
    pub command: Option<String>,
    pub file_path: Option<String>,
    /// Top-level `cwd` every hook payload carries.
    pub cwd: Option<String>,
}

impl HookPayload {
    pub fn parse(raw: &str) -> HookPayload {
        match serde_json::from_str::<serde_json::Value>(raw) {
            Ok(v) => HookPayload {
                command: v["tool_input"]["command"].as_str().map(|s| s.to_string()),
                file_path: v["tool_input"]["file_path"].as_str().map(|s| s.to_string()),
                cwd: v["cwd"].as_str().map(|s| s.to_string()),
            },
            Err(_) => HookPayload::default(),
        }
    }
}

impl GuardTargetKind {
    pub fn into_target(self, payload: HookPayload) -> GuardCommandTarget {
        match self {
            Self::Write => GuardCommandTarget::Branch(GuardTarget::Write {
                file_path: payload.file_path,
            }),
            Self::Commit => GuardCommandTarget::Branch(GuardTarget::Commit {
                command: payload.command,
                cwd: payload.cwd,
            }),
            Self::Pr => GuardCommandTarget::Pr {
                command: payload.command,
            },
        }
    }
}

pub struct GuardCommandDeps<'a> {
    pub branch_guard: &'a dyn GuardService,
    pub pr_guard: &'a dyn PrGuardService,
}

pub struct GuardCommandInput {
    pub agent: Agent,
    pub target: GuardCommandTarget,
    pub project_dir: String,
    pub create_branch_script: String,
    pub default_branch: Option<String>,
    pub protected_branches: Option<Vec<String>>,
    pub opaque_exec: OpaqueExecPolicy,
    pub home: Option<String>,
}

pub fn run(deps: &GuardCommandDeps, input: &GuardCommandInput) -> GuardDecision {
    match &input.target {
        GuardCommandTarget::Pr { command } => check_pr(deps.pr_guard, command.clone()),
        GuardCommandTarget::Branch(target) => deps
            .branch_guard
            .check(&GuardInput {
                agent: input.agent,
                target: target.clone(),
                project_dir: input.project_dir.clone(),
                create_branch_script: input.create_branch_script.clone(),
                default_branch: input.default_branch.clone(),
                protected_branches: input.protected_branches.clone(),
                opaque_exec: input.opaque_exec,
                home: input.home.clone(),
            })
            .into(),
    }
}

pub fn check_pr(pr_guard: &dyn PrGuardService, command: Option<String>) -> GuardDecision {
    pr_guard
        .check(&PrGuardInput {
            tool_command: command,
        })
        .into()
}
