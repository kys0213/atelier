//! Rounds that overlap, fail and die in a random but repeatable order.

mod check_engine_mocks;

use atelier::check::core::engine::{Class, Outcome, Scan, ScopeId, Ticket, Verdict};
use check_engine_mocks::*;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const RUNS: u64 = 300;
const STEPS: usize = 150;
const OVERLAP: usize = 3;
const UNITS: [&str; 2] = [APP, "example-org/other"];

/// xorshift64
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

/// A unit whose reads return only what is after the cursor in the memo.
#[derive(Default)]
struct Unit {
    created: u64,
    open: BTreeSet<u64>,
    /// Every issue that was ever in the ledger.
    recorded: BTreeSet<u64>,
    /// The latest started round whose result was applied.
    applied: usize,
}

enum Read {
    Complete { issues: BTreeSet<u64>, cursor: u64 },
    Failed,
    NotTried,
}

struct Started {
    number: usize,
    ticket: Ticket,
    /// Empty until the round has read.
    reads: Vec<Read>,
}

struct World {
    document: Value,
    now: u64,
    units: [Unit; 2],
    rounds: usize,
    running: Vec<Started>,
    quiet: usize,
    late: usize,
}

fn ids() -> [ScopeId; 2] {
    UNITS.map(scope)
}

fn cursor(memo: Option<&Value>) -> u64 {
    memo.map_or(0, |memo| memo["cursor"].as_u64().unwrap())
}

impl World {
    fn new() -> Self {
        World {
            document: json!({"schema": 1}),
            now: NOW,
            units: Default::default(),
            rounds: 0,
            running: Vec::new(),
            quiet: 0,
            late: 0,
        }
    }

    fn begin(&mut self) {
        let mut ledger = load(self.document.clone(), self.now);
        let ticket = ledger.begin(&ids(), self.now);
        self.document = json_of(&ledger);
        self.rounds += 1;
        self.running.push(Started {
            number: self.rounds,
            ticket,
            reads: Vec::new(),
        });
    }

    fn read(&mut self, index: usize, mut fate: impl FnMut() -> usize) {
        let started = &mut self.running[index];
        let reads = ids().into_iter().zip(&self.units).map(|(id, unit)| {
            let mut scopes = started.ticket.scopes().iter();
            let before = cursor(scopes.find(|scope| *scope.id() == id).unwrap().memo());
            match fate() {
                0 | 1 => Read::Failed,
                2 => Read::NotTried,
                _ => {
                    let issues: BTreeSet<_> = unit.open.range(before + 1..).copied().collect();
                    let cursor = issues.last().copied().unwrap_or(before);
                    Read::Complete { issues, cursor }
                }
            }
        });
        started.reads = reads.collect();
    }

    fn commit(&mut self, index: usize) {
        let started = self.running.remove(index);
        let outcomes = started.reads.iter().map(|read| match read {
            Read::Complete { issues, cursor } => {
                let keys: Vec<_> = issues.iter().map(u64::to_string).collect();
                let keys: Vec<_> = keys.iter().map(String::as_str).collect();
                Outcome::Complete(Scan {
                    found: found(&keys),
                    memo: Some(json!({"cursor": cursor})),
                    tells_skipped_checks: false,
                })
            }
            Read::Failed => failed("network", Class::Transient),
            Read::NotTried => not_tried(),
        });
        let outcomes: BTreeMap<_, _> = ids().into_iter().zip(outcomes).collect();
        let mut ledger = load(self.document.clone(), self.now);
        let report = ledger.commit(&started.ticket, outcomes, self.now).unwrap();
        self.document = json_of(&ledger);
        self.quiet += usize::from(matches!(report.verdict, Verdict::Quiet(_)));

        for ((name, unit), read) in UNITS.iter().zip(&mut self.units).zip(&started.reads) {
            let scope = at(&self.document, name);
            for (key, item) in scope["items"].as_object().unwrap() {
                assert_eq!(item["state"], "pending", "nobody took {key}");
                unit.recorded.insert(key.parse().unwrap());
            }
            if matches!(report.verdict, Verdict::Quiet(_)) {
                assert_eq!(scope["fail"], Value::Null, "quiet next to a failure");
            }
            if started.number > unit.applied {
                if let Read::Complete { issues, .. } = read {
                    assert!(issues.is_subset(&unit.recorded), "lost what it read");
                }
                if !matches!(read, Read::NotTried) {
                    unit.applied = started.number;
                }
            } else {
                self.late += 1;
            }
        }
    }

    fn step(&mut self, random: &mut Random) {
        let unit = random.below(UNITS.len());
        let round = random.below(OVERLAP);
        match random.below(12) {
            0..=2 if self.running.len() < OVERLAP => self.begin(),
            3 | 4 if round < self.running.len() => self.read(round, || random.below(6)),
            5..=7 if round < self.running.len() && !self.running[round].reads.is_empty() => {
                self.commit(round);
            }
            8 if round < self.running.len() => drop(self.running.remove(round)),
            9 => {
                let unit = &mut self.units[unit];
                unit.created += 1;
                unit.open.insert(unit.created);
            }
            10 | 11 => {
                let open = &mut self.units[unit].open;
                let closed = open.iter().nth(random.below(open.len().max(1))).copied();
                closed.map(|issue| open.remove(&issue));
            }
            _ => self.now += random.below(120) as u64,
        }
    }

    fn last_end(&self) -> u64 {
        let end = &self.document["runs"]["done"]["gen"];
        end.as_u64().unwrap_or(0)
    }

    fn assert_nothing_is_passed_over(&self) {
        for (name, unit) in UNITS.iter().zip(&self.units) {
            let scope = at(&self.document, name);
            let cursor = cursor(scope.get("memo"));
            let mut passed = unit.open.range(..=cursor);
            assert!(passed.all(|issue| unit.recorded.contains(issue)));
        }
    }
}

#[test]
fn overlapping_rounds_hide_no_failure_and_pass_over_no_issue() {
    let (mut quiet, mut late) = (0, 0);
    for seed in 1..=RUNS {
        let mut random = Random(seed);
        let mut world = World::new();
        for _ in 0..STEPS {
            let ended = world.last_end();
            world.step(&mut random);
            assert!(world.last_end() >= ended, "the latest end went back");
            world.assert_nothing_is_passed_over();
        }
        world.running.clear();
        world.begin();
        world.read(0, || 5);
        world.commit(0);
        let mut units = world.units.iter();
        assert!(units.all(|unit| unit.open.is_subset(&unit.recorded)));
        quiet += world.quiet;
        late += world.late;
    }
    assert!(quiet > 100 && late > 100, "quiet {quiet}, late {late}");
}
