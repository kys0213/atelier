use super::code::Code;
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

/// The time that all the reads of a round share.
pub const BUDGET: Duration = Duration::from_secs(45);

/// Reads the scopes of `rules` and hands out what they found. The ledger is locked while a round starts and
/// ends, not while the rules read.
pub struct Runner<'a> {
    pub ledger: &'a Document,
    pub lock_wait: Duration,
    pub rules: &'a [&'a dyn CheckRule],
    pub clock: &'a dyn Clock,
    /// Whether the job has checks that no rule here is for.
    pub skips_checks: bool,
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
/// `amount` is there when this baseline marked something.
#[derive(Debug)]
pub struct MarkedUnit {
    pub scope: ScopeId,
    pub result: Result<(BaselineMark, Option<Value>), Failure>,
    pub amount: Option<String>,
}

/// What a round would leave behind.
#[derive(Debug)]
pub struct Preview {
    pub report: CommitReport,
    /// Work that the next round will drop with a unit that left the settings.
    pub forgotten: Vec<Forgotten>,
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
        let ticket = ticket.skipping_checks(self.skips_checks);
        let outcomes = self.read(&ticket);
        let report = ledger
            .commit(&ticket, outcomes, self.clock.now())
            .map_err(|UnknownRound| self.file_changed())?;
        Ok(Preview {
            report,
            forgotten: ticket.into_forgotten(),
            ledger,
        })
    }

    /// Marks what is there now as seen in the units without a baseline that
    /// their rule can read.
    pub fn baseline(&self) -> Round<Vec<MarkedUnit>> {
        self.round(
            |ticket| self.read_baselines(ticket),
            |ledger, ticket, read, now| {
                let mark = |(scope, read)| {
                    let mut amount = None;
                    let result = match read {
                        BaselineRead::AlreadyMarked(memo) => {
                            Ok((BaselineMark::AlreadyMarked, memo))
                        }
                        BaselineRead::Tried(_, Attempt::NotTried(failure)) => Err(failure),
                        BaselineRead::Tried(_, Attempt::Failed(failure)) => {
                            ledger.pass_turn(ticket, &scope)?;
                            Err(failure)
                        }
                        BaselineRead::Tried(Marks::First, Attempt::Read(seen)) => {
                            let mark = ledger.mark_baseline(ticket, &scope, seen.memo, now)?;
                            amount = seen.amount.filter(|_| mark == BaselineMark::Marked);
                            Ok((mark, ledger.memo(&scope).cloned()))
                        }
                        BaselineRead::Tried(Marks::Again, Attempt::Read(seen)) => {
                            let mark = ledger.remake_baseline(ticket, &scope, seen.memo, now)?;
                            amount = seen.amount.filter(|_| mark == BaselineMark::Remade);
                            Ok((mark, ledger.memo(&scope).cloned()))
                        }
                    };
                    Ok(MarkedUnit {
                        scope,
                        result,
                        amount,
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

    /// The memos in the ledger now.
    pub fn memos(&self) -> Result<BTreeMap<ScopeId, Value>, RoundError> {
        let scopes = self.scopes()?;
        let document = self.ledger.read()?.unwrap_or_default();
        let ledger = self.decode(document, self.clock.now())?;
        let memos = scopes.into_iter().filter_map(|scope| {
            let memo = ledger.memo(&scope)?.clone();
            Some((scope, memo))
        });
        Ok(memos.collect())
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
        let ticket = begun.value.skipping_checks(self.skips_checks);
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
        let mut had_all_the_time = true;
        let scopes = ticket.scopes().iter();
        let needing = scopes.filter(|scope| self.rule_of(scope).needs_baseline());
        let read = needing.map(|scope| {
            let read = if self.can_scan(scope) {
                BaselineRead::AlreadyMarked(scope.memo().cloned())
            } else {
                let rule = self.rule_of(scope);
                let attempt = self.attempt(&deadline, &mut had_all_the_time, |context| {
                    rule.baseline(scope.id().unit(), scope.recorded(), context)
                });
                let marks = if scope.has_baseline() {
                    Marks::Again
                } else {
                    Marks::First
                };
                BaselineRead::Tried(marks, attempt)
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
            return Err(Failure::new(Code::BudgetExhausted));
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

    fn read_scope(
        &self,
        scope: &TicketScope,
        deadline: &Deadline,
        had_all_the_time: &mut bool,
    ) -> Outcome {
        let rule = self.rule_of(scope);
        if !self.can_scan(scope) {
            return Outcome::NoBaseline(Failure::new(Code::BaselineRequired));
        }
        let attempt = self.attempt(deadline, had_all_the_time, |context| {
            rule.scan(scope.id().unit(), scope.memo(), context)
        });
        match attempt {
            Attempt::Read(scan) => Outcome::Complete(scan),
            Attempt::Failed(failure) => Outcome::Failed(failure),
            Attempt::NotTried(failure) => Outcome::NotTried(failure),
        }
    }

    /// A unit that failed when the time ended keeps its turn, unless it
    /// `had_all_the_time`: it would take the time of the others in every round.
    /// A panic is never put down to the time.
    fn attempt<T>(
        &self,
        deadline: &Deadline,
        had_all_the_time: &mut bool,
        ask: impl FnOnce(&ScanContext) -> Result<T, Failure>,
    ) -> Attempt<T> {
        let context = match self.context(deadline) {
            Ok(context) => context,
            Err(failure) => return Attempt::NotTried(failure),
        };
        let was_first = std::mem::replace(had_all_the_time, false);
        match unless_it_panics(|| ask(&context)) {
            Err(Panicked) => Attempt::Failed(Panicked.into()),
            Ok(Ok(read)) => Attempt::Read(read),
            Ok(Err(failure)) => match self.context(deadline) {
                Err(out_of_time) if !was_first => Attempt::NotTried(out_of_time),
                _ => Attempt::Failed(failure),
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
    Tried(Marks, Attempt<Seen>),
}

enum Marks {
    First,
    /// The baseline before cannot be read.
    Again,
}

enum Attempt<T> {
    Read(T),
    Failed(Failure),
    /// The unit keeps its turn in the next round.
    NotTried(Failure),
}

/// atelier stopped in the middle of a unit.
struct Panicked;

impl From<Panicked> for Failure {
    fn from(_: Panicked) -> Self {
        Failure::new(Code::InternalError)
    }
}

/// A mistake in reading one unit, which text from outside can set off, does not
/// stop the others.
fn unless_it_panics<T>(ask: impl FnOnce() -> T) -> Result<T, Panicked> {
    catch_unwind(AssertUnwindSafe(ask)).map_err(|_| Panicked)
}
