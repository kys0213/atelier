mod check_engine_mocks;

use atelier::check::core::engine::{AckResult, Acked, Ledger, Ticket};
use check_engine_mocks::*;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn due_hands_out_ten_at_a_time_oldest_first() {
    let mut items = Map::new();
    for index in 0..40u64 {
        let first = NOW - DAY + index / 2;
        let pending = item(json!({"state": "pending", "first": first}));
        items.insert(format!("k{:02}", 39 - index), pending);
    }
    let mut expected: Vec<_> = items
        .iter()
        .map(|(key, item)| (item["first"].as_u64().unwrap(), key.clone()))
        .collect();
    expected.sort();

    let mut ledger = with_items(Value::Object(items));
    let mut handed = Vec::new();
    for (count, in_progress, remaining) in [
        (10, 0, 30),
        (10, 10, 20),
        (10, 20, 10),
        (10, 30, 0),
        (0, 40, 0),
    ] {
        let due = ledger.claim(NOW);
        let numbers = (due.items.len(), due.in_progress, due.pending_remaining);
        assert_eq!(numbers, (count, in_progress, remaining));
        for item in due.items {
            assert_eq!((item.attempt, item.lease_expires_at), (1, NOW + HOUR));
            assert_eq!((item.scope, item.observed_at), (scope(APP), NOW - HOUR));
            handed.push(item.key);
        }
    }
    let expected: Vec<_> = expected.into_iter().map(|(_, key)| key).collect();
    assert_eq!(handed, expected);
}

#[test]
fn an_expired_item_found_again_is_a_second_attempt() {
    let mut ledger = with_items(json!({"k": item(json!({"state": "pending"}))}));
    ledger.claim(NOW);
    assert!(ledger.claim(NOW + 2 * HOUR).items.is_empty());
    round(&mut ledger, complete(&["k"]), NOW + 2 * HOUR);
    assert_eq!(ledger.claim(NOW + 2 * HOUR).items[0].attempt, 2);
}

#[test]
fn attempts_stop_at_their_limit() {
    let pending = item(json!({"state": "pending", "tries": u32::MAX}));
    let mut ledger = with_items(json!({"k": pending}));
    assert_eq!(ledger.claim(NOW).items[0].attempt, u32::MAX);
}

#[test]
fn ack_accepts_any_known_item_and_never_lowers_a_result() {
    let mut ledger = with_items(json!({
        "p": item(json!({"state": "pending"})),
        "c": item(json!({"state": "claimed", "claimed": NOW - DAY})),
        "future": item(json!({"state": "done", "done": 5, "result": "deferred"})),
    }));
    let keys = ["p", "nope", "c", "future"].map(String::from);
    let deferred = Some(AckResult::Other("deferred".to_string()));
    let expected = [
        Acked::Done(None),
        Acked::UnknownKey,
        Acked::Done(None),
        Acked::Done(deferred),
    ];
    assert_eq!(ledger.ack(&keys, None, NOW), expected);

    let mut result = |given| {
        ledger.ack(&keys, given, NOW + 1);
        let items = at(&json_of(&ledger), APP)["items"].clone();
        assert_eq!(items["future"]["result"], "deferred");
        assert_eq!(
            (&items["p"]["done"], &items["future"]["done"]),
            (&json!(NOW), &json!(5))
        );
        items["p"]["result"].clone()
    };
    assert_eq!(result(None), Value::Null);
    assert_eq!(result(Some(AckResult::Checked)), "checked");
    assert_eq!(result(Some(AckResult::Acted)), "acted");
    assert_eq!(result(Some(AckResult::Checked)), "acted");
    assert_eq!(result(None), "acted");
}

#[test]
fn due_resets_the_unclaimed_rounds_even_without_items() {
    for keys in [&["k"][..], &[]] {
        let mut ledger = with_items(json!({}));
        round(&mut ledger, complete(keys), NOW);
        ledger.claim(NOW);
        assert_eq!(json_of(&ledger)["runs"]["unclaimed"], 0);
    }
}

#[test]
fn unknown_fields_survive_due_and_ack() {
    let original = planted_ledger();
    let total = planted(&original, &original);
    let mut ledger = load(original.clone(), NOW);
    ledger.claim(NOW);
    assert_eq!(planted(&original, &json_of(&ledger)), total);
    let keys = ["p", "c", "d"].map(String::from);
    ledger.ack(&keys, Some(AckResult::Acted), NOW);
    assert_eq!(planted(&original, &json_of(&ledger)), total);
}

#[test]
fn numbers_keep_every_digit_from_the_ledger_to_due_and_ack() {
    let numbers: Value = serde_json::from_str(&format!("[{NUMBERS}]")).unwrap();
    let pending = item(json!({"state": "pending", "facts": {"n": numbers},
                              "untrusted": {"n": numbers}, "x_future": {"n": numbers}}));
    let mut ledger = with_items(json!({"k": pending}));

    let due = ledger.claim(NOW);
    assert_eq!(due.items[0].facts["n"].to_string(), format!("[{NUMBERS}]"));
    assert_eq!(due.items[0].untrusted["n"], numbers);
    assert_eq!(
        ledger.ack(&["k".to_string()], None, NOW),
        [Acked::Done(None)]
    );

    let ledger = load(json_of(&ledger), NOW);
    let written = at(&json_of(&ledger), APP)["items"]["k"].to_string();
    assert_eq!(written.matches(NUMBERS).count(), 3, "{written}");
}

#[test]
fn an_item_in_progress_outlives_another_spelling_of_its_repo() {
    let respelled = scope("Example-Org/App");
    let read_as_respelled = |ledger: &mut Ledger, keys: &[&str]| {
        let ticket = ledger.begin(std::slice::from_ref(&respelled), NOW);
        let outcomes = BTreeMap::from([(respelled.clone(), complete(keys))]);
        ledger.commit(&ticket, outcomes, NOW).unwrap()
    };
    let mut ledger = with_items(json!({"k": item(json!({"state": "pending"}))}));
    assert_eq!(ledger.claim(NOW).items.len(), 1);

    assert_eq!(read_as_respelled(&mut ledger, &["k", "new"]).added, 1);
    let due = ledger.claim(NOW);
    let handed: Vec<_> = due.items.iter().map(|item| item.key.as_str()).collect();
    assert_eq!((handed, due.in_progress), (vec!["new"], 1));

    assert_eq!(
        ledger.ack(&["k".to_string()], None, NOW),
        [Acked::Done(None)]
    );
    read_as_respelled(&mut ledger, &["k", "new"]);
    assert!(ledger.claim(NOW).items.is_empty());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    BeginA,
    CommitA,
    BeginB,
    CommitB,
    DueFirst,
    DueSecond,
    Ack,
    IssuesChange,
}

const STEPS: [Step; 8] = [
    Step::BeginA,
    Step::CommitA,
    Step::BeginB,
    Step::CommitB,
    Step::DueFirst,
    Step::DueSecond,
    Step::Ack,
    Step::IssuesChange,
];

#[derive(Clone)]
struct World {
    document: Value,
    issues: [&'static str; 2],
    rounds: BTreeMap<Step, (Ticket, u64, [&'static str; 2])>,
    newest: Option<(u64, [&'static str; 2])>,
    leases: BTreeMap<String, u64>,
    done: BTreeSet<String>,
    trail: Vec<Step>,
}

impl World {
    fn play(mut self, step: Step, now: u64) -> Self {
        self.trail.push(step);
        let mut ledger = load(self.document.clone(), now);
        match step {
            Step::BeginA | Step::BeginB => {
                let ticket = ledger.begin(&[scope(APP)], now);
                let order = self.rounds.len() as u64;
                self.rounds.insert(step, (ticket, order, self.issues));
            }
            Step::CommitA | Step::CommitB => {
                let begun = if step == Step::CommitA {
                    Step::BeginA
                } else {
                    Step::BeginB
                };
                let (ticket, order, issues) = &self.rounds[&begun];
                commit(&mut ledger, ticket, complete(issues), now);
                self.newest = self.newest.max(Some((*order, *issues)));
            }
            Step::DueFirst | Step::DueSecond => {
                for item in ledger.claim(now).items {
                    let trail = &self.trail;
                    let (_, current) = self.newest.unwrap();
                    assert!(current.contains(&item.key.as_str()), "gone item: {trail:?}");
                    assert!(!self.done.contains(&item.key), "done item: {trail:?}");
                    let lease = self.leases.insert(item.key, now + HOUR);
                    assert!(lease.is_none_or(|end| end <= now), "held item: {trail:?}");
                }
            }
            Step::Ack => {
                let keys: Vec<_> = self.leases.keys().cloned().collect();
                let known = ledger.ack(&keys, None, now);
                let acked = keys
                    .into_iter()
                    .zip(known)
                    .filter(|(_, acked)| *acked != Acked::UnknownKey);
                self.done.extend(acked.map(|(key, _)| key));
            }
            Step::IssuesChange => self.issues = ["stays", "opens"],
        }
        self.document = json_of(&ledger);
        let items = &at(&self.document, APP)["items"];
        for key in &self.done {
            assert_eq!(items[key]["state"], "done", "{:?}", self.trail);
        }
        for key in self.newest.iter().flat_map(|(_, issues)| issues) {
            assert!(items[*key].is_object(), "lost {key}: {:?}", self.trail);
        }
        self
    }

    fn explore(&self, pace: u64) -> usize {
        let played = |step| self.trail.contains(&step);
        let ready = STEPS.into_iter().filter(|step| {
            !played(*step)
                && (*step != Step::CommitA || played(Step::BeginA))
                && (*step != Step::CommitB || played(Step::BeginB))
                && (*step != Step::DueSecond || played(Step::DueFirst))
        });
        let now = NOW + self.trail.len() as u64 * pace;
        if self.trail.len() == STEPS.len() {
            return 1;
        }
        ready
            .map(|step| self.clone().play(step, now).explore(pace))
            .sum()
    }
}

#[test]
fn every_interleaving_keeps_the_promises() {
    let start = World {
        document: json!({"schema": 1}),
        issues: ["stays", "closes"],
        rounds: BTreeMap::new(),
        newest: None,
        leases: BTreeMap::new(),
        done: BTreeSet::new(),
        trail: Vec::new(),
    };
    for pace in [MINUTE, HOUR / 2, HOUR] {
        assert_eq!(start.explore(pace), 5_040);
    }
}
