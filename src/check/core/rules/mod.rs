//! What the engine asks of a rule. One file for each rule.

pub mod health_check;
pub mod new_issue;

use crate::check::core::engine::{Code, FailingUnit, Failure, Program, Scan};
use crate::config::core::checks::Rule;
use crate::config::core::key::Job;
use crate::shared::clock::Deadline;
use crate::sources::gh::GhError;
use serde_json::{Map, Value};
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

    /// Reads what is there now, to mark it as seen. `recorded` holds the facts
    /// of items that later scans must still find.
    fn baseline(
        &self,
        unit: &str,
        recorded: &[Map<String, Value>],
        context: &ScanContext,
    ) -> Result<Seen, Failure>;

    /// What `memo` marks as seen, for the user. `None` when it cannot be read.
    fn describe_baseline(&self, memo: Option<&Value>) -> Option<String>;

    /// The failures of other jobs that go on, also when their items were taken.
    fn ongoing(&self, _now: u64) -> Vec<Ongoing> {
        Vec::new()
    }

    /// The failures of a whole other job that go on, by what the last scan of
    /// `unit` left in `memo`.
    fn ongoing_of_job(&self, _unit: &str, _memo: &Value) -> Vec<JobFailure> {
        Vec::new()
    }
}

/// A failure that no unit of the job has.
pub struct JobFailure {
    pub job: Job,
    /// The name of the check when it is about one that this version does not
    /// know.
    pub check: Option<String>,
    pub code: Code,
    pub since: u64,
}

pub struct Ongoing {
    pub job: Job,
    /// The name in the settings.
    pub unit: String,
    pub failing: FailingUnit,
}

/// What a baseline marks as seen.
#[derive(Debug)]
pub struct Seen {
    pub memo: Option<Value>,
    /// How much it is, for the user.
    pub amount: Option<String>,
}

pub struct ScanContext<'a> {
    pub now: u64,
    pub deadline: &'a Deadline<'a>,
}

/// Orders the items of one round, the oldest first: a time, then a number. An
/// item with neither comes last.
pub type Age = (u64, u64);

pub fn age(rule: Rule, facts: &Map<String, Value>) -> Age {
    match rule {
        Rule::NewIssue => new_issue::age(facts),
        Rule::HealthCheck => (0, 0),
    }
}

/// The key of an item. No part of `identity` holds NUL.
fn item_key(rule: Rule, unit: &str, identity: &[&str]) -> String {
    let parts = [&[rule.name(), unit], identity].concat();
    digest(&parts.join("\0"))[..24].to_string()
}

fn digest(text: &str) -> String {
    let digest = Sha256::digest(text);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl From<GhError> for Failure {
    fn from(error: GhError) -> Self {
        let code = match error {
            GhError::PathUnusable => Code::PathUnusable,
            GhError::NotFound => {
                return Failure::of_program(Code::GhNotFound, Program::Missing);
            }
            GhError::CannotRun(path) => {
                return Failure::of_program(Code::GhNotFound, Program::CannotRun(path));
            }
            GhError::TimedOut => Code::Timeout,
            GhError::OutputTooLarge => Code::OutputTooLarge,
            GhError::Auth => Code::Auth,
            GhError::RepoNotFound => Code::RepoNotFound,
            GhError::Incompatible => Code::GhIncompatible,
            GhError::Network => Code::Network,
            GhError::RateLimited => Code::RateLimited,
            GhError::ServerError => Code::ServerError,
            GhError::Forbidden => Code::Forbidden,
            GhError::IssuesDisabled => Code::IssuesDisabled,
            GhError::UnexpectedFormat => Code::UnexpectedFormat,
            GhError::TooManyIssues => Code::TooManyIssues,
            GhError::BudgetExhausted => Code::BudgetExhausted,
            GhError::Unknown => Code::Unknown,
        };
        Failure::new(code)
    }
}
