//! What the engine asks of a rule. One file for each rule.

pub mod new_issue;

use crate::check::core::engine::{Class, Failure, Scan};
use crate::config::core::checks::Rule;
use crate::shared::clock::Deadline;
use crate::sources::gh::GhError;
use serde_json::Value;
use sha2::{Digest as _, Sha256};

/// `unit` in the queries is the id that [`Rule::unit_id`] gives. A panic in
/// `scan` or `baseline` fails that unit only, and the rule is asked for the next
/// one, so a rule changes nothing of its own there.
pub trait CheckRule {
    fn rule(&self) -> Rule;

    /// The names in the settings.
    fn units(&self) -> Vec<String>;

    /// Whether a unit waits for a baseline before its first scan.
    fn needs_baseline(&self) -> bool;

    /// Reads the unit to its end. Anything less is a failure.
    fn scan(
        &self,
        unit: &str,
        memo: Option<&Value>,
        context: &ScanContext,
    ) -> Result<Scan, Failure>;

    /// Reads what is there now, to mark it as seen.
    fn baseline(&self, unit: &str, context: &ScanContext) -> Result<Seen, Failure>;

    /// What `memo` marks as seen, for the user.
    fn describe_baseline(&self, memo: Option<&Value>) -> String;
}

/// What a baseline marks as seen.
#[derive(Debug)]
pub struct Seen {
    pub memo: Option<Value>,
    /// How much it is, for the user.
    pub amount: Option<String>,
    /// Why every later scan is known to fail.
    pub obstacle: Option<Failure>,
}

pub struct ScanContext<'a> {
    pub now: u64,
    pub deadline: &'a Deadline<'a>,
}

/// The key of an item. `identity` holds no NUL.
fn item_key(rule: Rule, unit: &str, identity: &str) -> String {
    let digest = Sha256::digest([rule.name(), unit, identity].join("\0"));
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    hex[..24].to_string()
}

impl From<GhError> for Failure {
    fn from(error: GhError) -> Self {
        let (code, class) = match error {
            GhError::PathUnusable => ("path_unusable", Class::Fix),
            GhError::NotFound => ("gh_not_found", Class::Fix),
            GhError::TimedOut => ("timeout", Class::Transient),
            GhError::OutputTooLarge => ("output_too_large", Class::Fix),
            GhError::Auth => ("auth", Class::Fix),
            GhError::RepoNotFound => ("repo_not_found", Class::Fix),
            GhError::Incompatible => ("gh_incompatible", Class::Fix),
            GhError::Network => ("network", Class::Transient),
            GhError::RateLimited => ("rate_limited", Class::Transient),
            GhError::ServerError => ("server_error", Class::Transient),
            GhError::Forbidden => ("forbidden", Class::Fix),
            GhError::IssuesDisabled => ("issues_disabled", Class::Fix),
            GhError::UnexpectedFormat => ("unexpected_format", Class::Fix),
            GhError::TooManyIssues => ("too_many_issues", Class::Fix),
            GhError::BudgetExhausted => ("budget_exhausted", Class::Transient),
            GhError::Unknown => ("unknown", Class::Fix),
        };
        Failure {
            code: code.to_string(),
            class,
        }
    }
}
