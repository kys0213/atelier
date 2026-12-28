mod check_engine_mocks;

use atelier::check::core::engine::{Acked, Ledger, Ticket, UnknownRound, Verdict};
use atelier::shared::store::{AtelierHome, Document, StoreError, Updated};
use check_engine_mocks::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Duration;
use tempfile::TempDir;

#[derive(Debug)]
enum Failed {
    Store(StoreError),
    Round,
}

impl From<StoreError> for Failed {
    fn from(error: StoreError) -> Self {
        Failed::Store(error)
    }
}

impl From<UnknownRound> for Failed {
    fn from(_: UnknownRound) -> Self {
        Failed::Round
    }
}

struct Stored {
    _home: TempDir,
    document: Document,
}

impl Stored {
    fn new() -> Self {
        let home = TempDir::new().unwrap();
        let document = AtelierHome::new(Some(home.path().into()))
            .unwrap()
            .document("ledger.json", 1);
        Stored {
            _home: home,
            document,
        }
    }

    /// One pending item, one in progress and one done, all after a baseline.
    fn with_items() -> Self {
        let stored = Self::new();
        let items = json!({
            "p": item(json!({"state": "pending"})),
            "c": item(json!({"state": "claimed", "claimed": NOW, "tries": 1})),
            "d": item(json!({"state": "done", "done": NOW - 9, "result": "acted"})),
        });
        let scope = json!({"baseline": {"at": NOW - DAY}, "items": items});
        let ledger = json!({"schema": 1, "scopes": {"new.issue": {APP: scope}}});
        fs::create_dir(stored.path().parent().unwrap()).unwrap();
        fs::write(stored.path(), ledger.to_string()).unwrap();
        stored
    }

    fn path(&self) -> &Path {
        self.document.path()
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&fs::read(self.path()).unwrap()).unwrap()
    }

    /// `meanwhile` runs between reading the file and writing it.
    fn update<T>(
        &self,
        change: impl FnOnce(&mut Ledger) -> Result<T, UnknownRound>,
        meanwhile: impl FnOnce(),
    ) -> Result<Updated<T>, Failed> {
        self.document.update(Duration::ZERO, |document| {
            let mut ledger = Ledger::from_document(document.clone(), NOW).unwrap();
            let value = change(&mut ledger)?;
            *document = ledger.to_document();
            meanwhile();
            Ok(value)
        })
    }

    fn begin(&self, meanwhile: impl FnOnce()) -> Result<Updated<Ticket>, Failed> {
        self.update(|ledger| Ok(ledger.begin(&[scope(APP)], NOW)), meanwhile)
    }

    fn commit(
        &self,
        ticket: &Ticket,
        keys: &[&str],
        meanwhile: impl FnOnce(),
    ) -> Result<Verdict, Failed> {
        let outcomes = BTreeMap::from([(scope(APP), complete(keys))]);
        let commit = |ledger: &mut Ledger| ledger.commit(ticket, outcomes, NOW);
        self.update(commit, meanwhile)
            .map(|updated| updated.value.verdict)
    }
}

fn is_file_changed<T>(result: &Result<T, Failed>) -> bool {
    matches!(result, Err(Failed::Store(StoreError::FileChanged { .. })))
}

#[test]
fn a_ledger_changed_or_removed_while_a_round_writes_is_not_overwritten() {
    for step in ["begin", "commit"] {
        for removed in [false, true] {
            let stored = Stored::with_items();
            let ticket = stored.begin(|| {}).unwrap().value;
            let mut theirs = stored.json();
            theirs["theirs"] = true.into();
            let outsider = || {
                if removed {
                    fs::remove_file(stored.path()).unwrap();
                } else {
                    fs::write(stored.path(), theirs.to_string()).unwrap();
                }
            };
            let refused = match step {
                "begin" => is_file_changed(&stored.begin(outsider)),
                _ => is_file_changed(&stored.commit(&ticket, &["new"], outsider)),
            };
            assert!(refused, "{step}, removed: {removed}");
            assert_eq!(stored.path().exists(), !removed, "{step}");
            if !removed {
                assert_eq!(stored.json(), theirs, "{step}");
            }
        }
    }
}

#[test]
fn the_round_after_a_refused_commit_takes_over() {
    let stored = Stored::with_items();
    let ticket = stored.begin(|| {}).unwrap().value;
    let before = stored.json();
    let respaced = || fs::write(stored.path(), format!("{before:#} ")).unwrap();
    assert!(is_file_changed(&stored.commit(
        &ticket,
        &["p", "c", "d", "new"],
        respaced
    )));
    assert_eq!(stored.json(), before);
    assert_eq!(before["runs"]["open"], json!({"1": {"at": NOW}}));

    let next = stored.begin(|| {}).unwrap().value;
    let verdict = stored.commit(&next, &["p", "c", "d", "new"], || {});
    assert_eq!(verdict.unwrap(), Verdict::Pending);
    let after = stored.json();
    let items = &at(&after, APP)["items"];
    let states = ["p", "c", "d", "new"].map(|key| items[key]["state"].clone());
    assert_eq!(states, ["pending", "claimed", "done", "pending"]);
    assert_eq!(
        (&items["c"]["tries"], &items["c"]["claimed"]),
        (&json!(1), &json!(NOW))
    );
    assert_eq!(items.as_object().unwrap().len(), 4);
}

#[test]
fn a_round_does_not_end_in_a_ledger_that_never_started_it() {
    let stored = Stored::with_items();
    let old = stored.json();
    let ticket = stored.begin(|| {}).unwrap().value;

    fs::write(stored.path(), old.to_string()).unwrap();
    assert!(matches!(
        stored.commit(&ticket, &[], || {}),
        Err(Failed::Round)
    ));
    assert_eq!(stored.json(), old);

    fs::remove_file(stored.path()).unwrap();
    assert!(matches!(
        stored.commit(&ticket, &[], || {}),
        Err(Failed::Round)
    ));
    let mark = |ledger: &mut Ledger| ledger.mark_baseline(&ticket, &scope(APP), None, NOW);
    assert!(matches!(stored.update(mark, || {}), Err(Failed::Round)));
    assert!(!stored.path().exists());
}

#[test]
fn a_ledger_made_anew_asks_for_a_baseline_again() {
    let stored = Stored::with_items();
    let kept = stored.begin(|| {}).unwrap();
    assert!(kept.created.is_none() && kept.value.scopes()[0].has_baseline());

    fs::remove_file(stored.path()).unwrap();
    let anew = stored.begin(|| {}).unwrap();
    assert_eq!(anew.created.as_deref(), Some(stored.path()));
    assert!(!anew.value.scopes()[0].has_baseline());
}

#[test]
fn items_are_handed_out_only_once_due_is_written() {
    let stored = Stored::with_items();
    let theirs = format!("{:#}", stored.json());
    let outsider = || fs::write(stored.path(), &theirs).unwrap();
    let due = |ledger: &mut Ledger| Ok(ledger.claim(NOW));

    assert!(is_file_changed(&stored.update(due, outsider)));
    let handed = stored.update(due, || {}).unwrap().value.items;
    assert_eq!((handed.len(), handed[0].attempt), (1, 1));
    assert_eq!(handed[0].key, "p");

    let ack = |ledger: &mut Ledger| Ok(ledger.ack(&["p".to_string()], None, NOW));
    let respaced = || fs::write(stored.path(), format!("{} ", stored.json())).unwrap();
    assert!(is_file_changed(&stored.update(ack, respaced)));
    assert_eq!(
        stored.update(ack, || {}).unwrap().value,
        [Acked::Done(None)]
    );
}
