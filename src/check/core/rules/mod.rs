//! What the engine asks of a rule. One file for each rule.

use crate::check::core::engine::{Class, Failure, Scan};
use crate::config::core::checks::Rule;
use crate::shared::clock::Deadline;
use crate::sources::gh::GhError;
use serde_json::Value;

/// `unit` in the queries is the id that [`Rule::unit_id`] gives.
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

    /// The memo that marks what is there now as seen.
    fn baseline(&self, unit: &str, context: &ScanContext) -> Result<Option<Value>, Failure>;
}

pub struct ScanContext<'a> {
    pub now: u64,
    pub deadline: &'a Deadline<'a>,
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
