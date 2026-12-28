//! Fixtures for the ledger tests. `#![allow(dead_code)]` because each test
//! binary uses only a subset.
#![allow(dead_code)]

use atelier::check::core::engine::{
    Class, Failure, Found, Ledger, Outcome, Scan, ScopeId, Ticket, Verdict,
};
use atelier::config::core::checks::Rule;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub const NOW: u64 = 1_798_000_000;
pub const MINUTE: u64 = 60;
pub const HOUR: u64 = 60 * MINUTE;
pub const DAY: u64 = 24 * HOUR;
pub const APP: &str = "example-org/app";

pub fn scope(unit: &str) -> ScopeId {
    ScopeId::new(Rule::NewIssue, unit)
}

pub fn object(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

pub fn load(document: Value, now: u64) -> Ledger {
    Ledger::from_document(object(document), now).unwrap()
}

pub fn json_of(ledger: &Ledger) -> Value {
    Value::Object(ledger.to_document())
}

pub fn found(keys: &[&str]) -> Vec<Found> {
    keys.iter()
        .map(|key| Found {
            key: key.to_string(),
            facts: object(json!({"fresh": true})),
            untrusted: object(json!({"title": key})),
            truncated: vec!["title".to_string()],
        })
        .collect()
}

pub fn complete(keys: &[&str]) -> Outcome {
    Outcome::Complete(Scan {
        found: found(keys),
        memo: None,
        tells_skipped_checks: false,
    })
}

pub fn failed(code: &str, class: Class) -> Outcome {
    Outcome::Failed(Failure {
        code: code.to_string(),
        class,
    })
}

pub fn not_tried() -> Outcome {
    Outcome::NotTried(Failure {
        code: "budget_exhausted".to_string(),
        class: Class::Transient,
    })
}

pub fn commit(ledger: &mut Ledger, ticket: &Ticket, outcome: Outcome, now: u64) -> Verdict {
    ledger
        .commit(ticket, BTreeMap::from([(scope(APP), outcome)]), now)
        .unwrap()
        .verdict
}

pub fn round(ledger: &mut Ledger, outcome: Outcome, now: u64) -> Verdict {
    let ticket = ledger.begin(&[scope(APP)], now);
    commit(ledger, &ticket, outcome, now)
}

pub fn with_items(items: Value) -> Ledger {
    load(
        json!({"schema": 1, "scopes": {"new.issue": {APP: {"items": items}}}}),
        NOW,
    )
}

pub fn item(fields: Value) -> Value {
    let mut item = json!({"first": NOW - DAY, "seen": NOW - HOUR, "tries": 0,
                          "facts": {}, "untrusted": {}});
    item.as_object_mut().unwrap().extend(object(fields));
    item
}

pub fn at<'a>(document: &'a Value, unit: &str) -> &'a Value {
    &document["scopes"]["new.issue"][unit]
}

/// Maps from an identifier, and data a round replaces as a whole.
pub const NOT_RECORDS: [&str; 7] = [
    "scopes",
    "new.issue",
    "open",
    "items",
    "facts",
    "untrusted",
    "memo",
];

/// Numbers that neither `u64` nor `f64` can hold, as serde_json writes them.
pub const NUMBERS: &str = "18446744073709551616,-123456789012345678901234567890,1.50,\
                           0.1234567890123456789012,1e+400,2.5e-7";

pub fn plant(value: &mut Value, name: &str) {
    if let Value::Object(object) = value {
        for (name, child) in object.iter_mut() {
            plant(child, name);
        }
        if !NOT_RECORDS.contains(&name) {
            let field = format!(r#"{{"nested": [1, {{"a": null}}, {NUMBERS}]}}"#);
            object.insert("x_future".into(), serde_json::from_str(&field).unwrap());
        }
    }
}

/// Counts planted fields, failing where a surviving object lost its own.
pub fn planted(before: &Value, after: &Value) -> usize {
    let (Value::Object(before), Value::Object(after)) = (before, after) else {
        return 0;
    };
    let own = before.get("x_future");
    assert_eq!(own, after.get("x_future").filter(|_| own.is_some()));
    let children = before.iter().filter(|(name, _)| *name != "x_future");
    let survived = children.filter_map(|(name, child)| Some(planted(child, after.get(name)?)));
    survived.sum::<usize>() + usize::from(own.is_some())
}

pub fn planted_ledger() -> Value {
    let mut original = json!({
        "schema": 1, "gen": 4,
        "runs": {"open": {"4": {"at": NOW - 5}}, "unclaimed": 1,
                 "done": {"gen": 3, "at": NOW - 9, "end": NOW - 8, "exit": 0}},
        "scopes": {
            "new.issue": {APP: {
                "gen": 3, "baseline": {"at": NOW - DAY}, "memo": {"floor": "4"},
                "fail": {"code": "timeout", "class": "transient", "since": NOW - 9, "count": 1},
                "items": {
                    "p": item(json!({"state": "pending"})),
                    "c": item(json!({"state": "claimed", "claimed": NOW - HOUR})),
                    "d": item(json!({"state": "done", "done": NOW - 9, "result": "acted"}))}}},
            "pr.ready": {APP: {"shape": ["of", "a", "newer", "version"]}}
        }
    });
    plant(&mut original, "");
    original
}
