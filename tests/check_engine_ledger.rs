mod check_engine_mocks;

use atelier::check::core::engine::{
    BaselineMark, Class, Exit, Ledger, Outcome, Scan, UnknownRound, Verdict,
};
use check_engine_mocks::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[test]
fn commit_follows_the_merge_table() {
    let pending = item(json!({"state": "pending"}));
    let held = item(json!({"state": "claimed", "claimed": NOW - HOUR + 1, "tries": 1}));
    let expired = item(json!({"state": "claimed", "claimed": NOW - HOUR, "tries": 1}));
    let done = item(json!({"state": "done", "done": NOW - DAY}));
    let mut unseen = done.clone();
    unseen["seen"] = (NOW - 30 * DAY).into();
    let mut nearly = done.clone();
    nearly["seen"] = (NOW - 30 * DAY + 1).into();

    let cases = [
        ("absent", None, true, Some("pending")),
        ("pending", Some(&pending), true, Some("pending")),
        ("pending", Some(&pending), false, None),
        ("held", Some(&held), true, Some("claimed")),
        ("held", Some(&held), false, Some("claimed")),
        ("expired", Some(&expired), true, Some("pending")),
        ("expired", Some(&expired), false, None),
        ("done", Some(&unseen), true, Some("done")),
        ("done for 30 days", Some(&unseen), false, None),
        ("done", Some(&nearly), false, Some("done")),
    ];
    for (name, before, present, expected) in cases {
        let mut ledger = with_items(before.map_or(json!({}), |item| json!({"k": item})));
        let seen: &[&str] = if present { &["k"] } else { &[] };
        round(&mut ledger, complete(seen), NOW);

        let document = json_of(&ledger);
        let after = &at(&document, APP)["items"]["k"];
        let label = format!("{name}, present: {present}");
        assert_eq!(after["state"].as_str(), expected, "{label}");
        if present {
            assert_eq!(after["seen"], NOW, "{label}");
            assert_eq!(
                after["facts"] == json!({"fresh": true}),
                expected != Some("done")
            );
            let tries = before.map_or(json!(0), |item| item["tries"].clone());
            assert_eq!(after["tries"], tries, "{label}");
        }
    }
}

#[test]
fn a_late_older_round_is_dropped_whole() {
    let mut ledger = with_items(json!({"gone": item(json!({"state": "pending"}))}));
    let older = ledger.begin(&[scope(APP)], NOW);
    let newer = ledger.begin(&[scope(APP)], NOW);
    commit(&mut ledger, &newer, complete(&["new"]), NOW);
    let applied = at(&json_of(&ledger), APP).clone();

    for outcome in [complete(&["gone"]), failed("auth", Class::Fix)] {
        let mut ledger = ledger.clone();
        assert_eq!(commit(&mut ledger, &older, outcome, NOW), Verdict::Pending);
        assert_eq!(at(&json_of(&ledger), APP), &applied);
    }
}

#[test]
fn an_issue_only_a_dropped_round_saw_is_left_for_the_next_round() {
    let read = |keys: &[&str], cursor: u64| {
        Outcome::Complete(Scan {
            found: found(keys),
            memo: Some(json!({"cursor": cursor})),
            tells_skipped_checks: false,
        })
    };
    let newer_rounds = [
        (read(&[], 4), 1, vec![]),
        (failed("network", Class::Transient), 5, vec!["network"]),
    ];
    for (outcome, exit, left) in newer_rounds {
        let mut ledger = with_items(json!({}));
        round(&mut ledger, read(&[], 4), NOW);
        let older = ledger.begin(&[scope(APP)], NOW);
        let newer = ledger.begin(&[scope(APP)], NOW);
        commit(&mut ledger, &newer, outcome, NOW);
        let applied = at(&json_of(&ledger), APP).clone();

        let outcomes = BTreeMap::from([(scope(APP), read(&["issue-5"], 5))]);
        let dropped = ledger.commit(&older, outcomes, NOW).unwrap();
        assert_eq!(Exit::of_round(&dropped.verdict).code(), exit);
        let codes = dropped.failures.iter().map(|failure| &failure.code);
        assert_eq!(codes.collect::<Vec<_>>(), left);
        let document = json_of(&ledger);
        assert_eq!(at(&document, APP), &applied);
        assert_eq!(
            (&applied["items"], &applied["memo"]),
            (&json!({}), &json!({"cursor": 4}))
        );

        let next = ledger.begin(&[scope(APP)], NOW);
        assert_eq!(next.scopes()[0].memo(), Some(&json!({"cursor": 4})));
        let outcomes = BTreeMap::from([(scope(APP), read(&["issue-5"], 5))]);
        let report = ledger.commit(&next, outcomes, NOW).unwrap();
        assert_eq!((report.verdict, report.added), (Verdict::Pending, 1));
        let items = at(&json_of(&ledger), APP)["items"].clone();
        assert_eq!(items["issue-5"]["state"], "pending");
    }
}

#[test]
fn a_round_that_ends_late_does_not_replace_the_latest_end() {
    let mut ledger = with_items(json!({}));
    let first = ledger.begin(&[scope(APP)], NOW);
    ledger.begin(&[scope(APP)], NOW);
    let third = ledger.begin(&[scope(APP)], NOW);
    commit(&mut ledger, &third, complete(&["k"]), NOW + 1);
    let ended = json_of(&ledger)["runs"]["done"].clone();
    assert_eq!((&ended["gen"], &ended["exit"]), (&json!(3), &json!(0)));

    commit(&mut ledger, &first, failed("auth", Class::Fix), NOW + 2);
    let runs = &json_of(&ledger)["runs"];
    assert_eq!(
        (&runs["done"], &runs["open"]),
        (&ended, &json!({"2": {"at": NOW}}))
    );
}

#[test]
fn a_result_read_against_another_baseline_is_dropped() {
    let mut ledger = with_items(json!({}));
    let ticket = ledger.begin(&[scope(APP)], NOW);
    let mut document = json_of(&ledger);
    document["scopes"]["new.issue"][APP]["baseline"] = json!({"at": NOW});
    let mut ledger = load(document, NOW);

    commit(&mut ledger, &ticket, complete(&["old"]), NOW);
    assert_eq!(at(&json_of(&ledger), APP)["items"], json!({}));
}

#[test]
fn a_unit_removed_while_it_was_read_does_not_come_back() {
    let mut ledger = with_items(json!({"k": item(json!({"state": "pending"}))}));
    let ticket = ledger.begin(&[scope(APP)], NOW);
    ledger.begin(&[scope("example-org/other")], NOW);
    assert_eq!(at(&json_of(&ledger), APP), &Value::Null);

    let mark = ledger.mark_baseline(&ticket, &scope(APP), None, NOW);
    assert_eq!(mark, Ok(BaselineMark::Removed));
    commit(&mut ledger, &ticket, complete(&["k"]), NOW);
    assert_eq!(at(&json_of(&ledger), APP), &Value::Null);
}

#[test]
fn a_failure_keeps_items_and_counts_until_a_success() {
    let mut ledger = with_items(json!({"k": item(json!({"state": "pending"}))}));
    let items = at(&json_of(&ledger), APP)["items"].clone();
    let steps = [
        (failed("timeout", Class::Transient), "timeout"),
        (failed("network", Class::Transient), "timeout"),
        (failed("auth", Class::Fix), "auth"),
        (failed("timeout", Class::Transient), "auth"),
        (failed("repo_not_found", Class::Fix), "repo_not_found"),
    ];
    for (index, (outcome, code)) in steps.into_iter().enumerate() {
        let verdict = round(&mut ledger, outcome, NOW + index as u64);
        assert_eq!(verdict, Verdict::Pending);
        let document = json_of(&ledger);
        let class = if code == "timeout" {
            "transient"
        } else {
            "fix"
        };
        let expected = json!({"code": code, "class": class, "since": NOW, "count": index + 1});
        assert_eq!(at(&document, APP)["fail"], expected);
        assert_eq!(at(&document, APP)["items"], items);
    }
    round(&mut ledger, complete(&["k"]), NOW + 9);
    assert_eq!(at(&json_of(&ledger), APP)["fail"], Value::Null);
}

#[test]
fn only_a_fully_read_round_without_pending_items_is_quiet() {
    let both = [scope(APP), scope("example-org/other")];
    let cases = [
        (vec![complete(&[]), complete(&[])], 1),
        (vec![complete(&[]), complete(&["k"])], 0),
        (vec![failed("auth", Class::Fix), complete(&["k"])], 0),
        (vec![complete(&[]), failed("auth", Class::Fix)], 5),
        (vec![complete(&[])], 5),
        (vec![], 5),
    ];
    for (outcomes, exit) in cases {
        let mut ledger = load(json!({"schema": 1}), NOW);
        let ticket = ledger.begin(&both, NOW);
        let outcomes = both.iter().cloned().zip(outcomes).collect();
        let report = ledger.commit(&ticket, outcomes, NOW + 3).unwrap();
        assert_eq!(Exit::of_round(&report.verdict).code(), exit);
        let runs = &json_of(&ledger)["runs"];
        let expected = json!({"gen": 1, "at": NOW, "end": NOW + 3, "exit": exit});
        assert_eq!((&runs["done"], &runs["open"]), (&expected, &json!({})));
    }

    let mut ledger = load(json!({"schema": 1}), NOW);
    let ticket = ledger.begin(&[], NOW);
    let report = ledger.commit(&ticket, BTreeMap::new(), NOW).unwrap();
    assert_eq!(report.verdict, Verdict::Failed);
}

#[test]
fn a_ticket_lists_the_longest_unread_unit_first_with_its_memo() {
    let mut ledger = load(json!({"schema": 1}), NOW);
    let units = [scope("example-org/a"), scope("example-org/b")];
    let ticket = ledger.begin(&units, NOW);
    let memo = Some(json!({"floor": "412"}));
    ledger.mark_baseline(&ticket, &units[0], memo, NOW).unwrap();

    let next = ledger.begin(&units, NOW);
    let order: Vec<_> = next.scopes().iter().map(|s| s.id().unit()).collect();
    assert_eq!(order, ["example-org/b", "example-org/a"]);
    assert_eq!(next.scopes()[1].memo(), Some(&json!({"floor": "412"})));
    assert!(next.scopes()[1].has_baseline() && !next.scopes()[0].has_baseline());
}

#[test]
fn every_unit_gets_its_turn_when_a_round_can_only_read_one() {
    let units = ["a", "b", "c"].map(|name| scope(&format!("example-org/{name}")));
    let mut ledger = load(json!({"schema": 1}), NOW);
    let mut read = Vec::new();
    for _ in 0..6 {
        let ticket = ledger.begin(&units, NOW);
        let ids = ticket.scopes().iter().map(|scope| scope.id().clone());
        let outcomes = ids.enumerate().map(|(index, id)| match index {
            0 if read.len() % 2 == 0 => (id, complete(&[])),
            0 => (id, failed("timeout", Class::Transient)),
            _ => (id, not_tried()),
        });
        let outcomes = outcomes.collect();
        assert_eq!(
            ledger.commit(&ticket, outcomes, NOW).unwrap().verdict,
            Verdict::Failed
        );
        read.push(ticket.scopes()[0].id().unit().to_string());
    }
    let turns = ["a", "b", "c", "a", "b", "c"].map(|name| format!("example-org/{name}"));
    assert_eq!(read, turns);
    let document = json_of(&ledger);
    let fail = &at(&document, "example-org/b")["fail"];
    assert_eq!(
        (&fail["code"], &fail["count"]),
        (&json!("budget_exhausted"), &json!(1))
    );
}

#[test]
fn a_real_failure_is_not_hidden_by_the_time_that_ended_before() {
    let timeout = || failed("timeout", Class::Transient);
    let later = || failed("a_later_code", Class::Fix);
    for (outcomes, code, class) in [
        ([not_tried(), timeout()], "timeout", "transient"),
        ([timeout(), not_tried()], "timeout", "transient"),
        ([not_tried(), later()], "a_later_code", "fix"),
        ([later(), not_tried()], "a_later_code", "fix"),
        ([not_tried(), not_tried()], "budget_exhausted", "transient"),
    ] {
        let mut ledger = load(json!({"schema": 1}), NOW);
        for (outcome, now) in outcomes.into_iter().zip([NOW, NOW + HOUR]) {
            round(&mut ledger, outcome, now);
        }
        let fail = json!({"code": code, "class": class, "since": NOW, "count": 2});
        assert_eq!(at(&json_of(&ledger), APP)["fail"], fail);
    }
}

#[test]
fn a_round_that_did_not_try_a_unit_outdates_nothing() {
    let start = with_items(json!({"k": item(json!({"state": "pending"}))}));

    let mut ledger = start.clone();
    let older = ledger.begin(&[scope(APP)], NOW);
    let newer = ledger.begin(&[scope(APP)], NOW);
    commit(&mut ledger, &newer, not_tried(), NOW);
    commit(&mut ledger, &older, complete(&["new"]), NOW);
    let read = at(&json_of(&ledger), APP).clone();
    assert_eq!(read["items"]["new"]["state"], "pending");
    assert_eq!(
        (&read["items"]["k"], &read["fail"]),
        (&Value::Null, &Value::Null)
    );

    let mut ledger = start;
    let older = ledger.begin(&[scope(APP)], NOW);
    let newer = ledger.begin(&[scope(APP)], NOW);
    commit(&mut ledger, &newer, complete(&["new"]), NOW);
    let applied = at(&json_of(&ledger), APP).clone();
    commit(&mut ledger, &older, not_tried(), NOW);
    assert_eq!(at(&json_of(&ledger), APP), &applied);
}

#[test]
fn a_baseline_is_marked_once_and_outdates_rounds_already_reading() {
    let mut ledger = load(json!({"schema": 1}), NOW);
    let reading = ledger.begin(&[scope(APP)], NOW);
    round(&mut ledger, failed("baseline_required", Class::Fix), NOW);
    let first = ledger.begin(&[scope(APP)], NOW);
    let mark = ledger.mark_baseline(&first, &scope(APP), Some(json!({"floor": "7"})), NOW);
    assert_eq!(mark, Ok(BaselineMark::Marked));
    let marked = at(&json_of(&ledger), APP).clone();
    assert_eq!(marked["baseline"], json!({"at": NOW}));
    assert_eq!(marked["fail"], Value::Null);
    let done = json_of(&ledger)["runs"]["done"].clone();
    ledger.finish_baseline(&first).unwrap();
    assert_eq!(ledger.finish_baseline(&first), Err(UnknownRound));
    let runs = &json_of(&ledger)["runs"];
    assert_eq!((&runs["open"]["3"], &runs["done"]), (&Value::Null, &done));

    let second = ledger.begin(&[scope(APP)], NOW + 5);
    let mark = ledger.mark_baseline(&second, &scope(APP), Some(json!({"floor": "9"})), NOW + 5);
    assert_eq!(mark, Ok(BaselineMark::AlreadyMarked));
    commit(&mut ledger, &reading, complete(&["old"]), NOW + 5);
    assert_eq!(at(&json_of(&ledger), APP), &marked);
}

#[test]
fn a_memo_moves_only_with_a_complete_result() {
    let mut ledger = with_items(json!({}));
    let read = |memo| {
        Outcome::Complete(Scan {
            found: vec![],
            memo,
            tells_skipped_checks: false,
        })
    };
    for (outcome, expected) in [
        (read(Some(json!({"cursor": "1"}))), "1"),
        (failed("truncated", Class::Fix), "1"),
        (read(None), "1"),
        (read(Some(json!({"cursor": "2"}))), "2"),
    ] {
        round(&mut ledger, outcome, NOW);
        assert_eq!(at(&json_of(&ledger), APP)["memo"]["cursor"], expected);
    }
}

#[test]
fn unclaimed_counts_rounds_in_a_row_with_pending_items() {
    let mut ledger = with_items(json!({}));
    let unclaimed = |ledger: &Ledger| json_of(ledger)["runs"]["unclaimed"].clone();
    for expected in 1..=3 {
        round(&mut ledger, complete(&["k"]), NOW);
        assert_eq!(unclaimed(&ledger), expected);
    }
    round(&mut ledger, complete(&[]), NOW);
    assert_eq!(unclaimed(&ledger), 0);
}

#[test]
fn an_unfinished_round_is_kept_for_a_day() {
    let mut ledger = load(json!({"schema": 1}), NOW);
    ledger.begin(&[], NOW);
    ledger.begin(&[], NOW + DAY - 1);
    assert_eq!(json_of(&ledger)["runs"]["open"]["1"], json!({"at": NOW}));
    ledger.begin(&[], NOW + DAY);
    assert_eq!(json_of(&ledger)["runs"]["open"]["1"], Value::Null);
}

#[test]
fn times_ahead_of_the_clock_are_read_as_now() {
    let future = NOW + 365 * DAY;
    let claimed = item(json!({"state": "claimed", "claimed": u64::MAX, "tries": 1,
                              "first": future, "seen": future}));
    let done = item(json!({"state": "done", "done": future, "seen": future}));
    let mut document = json_of(&with_items(json!({"c": claimed, "d": done})));
    document["runs"] = json!({"open": {"3": {"at": future}},
                              "done": {"gen": 2, "at": future, "end": future, "exit": 1}});
    document["gen"] = json!(3);
    document["scopes"]["new.issue"][APP]["fail"] =
        json!({"code": "auth", "class": "fix", "since": future, "count": 1});

    let mut ledger = load(document, NOW);
    let read = json_of(&ledger).to_string();
    assert!(!read.contains(&future.to_string()) && !read.contains(&u64::MAX.to_string()));

    round(&mut ledger, complete(&["c"]), NOW + HOUR);
    assert_eq!(at(&json_of(&ledger), APP)["items"]["c"]["state"], "pending");
    round(&mut ledger, complete(&[]), NOW + 30 * DAY);
    assert_eq!(at(&json_of(&ledger), APP)["items"], json!({}));
}

#[test]
fn a_clock_that_goes_back_does_not_reorder_rounds() {
    let mut ledger = with_items(json!({}));
    let older = ledger.begin(&[scope(APP)], NOW);
    let newer = ledger.begin(&[scope(APP)], NOW - DAY);
    commit(&mut ledger, &newer, complete(&["new"]), NOW - DAY);
    commit(&mut ledger, &older, complete(&[]), NOW);
    assert_eq!(
        at(&json_of(&ledger), APP)["items"]["new"]["state"],
        "pending"
    );
}

#[test]
fn a_ledger_this_version_cannot_read_is_an_error() {
    for bad in [
        item(json!({"state": "paused"})),
        item(json!({"state": "claimed"})),
        item(json!({"state": "done"})),
        json!({"state": "pending"}),
        item(json!({"state": "pending", "claimed": NOW})),
        item(json!({"state": "pending", "done": NOW})),
        item(json!({"state": "pending", "result": "acted"})),
        item(json!({"state": "claimed", "claimed": NOW, "done": NOW})),
        item(json!({"state": "claimed", "claimed": NOW, "result": "acted"})),
        item(json!({"state": "done", "done": NOW, "claimed": NOW})),
    ] {
        let document = json!({"schema": 1, "scopes": {"new.issue": {APP: {"items": {"k": bad}}}}});
        assert!(Ledger::from_document(object(document), NOW).is_err());
    }
}

#[test]
fn a_round_number_below_one_already_used_is_an_error() {
    let read = |gen: Value, used: Value| {
        let mut document = object(json!({"schema": 1, "gen": gen}));
        document.extend(object(used));
        Ledger::from_document(document, NOW)
    };
    let uses = [
        json!({"scopes": {"new.issue": {APP: {"gen": 50}}}}),
        json!({"runs": {"open": {"50": {"at": NOW}}}}),
        json!({"runs": {"done": {"gen": 50, "at": NOW, "end": NOW, "exit": 1}}}),
    ];
    for used in uses {
        assert!(read(json!(49), used.clone()).is_err(), "{used}");
        assert!(read(json!(50), used.clone()).is_ok(), "{used}");
        let without_number = object(used);
        assert!(Ledger::from_document(without_number, NOW).is_err());
    }
    assert!(read(json!(u64::MAX), json!({})).is_err());
}

#[test]
fn counters_stop_at_their_limit() {
    let fail = json!({"code": "auth", "class": "fix", "since": NOW, "count": u64::MAX});
    let mut ledger = load(
        json!({"schema": 1, "runs": {"unclaimed": u64::MAX}, "scopes": {"new.issue": {APP: {
            "fail": fail, "items": {"k": item(json!({"state": "pending"}))}}}}}),
        NOW,
    );
    round(&mut ledger, failed("auth", Class::Fix), NOW);
    let document = json_of(&ledger);
    assert_eq!(document["runs"]["unclaimed"], u64::MAX);
    assert_eq!(at(&document, APP)["fail"]["count"], u64::MAX);
}

#[test]
fn a_class_of_a_later_version_is_kept_until_the_code_changes() {
    let fail = |code: &str, class: &str, count: u64| json!({"code": code, "class": class, "since": NOW, "count": count});
    let start = json!({"schema": 1, "scopes": {"new.issue": {APP: {
        "fail": fail("later", "hopeless", 1)}}}});
    let mut ledger = load(start, NOW);
    round(&mut ledger, failed("timeout", Class::Transient), NOW);
    assert_eq!(
        at(&json_of(&ledger), APP)["fail"],
        fail("later", "hopeless", 2)
    );
    round(&mut ledger, failed("auth", Class::Fix), NOW);
    assert_eq!(at(&json_of(&ledger), APP)["fail"], fail("auth", "fix", 3));

    let without = json!({"code": "auth", "since": NOW, "count": 1});
    let document = json!({"schema": 1, "scopes": {"new.issue": {APP: {"fail": without}}}});
    assert!(Ledger::from_document(object(document), NOW).is_err());
}

#[test]
fn unknown_fields_survive_rounds_and_baselines() {
    let original = planted_ledger();
    let total = planted(&original, &original);
    assert_eq!(total, 12);

    let mut ledger = load(original.clone(), NOW);
    let mut survived = vec![planted(&original, &json_of(&ledger))];
    let ticket = ledger.begin(&[scope(APP)], NOW);
    survived.push(planted(&original, &json_of(&ledger)));
    commit(&mut ledger, &ticket, failed("auth", Class::Fix), NOW);
    survived.push(planted(&original, &json_of(&ledger)));
    let ticket = ledger.begin(&[scope(APP)], NOW);
    ledger
        .mark_baseline(&ticket, &scope(APP), None, NOW)
        .unwrap();
    survived.push(planted(&original, &json_of(&ledger)));
    assert_eq!(survived, [total; 4]);

    round(&mut ledger, complete(&["p", "c", "d"]), NOW);
    let without_fail = total - 1;
    assert_eq!(planted(&original, &json_of(&ledger)), without_fail);
}

#[test]
fn numbers_keep_every_digit_wherever_they_are() {
    let field = format!(r#""x_future":{{"deep":[{{"n":[{NUMBERS}]}}]}}"#);
    let item = format!(
        r#"{{"state":"pending","first":1,"seen":1,"tries":0,
            "facts":{{{field}}},"untrusted":{{{field}}},{field}}}"#
    );
    let text = format!(
        r#"{{"schema":1,{field},"runs":{{{field}}},"scopes":{{
            "pr.ready":{{"{APP}":{{{field}}}}},
            "new.issue":{{"{APP}":{{"memo":{{{field}}},"items":{{"k":{item}}},{field}}}}}}}}}"#
    );
    let ledger = load(serde_json::from_str(&text).unwrap(), NOW);
    let written = json_of(&ledger).to_string();
    assert_eq!(text.matches(&field).count(), 8);
    assert_eq!(written.matches(&field).count(), 8, "{written}");
}

#[test]
fn a_repo_spelled_another_way_is_the_same_unit() {
    let mut ledger = with_items(json!({
        "p": item(json!({"state": "pending"})),
        "c": item(json!({"state": "claimed", "claimed": NOW - MINUTE})),
        "d": item(json!({"state": "done", "done": NOW - 9, "result": "acted"})),
    }));
    let marked = ledger.begin(&[scope(APP)], NOW);
    let memo = Some(json!({"floor": "7"}));
    ledger
        .mark_baseline(&marked, &scope(APP), memo, NOW)
        .unwrap();
    round(&mut ledger, failed("auth", Class::Fix), NOW);
    let before = at(&json_of(&ledger), APP).clone();

    let respelled = scope("Example-Org/App");
    let ticket = ledger.begin(std::slice::from_ref(&respelled), NOW);
    assert!(ticket.scopes()[0].has_baseline());
    assert_eq!(ticket.scopes()[0].memo(), Some(&json!({"floor": "7"})));
    assert_eq!(at(&json_of(&ledger), APP), &before);
    let mark = ledger.mark_baseline(&ticket, &respelled, None, NOW);
    assert_eq!(mark, Ok(BaselineMark::AlreadyMarked));

    let outcomes = BTreeMap::from([(respelled, complete(&["p", "c", "d"]))]);
    let report = ledger.commit(&ticket, outcomes, NOW).unwrap();
    assert_eq!((report.added, report.failures), (0, vec![]));
    let document = json_of(&ledger);
    let units = document["scopes"]["new.issue"].as_object().unwrap();
    assert_eq!(units.keys().collect::<Vec<_>>(), [APP]);
    let state = |key: &str| units[APP]["items"][key]["state"].clone();
    assert_eq!(["p", "c", "d"].map(state), ["pending", "claimed", "done"]);
}

#[test]
fn a_ledger_with_one_repo_under_two_spellings_is_an_error() {
    let read = |rule: &str, units: Value| {
        let document = json!({"schema": 1, "scopes": {rule: units}});
        Ledger::from_document(object(document), NOW)
    };
    let error = read("new.issue", json!({APP: {}, "Example-Org/App": {}})).unwrap_err();
    assert!(
        error.contains("new.issue") && error.contains(APP),
        "{error}"
    );

    assert!(read("health.check", json!({"intake": {}, "Intake": {}})).is_ok());
    let single = read("new.issue", json!({"Example-Org/App": {"memo": 3}})).unwrap();
    assert_eq!(at(&json_of(&single), APP)["memo"], 3);
}
