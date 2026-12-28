use super::{item_key, CheckRule, Ongoing, ScanContext};
use crate::check::core::engine::{
    Class, Condition, FailingUnit, Failure, Found, Ledger, Scan, ScopeId,
};
use crate::config::core::checks::Rule;
use crate::config::core::key::Job;
use crate::config::core::settings::Settings;
use crate::shared::store::Document;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::borrow::Borrow;

const MINUTE: u64 = 60;
const DAY: u64 = 24 * 60 * MINUTE;
const ROUND_LIMIT: u64 = 10 * MINUTE;
const TRANSIENT_LIMIT: u64 = 30 * MINUTE;
const TRANSIENT_ROUNDS: u64 = 2;
const WAITING_LIMIT: u64 = 60 * MINUTE;
const UNCLAIMED_ROUNDS: u64 = 3;

/// Failures that other jobs left in their ledgers.
pub struct HealthCheck {
    pub jobs: Vec<WatchedJob>,
}

pub struct WatchedJob {
    pub job: Job,
    pub ledger: Document,
    /// The units in the settings.
    pub units: Vec<WatchedUnit>,
}

pub struct WatchedUnit {
    pub scope: ScopeId,
    pub name: String,
}

impl WatchedUnit {
    /// The units of the checks of a job.
    pub fn of(job: Job, settings: &Settings) -> Vec<Self> {
        let units = |rule| {
            let names = settings.units(rule).into_iter();
            names.map(move |name| WatchedUnit {
                scope: ScopeId::new(rule, &name),
                name,
            })
        };
        settings.rules(job).into_iter().flat_map(units).collect()
    }
}

impl CheckRule for HealthCheck {
    fn rule(&self) -> Rule {
        Rule::HealthCheck
    }

    fn units(&self) -> Vec<String> {
        let jobs = self.jobs.iter();
        jobs.map(|watched| watched.job.name().to_string()).collect()
    }

    fn needs_baseline(&self) -> bool {
        false
    }

    /// A ledger that cannot be read is something found, not a failed scan.
    fn scan(
        &self,
        unit: &str,
        memo: Option<&Value>,
        context: &ScanContext,
    ) -> Result<Scan, Failure> {
        let mut jobs = self.jobs.iter();
        let watched = jobs.find(|watched| watched.job.name() == unit);
        let watched = watched.expect("every unit is a watched job");
        let seen = watched.look(context.now);
        Ok(judge(watched.job, &watched.units, &seen, memo, context.now))
    }

    fn baseline(
        &self,
        _unit: &str,
        _recorded: &[Map<String, Value>],
        _context: &ScanContext,
    ) -> Result<super::Seen, Failure> {
        Ok(super::Seen {
            memo: None,
            amount: None,
        })
    }

    fn describe_baseline(&self, _memo: Option<&Value>) -> Option<String> {
        None
    }

    fn ongoing(&self, now: u64) -> Vec<Ongoing> {
        let jobs = self.jobs.iter();
        jobs.flat_map(|watched| watched.ongoing(now)).collect()
    }
}

enum Seen {
    NoLedger,
    Unreadable,
    Read(Condition),
}

impl WatchedJob {
    fn look(&self, now: u64) -> Seen {
        match self.ledger.read() {
            Ok(None) => Seen::NoLedger,
            Ok(Some(document)) => Ledger::from_document(document, now)
                .map_or(Seen::Unreadable, |ledger| Seen::Read(ledger.condition())),
            Err(_) => Seen::Unreadable,
        }
    }

    fn ongoing(&self, now: u64) -> Vec<Ongoing> {
        let Seen::Read(condition) = self.look(now) else {
            return Vec::new();
        };
        let failing = needing_help(condition.failing, &self.units, now);
        failing
            .map(|(unit, failing)| Ongoing {
                job: self.job,
                unit: unit.name.clone(),
                failing,
            })
            .collect()
    }
}

/// When the failures that a ledger does not date began. An entry goes away with
/// its failure.
#[derive(Default, Serialize, Deserialize)]
struct Memo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    round_unfinished: Option<Unfinished>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ledger_unreadable: Option<Unreadable>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    items_unclaimed: Option<Unclaimed>,
}

/// `after` is the latest round that ended.
#[derive(Serialize, Deserialize)]
struct Unfinished {
    after: u64,
    since: u64,
}

#[derive(Serialize, Deserialize)]
struct Unreadable {
    since: u64,
}

/// `rounds` is the latest count. It falls only when the work was taken.
#[derive(Serialize, Deserialize)]
struct Unclaimed {
    since: u64,
    rounds: u64,
}

impl Memo {
    fn read(memo: Option<&Value>) -> Self {
        let memo = memo.and_then(|memo| serde_json::from_value(memo.clone()).ok());
        memo.unwrap_or_default()
    }

    fn next(self, seen: &Seen, now: u64) -> Self {
        match seen {
            Seen::NoLedger => Memo::default(),
            Seen::Unreadable => Memo {
                ledger_unreadable: self.ledger_unreadable.or(Some(Unreadable { since: now })),
                ..self
            },
            Seen::Read(condition) => Memo {
                round_unfinished: unfinished(condition, self.round_unfinished, now),
                ledger_unreadable: None,
                items_unclaimed: unclaimed(condition, self.items_unclaimed, now),
            },
        }
    }
}

/// Goes on until a round that started later has ended, for that one has read
/// what the others left unread.
fn unfinished(condition: &Condition, before: Option<Unfinished>, now: u64) -> Option<Unfinished> {
    let after = condition.last_ended;
    let same = before.filter(|before| before.after == after);
    same.or_else(|| {
        let open = condition.open.iter();
        let dead = open
            .filter(|round| round.gen > after && now.saturating_sub(round.at) >= ROUND_LIMIT)
            .map(|round| round.at);
        let since = dead.min()?;
        Some(Unfinished { after, since })
    })
}

fn unclaimed(condition: &Condition, before: Option<Unclaimed>, now: u64) -> Option<Unclaimed> {
    let rounds = condition.unclaimed;
    let oldest = condition.oldest_pending?;
    if rounds < UNCLAIMED_ROUNDS || now.saturating_sub(oldest) < WAITING_LIMIT {
        return None;
    }
    let same = before.filter(|before| before.rounds <= rounds);
    let since = same.map_or(oldest, |before| before.since);
    Some(Unclaimed { since, rounds })
}

fn needs_help(unit: &FailingUnit, now: u64) -> bool {
    match unit.class {
        Class::Fix => true,
        Class::Transient => {
            unit.consecutive >= TRANSIENT_ROUNDS
                && now.saturating_sub(unit.since) >= TRANSIENT_LIMIT
        }
    }
}

/// The units in the settings with a failure that does not pass by itself.
pub fn needing_help<F: Borrow<FailingUnit>>(
    failing: impl IntoIterator<Item = F>,
    units: &[WatchedUnit],
    now: u64,
) -> impl Iterator<Item = (&WatchedUnit, F)> {
    failing.into_iter().filter_map(move |failing| {
        let known: &FailingUnit = failing.borrow();
        let unit = units.iter().find(|unit| unit.scope == known.scope)?;
        needs_help(known, now).then_some((unit, failing))
    })
}

fn judge(job: Job, units: &[WatchedUnit], seen: &Seen, memo: Option<&Value>, now: u64) -> Scan {
    let memo = Memo::read(memo).next(seen, now);
    let mut troubles = Vec::new();
    match seen {
        Seen::NoLedger => {}
        Seen::Unreadable => {
            let began = memo.ledger_unreadable.iter();
            troubles.extend(began.map(|it| Trouble::of_job("ledger_unreadable", it.since)));
        }
        Seen::Read(condition) => {
            let began = memo.round_unfinished.iter();
            troubles.extend(began.map(|it| Trouble::of_job("round_unfinished", it.since)));
            let began = memo.items_unclaimed.iter();
            troubles.extend(began.map(|it| Trouble::of_job("items_unclaimed", it.since)));
            let failing = needing_help(&condition.failing, units, now);
            troubles.extend(failing.map(|(unit, failing)| Trouble {
                unit: Some(unit),
                code: &failing.code,
                class: failing.class,
                since: failing.since,
            }));
        }
    }
    let found = troubles.iter().map(|trouble| trouble.found(job, now));
    Scan {
        found: found.collect(),
        memo: Some(serde_json::to_value(&memo).expect("a memo has string keys")),
    }
}

struct Trouble<'a> {
    /// `None` when it is about the whole job.
    unit: Option<&'a WatchedUnit>,
    code: &'a str,
    class: Class,
    since: u64,
}

impl<'a> Trouble<'a> {
    fn of_job(code: &'a str, since: u64) -> Self {
        Trouble {
            unit: None,
            code,
            class: Class::Fix,
            since,
        }
    }

    fn found(&self, job: Job, now: u64) -> Found {
        let days = now.saturating_sub(self.since) / DAY;
        let rule = self.unit.map(|unit| unit.scope.rule().name());
        let identity = [
            rule.unwrap_or(""),
            self.unit.map_or("", |unit| unit.scope.unit()),
            self.code,
            &self.since.to_string(),
            &days.to_string(),
        ];
        let name = self.unit.map(|unit| unit.name.as_str());
        let facts: [(&str, Value); 7] = [
            ("job", job.name().into()),
            ("rule", rule.into()),
            ("failed_unit", name.into()),
            ("code", self.code.into()),
            ("class", self.class.name().into()),
            ("since", self.since.into()),
            ("days", days.into()),
        ];
        let facts = facts.into_iter();
        Found {
            key: item_key(Rule::HealthCheck, job.name(), &identity),
            facts: facts.map(|(name, fact)| (name.to_string(), fact)).collect(),
            untrusted: Map::new(),
            truncated: Vec::new(),
        }
    }
}
