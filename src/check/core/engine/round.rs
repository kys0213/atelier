use super::handout::{Acked, Due};
use super::ledger::{AckResult, Ledger, ScopeId};
use super::transitions::{
    BaselineMark, CommitReport, Failure, Forgotten, Outcome, Ticket, TicketScope, UnknownRound,
};
use crate::check::core::rules::{CheckRule, ScanContext, Seen};
use crate::shared::clock::{Clock, Deadline};
use crate::shared::store::{Document, StoreError, Updated};
use crate::shared::text::escape_unprintable;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::time::Duration;

const BUDGET: Duration = Duration::from_secs(45);

/// Reads the scopes of `rules` and hands out what they found. The ledger is locked while a round starts and
/// ends, not while the rules read.
pub struct Runner<'a> {
    pub ledger: &'a Document,
    pub lock_wait: Duration,
    pub rules: &'a [&'a dyn CheckRule],
    pub clock: &'a dyn Clock,
}

/// Everything but `result` tells what happened to the file even when the round
/// could not end.
#[derive(Debug)]
pub struct Round<T = CommitReport> {
    pub created: Option<PathBuf>,
    pub unsynced: Option<io::Error>,
    /// Work that left the ledger with a unit that left the settings.
    pub forgotten: Vec<Forgotten>,
    pub result: Result<T, RoundError>,
}

/// What a baseline did for a unit. The memo is the one in the ledger now, and
/// `amount` and `obstacle` are there when this baseline marked something.
#[derive(Debug)]
pub struct MarkedUnit {
    pub scope: ScopeId,
    pub result: Result<(BaselineMark, Option<Value>), Failure>,
    pub amount: Option<String>,
    pub obstacle: Option<Failure>,
}

/// What a round would leave behind.
#[derive(Debug)]
pub struct Preview {
    pub report: CommitReport,
    ledger: Ledger,
}

impl Preview {
    pub fn pending_facts(&self, scope: &ScopeId) -> Vec<&Map<String, Value>> {
        self.ledger.pending_facts(scope)
    }
}

/// Why a round has no verdict.
#[derive(Debug)]
pub enum RoundError {
    /// There is nothing to read. The ledger was not opened.
    NoUnits,
    /// The ledger could not be read or written.
    Store(StoreError),
    /// Valid JSON that does not hold a ledger.
    Malformed { path: PathBuf, detail: String },
}

impl From<StoreError> for RoundError {
    fn from(error: StoreError) -> Self {
        RoundError::Store(error)
    }
}

impl RoundError {
    /// The line for the user.
    pub fn line(&self) -> String {
        match self {
            RoundError::NoUnits => "오류: 확인할 곳이 설정에 없습니다".to_string(),
            RoundError::Store(error) => error.line(),
            RoundError::Malformed { path, detail } => format!(
                "오류: {}: 처리 기록의 형식이 아닙니다 ({})",
                path.display(),
                escape_unprintable(detail)
            ),
        }
    }
}

impl Runner<'_> {
    pub fn run(&self) -> Round {
        self.round(
            |ticket| self.read(ticket),
            |ledger, ticket, outcomes, now| ledger.commit(ticket, outcomes, now),
        )
    }

    /// Runs a round on a copy of the ledger and writes nothing.
    pub fn preview(&self) -> Result<Preview, RoundError> {
        let scopes = self.scopes()?;
        let document = self.ledger.read()?.unwrap_or_default();
        let mut ledger = self.decode(document, self.clock.now())?;
        let ticket = ledger.begin(&scopes, self.clock.now());
        let outcomes = self.read(&ticket);
        let report = ledger
            .commit(&ticket, outcomes, self.clock.now())
            .map_err(|UnknownRound| self.file_changed())?;
        Ok(Preview { report, ledger })
    }

    /// Marks what is there now as seen in the units without a baseline that
    /// their rule can read.
    pub fn baseline(&self) -> Round<Vec<MarkedUnit>> {
        self.round(
            |ticket| self.read_baselines(ticket),
            |ledger, ticket, read, now| {
                let mark = |(scope, read)| {
                    let (mut amount, mut obstacle) = (None, None);
                    let result = match read {
                        BaselineRead::AlreadyMarked(memo) => {
                            Ok((BaselineMark::AlreadyMarked, memo))
                        }
                        BaselineRead::Failed(failure) => Err(failure),
                        BaselineRead::First(seen) => {
                            let mark = ledger.mark_baseline(ticket, &scope, seen.memo, now)?;
                            if mark == BaselineMark::Marked {
                                (amount, obstacle) = (seen.amount, seen.obstacle);
                            }
                            Ok((mark, ledger.memo(&scope).cloned()))
                        }
                        BaselineRead::Again(seen) => {
                            let mark = ledger.remake_baseline(ticket, &scope, seen.memo, now)?;
                            if mark == BaselineMark::Remade {
                                (amount, obstacle) = (seen.amount, seen.obstacle);
                            }
                            Ok((mark, ledger.memo(&scope).cloned()))
                        }
                    };
                    Ok(MarkedUnit {
                        scope,
                        result,
                        amount,
                        obstacle,
                    })
                };
                let marked = read.into_iter().map(mark).collect::<Result<_, _>>()?;
                ledger.finish_baseline(ticket)?;
                Ok(marked)
            },
        )
    }

    /// Hands out waiting items. They are saved as handed out before this
    /// returns.
    pub fn claim(&self) -> Round<Due> {
        self.change(|ledger, now| ledger.claim(now))
    }

    pub fn ack(&self, keys: &[String], result: Option<AckResult>) -> Round<Vec<Acked>> {
        self.change(|ledger, now| ledger.ack(keys, result, now))
    }

    fn change<T>(&self, change: impl FnOnce(&mut Ledger, u64) -> T) -> Round<T> {
        match self.update(|ledger, now| Ok(change(ledger, now))) {
            Ok(changed) => Round {
                created: changed.created,
                unsynced: changed.unsynced,
                forgotten: Vec::new(),
                result: Ok(changed.value),
            },
            Err(error) => Round {
                created: None,
                unsynced: None,
                forgotten: Vec::new(),
                result: Err(error),
            },
        }
    }

    /// A round forgets what is not in this list, so the list is never empty.
    fn scopes(&self) -> Result<Vec<ScopeId>, RoundError> {
        let units = self.rules.iter().flat_map(|rule| {
            let units = rule.units().into_iter();
            units.map(|unit| ScopeId::new(rule.rule(), &unit))
        });
        let scopes: Vec<_> = units.collect();
        if scopes.is_empty() {
            return Err(RoundError::NoUnits);
        }
        Ok(scopes)
    }

    fn round<R, T>(
        &self,
        read: impl FnOnce(&Ticket) -> R,
        end: impl FnOnce(&mut Ledger, &Ticket, R, u64) -> Result<T, UnknownRound>,
    ) -> Round<T> {
        let begun = self
            .scopes()
            .and_then(|scopes| self.update(|ledger, now| Ok(ledger.begin(&scopes, now))));
        let begun = match begun {
            Ok(begun) => begun,
            Err(error) => {
                return Round {
                    created: None,
                    unsynced: None,
                    forgotten: Vec::new(),
                    result: Err(error),
                }
            }
        };
        let ticket = begun.value;
        let read = read(&ticket);
        let (unsynced, result) = match self.update(|ledger, now| end(ledger, &ticket, read, now)) {
            Ok(ended) => (ended.unsynced, Ok(ended.value)),
            Err(error) => (None, Err(error)),
        };
        Round {
            created: begun.created,
            unsynced: unsynced.or(begun.unsynced),
            forgotten: ticket.into_forgotten(),
            result,
        }
    }

    fn read_baselines(&self, ticket: &Ticket) -> Vec<(ScopeId, BaselineRead)> {
        let deadline = Deadline::after(BUDGET, self.clock);
        let scopes = ticket.scopes().iter();
        let needing = scopes.filter(|scope| self.rule_of(scope).needs_baseline());
        let read = needing.map(|scope| {
            let read = if self.can_scan(scope) {
                BaselineRead::AlreadyMarked(scope.memo().cloned())
            } else {
                let seen = self.context(&deadline).and_then(|context| {
                    let rule = self.rule_of(scope);
                    unless_it_panics(|| {
                        rule.baseline(scope.id().unit(), scope.recorded(), &context)
                    })?
                });
                match seen {
                    Err(failure) => BaselineRead::Failed(failure),
                    Ok(seen) if scope.has_baseline() => BaselineRead::Again(seen),
                    Ok(seen) => BaselineRead::First(seen),
                }
            };
            (scope.id().clone(), read)
        });
        read.collect()
    }

    fn can_scan(&self, scope: &TicketScope) -> bool {
        let rule = self.rule_of(scope);
        !rule.needs_baseline()
            || scope.has_baseline() && rule.describe_baseline(scope.memo()).is_some()
    }

    fn rule_of(&self, scope: &TicketScope) -> &dyn CheckRule {
        let rule = scope.id().rule();
        let found = self.rules.iter().find(|known| known.rule() == rule);
        *found.expect("every scope comes from a rule")
    }

    fn context<'a>(&self, deadline: &'a Deadline<'a>) -> Result<ScanContext<'a>, Failure> {
        if deadline.remaining().is_none() {
            return Err(Failure::new("budget_exhausted"));
        }
        Ok(ScanContext {
            now: self.clock.now(),
            deadline,
        })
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
    /// A panic is never put down to the time.
    fn read_scope(
        &self,
        scope: &TicketScope,
        deadline: &Deadline,
        had_all_the_time: &mut bool,
    ) -> Outcome {
        let rule = self.rule_of(scope);
        if !self.can_scan(scope) {
            return Outcome::Failed(Failure::new("baseline_required"));
        }
        let context = match self.context(deadline) {
            Ok(context) => context,
            Err(failure) => return Outcome::NotTried(failure),
        };
        let was_first = std::mem::replace(had_all_the_time, false);
        match unless_it_panics(|| rule.scan(scope.id().unit(), scope.memo(), &context)) {
            Err(Panicked) => Outcome::Failed(Panicked.into()),
            Ok(Ok(scan)) => Outcome::Complete(scan),
            Ok(Err(failure)) => match self.context(deadline) {
                Err(out_of_time) if !was_first => Outcome::NotTried(out_of_time),
                _ => Outcome::Failed(failure),
            },
        }
    }

    fn update<T>(
        &self,
        change: impl FnOnce(&mut Ledger, u64) -> Result<T, UnknownRound>,
    ) -> Result<Updated<T>, RoundError> {
        self.ledger.update(self.lock_wait, |document| {
            let now = self.clock.now();
            let mut ledger = self.decode(document.clone(), now)?;
            let before = ledger.to_document();
            let value = change(&mut ledger, now).map_err(|UnknownRound| self.file_changed())?;
            let after = ledger.to_document();
            if after != before {
                *document = after;
            }
            Ok(value)
        })
    }

    fn decode(&self, document: Map<String, Value>, now: u64) -> Result<Ledger, RoundError> {
        Ledger::from_document(document, now).map_err(|detail| RoundError::Malformed {
            path: self.ledger.path().to_path_buf(),
            detail,
        })
    }

    fn file_changed(&self) -> RoundError {
        RoundError::Store(StoreError::FileChanged {
            path: self.ledger.path().to_path_buf(),
        })
    }
}

enum BaselineRead {
    AlreadyMarked(Option<Value>),
    First(Seen),
    Again(Seen),
    Failed(Failure),
}

/// A mistake in reading one unit, which text from outside can set off, does not
/// stop the others.
/// atelier stopped in the middle of a unit.
struct Panicked;

impl From<Panicked> for Failure {
    fn from(_: Panicked) -> Self {
        Failure::new("internal_error")
    }
}

fn unless_it_panics<T>(ask: impl FnOnce() -> T) -> Result<T, Panicked> {
    catch_unwind(AssertUnwindSafe(ask)).map_err(|_| Panicked)
}
