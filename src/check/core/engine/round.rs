use super::ledger::{Ledger, ScopeId};
use super::transitions::{
    Class, CommitReport, Failure, Outcome, Ticket, TicketScope, UnknownRound,
};
use crate::check::core::rules::{CheckRule, ScanContext};
use crate::shared::clock::{Clock, Deadline};
use crate::shared::store::{Document, StoreError, Updated};
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

const BUDGET: Duration = Duration::from_secs(45);

/// Runs one round over the scopes of `rules`. The ledger is locked while the
/// round starts and ends, not while the rules read.
pub struct Runner<'a> {
    pub ledger: &'a Document,
    pub lock_wait: Duration,
    pub rules: &'a [&'a dyn CheckRule],
    pub clock: &'a dyn Clock,
}

/// `created` and `unsynced` tell what happened to the file even when the round
/// could not end.
#[derive(Debug)]
pub struct Round {
    pub created: Option<PathBuf>,
    pub unsynced: Option<io::Error>,
    pub result: Result<CommitReport, LedgerError>,
}

/// The ledger could not be read or written, so the round has no verdict.
#[derive(Debug)]
pub enum LedgerError {
    Store(StoreError),
    /// Valid JSON that does not hold a ledger.
    Malformed {
        path: PathBuf,
        detail: String,
    },
}

impl From<StoreError> for LedgerError {
    fn from(error: StoreError) -> Self {
        LedgerError::Store(error)
    }
}

impl LedgerError {
    /// The line for the user.
    pub fn line(&self) -> String {
        match self {
            LedgerError::Store(error) => error.line(),
            LedgerError::Malformed { path, detail } => format!(
                "오류: {}: 처리 기록의 형식이 아닙니다 ({detail})",
                path.display()
            ),
        }
    }
}

impl Runner<'_> {
    pub fn run(&self) -> Round {
        let units: Vec<ScopeId> = self
            .rules
            .iter()
            .flat_map(|rule| rule.units().into_iter().map(|unit| (rule.rule(), unit)))
            .map(|(rule, unit)| ScopeId::new(rule, &unit))
            .collect();
        let begun = match self.update(|ledger, now| Ok(ledger.begin(&units, now))) {
            Ok(begun) => begun,
            Err(error) => {
                return Round {
                    created: None,
                    unsynced: None,
                    result: Err(error),
                }
            }
        };
        let ticket = begun.value;
        let outcomes = self.read(&ticket);
        let (unsynced, result) =
            match self.update(|ledger, now| ledger.commit(&ticket, outcomes, now)) {
                Ok(ended) => (ended.unsynced, Ok(ended.value)),
                Err(error) => (None, Err(error)),
            };
        Round {
            created: begun.created,
            unsynced: unsynced.or(begun.unsynced),
            result,
        }
    }

    fn read(&self, ticket: &Ticket) -> BTreeMap<ScopeId, Outcome> {
        let deadline = Deadline::after(BUDGET, self.clock);
        let mut had_all_the_time = true;
        let scopes = ticket.scopes().iter();
        let outcomes = scopes.map(|scope| {
            let outcome = self.read_scope(scope, &deadline, &mut had_all_the_time);
            (scope.id().clone(), outcome)
        });
        outcomes.collect()
    }

    /// A scope that failed when the time ended keeps its turn, unless it
    /// `had_all_the_time`: it would take the time of the others in every round.
    fn read_scope(
        &self,
        scope: &TicketScope,
        deadline: &Deadline,
        had_all_the_time: &mut bool,
    ) -> Outcome {
        let id = scope.id();
        let rule = self.rules.iter().find(|rule| rule.rule() == id.rule());
        let rule = rule.expect("every scope comes from a rule");
        if rule.needs_baseline() && !scope.has_baseline() {
            return Outcome::Failed(failure("baseline_required", Class::Fix));
        }
        let out_of_time = || Outcome::NotTried(failure("budget_exhausted", Class::Transient));
        if deadline.remaining().is_none() {
            return out_of_time();
        }
        let context = ScanContext {
            now: self.clock.now(),
            deadline,
        };
        let was_first = std::mem::replace(had_all_the_time, false);
        match rule.scan(id.unit(), scope.memo(), &context) {
            Ok(scan) => Outcome::Complete(scan),
            Err(_) if deadline.remaining().is_none() && !was_first => out_of_time(),
            Err(failure) => Outcome::Failed(failure),
        }
    }

    fn update<T>(
        &self,
        change: impl FnOnce(&mut Ledger, u64) -> Result<T, UnknownRound>,
    ) -> Result<Updated<T>, LedgerError> {
        self.ledger.update(self.lock_wait, |document| {
            let now = self.clock.now();
            let path = || self.ledger.path().to_path_buf();
            let mut ledger = Ledger::from_document(document.clone(), now).map_err(|detail| {
                LedgerError::Malformed {
                    path: path(),
                    detail,
                }
            })?;
            let value = change(&mut ledger, now)
                .map_err(|UnknownRound| StoreError::FileChanged { path: path() })?;
            *document = ledger.to_document();
            Ok(value)
        })
    }
}

fn failure(code: &str, class: Class) -> Failure {
    Failure {
        code: code.to_string(),
        class,
    }
}
