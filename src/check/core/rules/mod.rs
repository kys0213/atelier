//! What the engine asks of a rule. One file for each rule.

use crate::check::core::engine::{Failure, Scan};
use crate::config::core::checks::Rule;
use crate::shared::clock::Deadline;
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
