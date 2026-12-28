use super::exit::{AllRead, Exit};
use super::ledger::{
    Baseline, Content, DoneRun, Fail, Item, Ledger, OpenRun, RecordedClass, Scope, ScopeId, State,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub(super) const LEASE: u64 = 60 * 60;
/// The code of a unit that was not tried because the time ended.
pub(super) const OUT_OF_TIME: &str = "budget_exhausted";
const KEEP_DONE: u64 = 30 * 24 * 60 * 60;
const KEEP_OPEN: u64 = 24 * 60 * 60;

/// A started round: what each scope looked like before it was read.
#[derive(Debug, Clone)]
pub struct Ticket {
    gen: u64,
    at: u64,
    scopes: Vec<TicketScope>,
    forgotten: Vec<Forgotten>,
    skips_checks: bool,
}

/// Work that nobody finished in a scope that left the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forgotten {
    pub scope: ScopeId,
    pub pending: usize,
    /// Handed out, also when the lease has ended.
    pub claimed: usize,
}

#[derive(Debug, Clone)]
pub struct TicketScope {
    id: ScopeId,
    baseline: Option<Baseline>,
    memo: Option<Value>,
    recorded: Vec<Map<String, Value>>,
}

impl Ticket {
    /// The longest unread scope comes first.
    pub fn scopes(&self) -> &[TicketScope] {
        &self.scopes
    }

    /// The job has checks that this version does not know, so the round cannot
    /// tell that nothing changed.
    pub fn skipping_checks(self, skips_checks: bool) -> Self {
        Ticket {
            skips_checks,
            ..self
        }
    }

    pub(super) fn into_forgotten(self) -> Vec<Forgotten> {
        self.forgotten
    }
}

impl TicketScope {
    pub fn id(&self) -> &ScopeId {
        &self.id
    }

    pub fn has_baseline(&self) -> bool {
        self.baseline.is_some()
    }

    pub fn memo(&self) -> Option<&Value> {
        self.memo.as_ref()
    }

    /// The facts of the items in the scope, whatever their state.
    pub fn recorded(&self) -> &[Map<String, Value>] {
        &self.recorded
    }
}

#[derive(Debug)]
pub struct Found {
    pub key: String,
    pub facts: Map<String, Value>,
    pub untrusted: Map<String, Value>,
    pub truncated: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Stays until someone fixes it.
    Fix,
    /// May pass by itself.
    Transient,
}

impl Class {
    /// A code this version does not know has to be fixed.
    pub fn of(code: &str) -> Self {
        match code {
            "timeout" | "network" | "rate_limited" | "server_error" | "budget_exhausted" => {
                Class::Transient
            }
            _ => Class::Fix,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Class::Fix => "fix",
            Class::Transient => "transient",
        }
    }
}

#[derive(Debug)]
pub struct Failure {
    pub code: String,
    pub class: Class,
}

impl Failure {
    pub fn new(code: &str) -> Self {
        Failure {
            code: code.to_string(),
            class: Class::of(code),
        }
    }
}

/// A scope read to the end. Without a `memo` the stored one stays.
#[derive(Debug)]
pub struct Scan {
    pub found: Vec<Found>,
    pub memo: Option<Value>,
    /// Whether `found` has every check that the job of this ledger skips.
    pub tells_skipped_checks: bool,
}

#[derive(Debug)]
pub enum Outcome {
    Complete(Scan),
    /// Tried, and could not be read to the end.
    Failed(Failure),
    /// Never tried. The scope keeps its turn in the next round.
    NotTried(Failure),
    /// Not tried before its baseline is marked. The scope keeps its turn in the
    /// next baseline.
    NoBaseline(Failure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaselineMark {
    Marked,
    /// The earlier baseline could not be read.
    Remade,
    /// The earlier baseline stays as it is.
    AlreadyMarked,
    /// The scope left the settings after the round started.
    Removed,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Pending,
    Quiet(AllRead),
    /// Nothing changed in the checks that this version knows. `told` when this
    /// round stored the items about the others and none of them waits.
    ChecksSkipped {
        told: bool,
    },
    Failed,
}

/// The ledger has no record of the round: its file was removed or replaced
/// after the round started. Nothing the round read may be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownRound;

#[derive(Debug)]
pub struct CommitReport {
    pub verdict: Verdict,
    pub added: usize,
    pub pending: usize,
    pub failures: Vec<UnitFailure>,
}

/// A unit that the round could not read to its end, and the code of the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitFailure {
    pub scope: ScopeId,
    pub code: String,
}

impl Ledger {
    /// Starts a round over `units`, the scopes in the settings. Scopes of known
    /// rules outside `units` are forgotten.
    pub fn begin(&mut self, units: &[ScopeId], now: u64) -> Ticket {
        let mut forgotten = Vec::new();
        self.scopes.known.retain(|id, scope| {
            let stays = units.contains(id);
            if !stays {
                forgotten.extend(scope.unfinished(id));
            }
            stays
        });
        for id in units {
            self.scopes.known.entry(id.clone()).or_default();
        }
        self.runs
            .open
            .retain(|_, run| now.saturating_sub(run.at) < KEEP_OPEN);
        self.gen += 1;
        let run = OpenRun {
            at: now,
            extra: Map::new(),
        };
        self.runs.open.insert(self.gen, run);

        let mut scopes: Vec<_> = self.scopes.known.iter().collect();
        scopes.sort_by_key(|(_, scope)| scope.gen);
        let scopes = scopes.into_iter().map(|(id, scope)| TicketScope {
            id: id.clone(),
            baseline: scope.baseline.clone(),
            memo: scope.memo.clone(),
            recorded: scope
                .items
                .values()
                .map(|item| item.content.facts.clone())
                .collect(),
        });
        Ticket {
            gen: self.gen,
            at: now,
            scopes: scopes.collect(),
            forgotten,
            skips_checks: false,
        }
    }

    /// Merges what a round read. A ticket scope counts as failed without an
    /// outcome, and when the round read it in vain and a later failure stays.
    pub fn commit(
        &mut self,
        ticket: &Ticket,
        mut outcomes: BTreeMap<ScopeId, Outcome>,
        now: u64,
    ) -> Result<CommitReport, UnknownRound> {
        self.expect_open(ticket)?;
        let all_read = AllRead::prove(&ticket.scopes, &outcomes);
        let mut added = 0;
        let mut told = false;
        let mut failures = Vec::new();
        for before in &ticket.scopes {
            let outcome = outcomes.remove(&before.id);
            let code = match &outcome {
                Some(Outcome::Complete(_)) => None,
                Some(
                    Outcome::Failed(failure)
                    | Outcome::NotTried(failure)
                    | Outcome::NoBaseline(failure),
                ) => Some(failure.code.clone()),
                None => Some("unknown".to_string()),
            };
            let mut scope = self.scopes.known.get_mut(&before.id);
            let current = scope
                .as_mut()
                .filter(|scope| ticket.gen > scope.gen && before.baseline == scope.baseline);
            if let (Some(scope), Some(outcome)) = (current, outcome) {
                if matches!(outcome, Outcome::Complete(_) | Outcome::Failed(_)) {
                    scope.gen = ticket.gen;
                }
                if let Outcome::Complete(scan) = &outcome {
                    told |= scan.tells_skipped_checks;
                }
                added += scope.apply(outcome, now);
            }
            let left = || Some(scope?.fail.as_ref()?.code.clone());
            failures.extend(code.or_else(left).map(|code| UnitFailure {
                scope: before.id.clone(),
                code,
            }));
        }

        let pending = self.count(|state| *state == State::Pending);
        let verdict = match all_read.filter(|_| failures.is_empty()) {
            _ if pending > 0 => Verdict::Pending,
            Some(_) if ticket.skips_checks => Verdict::ChecksSkipped { told },
            Some(proof) => Verdict::Quiet(proof),
            None => Verdict::Failed,
        };
        self.runs.unclaimed = match verdict {
            Verdict::Pending => self.runs.unclaimed.saturating_add(1),
            Verdict::Quiet(_) | Verdict::ChecksSkipped { .. } | Verdict::Failed => 0,
        };
        self.runs.open.remove(&ticket.gen);
        let done = self.runs.done.get_or_insert_with(DoneRun::default);
        if ticket.gen > done.gen {
            done.gen = ticket.gen;
            done.at = ticket.at;
            done.end = now;
            done.exit = Exit::of_round(&verdict).code();
        }
        Ok(CommitReport {
            verdict,
            added,
            pending,
            failures,
        })
    }

    /// Marks what is there now as seen.
    pub fn mark_baseline(
        &mut self,
        ticket: &Ticket,
        id: &ScopeId,
        memo: Option<Value>,
        now: u64,
    ) -> Result<BaselineMark, UnknownRound> {
        self.expect_open(ticket)?;
        let Some(scope) = self.scopes.known.get_mut(id) else {
            return Ok(BaselineMark::Removed);
        };
        if scope.baseline.is_some() {
            return Ok(BaselineMark::AlreadyMarked);
        }
        scope.baseline = Some(Baseline {
            at: now,
            extra: Map::new(),
        });
        scope.memo = memo;
        scope.fail = None;
        scope.gen = scope.gen.max(ticket.gen);
        Ok(BaselineMark::Marked)
    }

    /// Replaces a baseline that its rule cannot read. Items stay, and so does a
    /// baseline that changed after the round started.
    pub fn remake_baseline(
        &mut self,
        ticket: &Ticket,
        id: &ScopeId,
        memo: Option<Value>,
        now: u64,
    ) -> Result<BaselineMark, UnknownRound> {
        self.expect_open(ticket)?;
        let Some(scope) = self.scopes.known.get_mut(id) else {
            return Ok(BaselineMark::Removed);
        };
        let unchanged = ticket.scopes.iter().any(|before| {
            before.id == *id && before.baseline == scope.baseline && before.memo == scope.memo
        });
        if !unchanged {
            return Ok(BaselineMark::AlreadyMarked);
        }
        scope.baseline.get_or_insert_default().at = now;
        scope.memo = memo;
        scope.fail = None;
        scope.gen = scope.gen.max(ticket.gen);
        Ok(BaselineMark::Remade)
    }

    /// Puts a scope whose baseline could not be read behind the others.
    pub fn pass_turn(&mut self, ticket: &Ticket, id: &ScopeId) -> Result<(), UnknownRound> {
        self.expect_open(ticket)?;
        if let Some(scope) = self.scopes.known.get_mut(id) {
            scope.gen = scope.gen.max(ticket.gen);
        }
        Ok(())
    }

    /// Ends a round that only marked baselines.
    pub fn finish_baseline(&mut self, ticket: &Ticket) -> Result<(), UnknownRound> {
        self.expect_open(ticket)?;
        self.runs.open.remove(&ticket.gen);
        Ok(())
    }

    pub fn memo(&self, id: &ScopeId) -> Option<&Value> {
        self.scopes.known.get(id)?.memo.as_ref()
    }

    /// The verified facts of the items that wait in a scope, in the order they
    /// are handed out.
    pub fn pending_facts(&self, id: &ScopeId) -> Vec<&Map<String, Value>> {
        let items = self.scopes.known.get(id).map(|scope| &scope.items);
        let mut pending: Vec<_> = items
            .into_iter()
            .flatten()
            .filter(|(_, item)| item.state == State::Pending)
            .collect();
        pending.sort_by_key(|(key, item)| item.turn(id, key));
        let facts = pending.into_iter().map(|(_, item)| &item.content.facts);
        facts.collect()
    }

    fn expect_open(&self, ticket: &Ticket) -> Result<(), UnknownRound> {
        let open = self.runs.open.contains_key(&ticket.gen);
        open.then_some(()).ok_or(UnknownRound)
    }

    pub(super) fn count(&self, matching: impl Fn(&State) -> bool) -> usize {
        let items = self.scopes.known.values().flat_map(|s| s.items.values());
        items.filter(|item| matching(&item.state)).count()
    }
}

impl Scope {
    fn unfinished(&self, id: &ScopeId) -> Option<Forgotten> {
        let count = |matching: fn(&State) -> bool| {
            let items = self.items.values();
            items.filter(|item| matching(&item.state)).count()
        };
        let forgotten = Forgotten {
            scope: id.clone(),
            pending: count(|state| matches!(state, State::Pending)),
            claimed: count(|state| matches!(state, State::Claimed { .. })),
        };
        (forgotten.pending + forgotten.claimed > 0).then_some(forgotten)
    }

    /// Returns the number of items not seen before.
    fn apply(&mut self, outcome: Outcome, now: u64) -> usize {
        match outcome {
            Outcome::Failed(failure)
            | Outcome::NotTried(failure)
            | Outcome::NoBaseline(failure) => {
                self.record_failure(failure, now);
                0
            }
            Outcome::Complete(Scan { found, memo, .. }) => {
                self.fail = None;
                self.memo = memo.or_else(|| self.memo.take());
                self.merge(found, now)
            }
        }
    }

    fn record_failure(&mut self, failure: Failure, now: u64) {
        let fail = self.fail.get_or_insert_with(|| Fail {
            code: failure.code.clone(),
            class: RecordedClass::Known(failure.class),
            since: now,
            count: 0,
            extra: Map::new(),
        });
        fail.count = fail.count.saturating_add(1);
        if failure.class == Class::Fix || fail.code == OUT_OF_TIME {
            fail.code = failure.code;
            fail.class = RecordedClass::Known(failure.class);
        }
    }

    fn merge(&mut self, found: Vec<Found>, now: u64) -> usize {
        let mut present: BTreeMap<_, _> = found
            .into_iter()
            .map(|found| {
                let content = Content {
                    facts: found.facts,
                    untrusted: found.untrusted,
                    truncated: found.truncated,
                };
                (found.key, content)
            })
            .collect();
        self.items.retain(|key, item| match present.remove(key) {
            Some(content) => {
                item.observe(content, now);
                true
            }
            None => item.outlives_absence(now),
        });
        let added = present.len();
        let new = present.into_iter();
        self.items
            .extend(new.map(|(key, content)| (key, Item::pending(content, now))));
        added
    }
}

impl Item {
    fn observe(&mut self, content: Content, now: u64) {
        self.seen = now;
        match self.state {
            State::Done { .. } => return,
            State::Claimed { at } if lease_ended(at, now) => self.state = State::Pending,
            State::Claimed { .. } | State::Pending => {}
        }
        self.content = content;
    }

    fn outlives_absence(&self, now: u64) -> bool {
        match self.state {
            State::Pending => false,
            State::Claimed { at } => !lease_ended(at, now),
            State::Done { .. } => now.saturating_sub(self.seen) < KEEP_DONE,
        }
    }
}

pub(super) fn lease_ended(claimed_at: u64, now: u64) -> bool {
    now.saturating_sub(claimed_at) >= LEASE
}
