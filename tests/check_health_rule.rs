mod check_engine_mocks;

use atelier::check::core::engine::{Acked, Due, Exit, Ledger, Runner, ScopeId, Ticket};
use atelier::check::core::rules::health_check::{HealthCheck, WatchedJob, WatchedUnit};
use atelier::check::core::rules::CheckRule;
use atelier::config::core::checks::{Rule, SkippedChecks};
use atelier::config::core::key::Job;
use atelier::shared::clock::Clock;
use atelier::shared::store::{AtelierHome, Document};
use check_engine_mocks::*;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct FakeClock {
    start: Instant,
    now: Cell<u64>,
}

impl Clock for FakeClock {
    fn now(&self) -> u64 {
        self.now.get()
    }

    fn instant(&self) -> Instant {
        self.start
    }
}

struct Fixture {
    home: TempDir,
    clock: FakeClock,
    /// The unknown checks in the settings.
    unknown: RefCell<Vec<String>>,
}

impl Fixture {
    fn new() -> Self {
        Fixture {
            home: TempDir::new().unwrap(),
            clock: FakeClock {
                start: Instant::now(),
                now: Cell::new(NOW),
            },
            unknown: RefCell::default(),
        }
    }

    /// The ledger that `health` watches.
    fn watching(ledger: Value) -> Self {
        let fx = Self::new();
        fx.write(ledger);
        fx
    }

    fn document(&self, job: Job) -> Document {
        let home = AtelierHome::new(Some(self.home.path().into())).unwrap();
        home.document(&format!("state/{}.json", job.name()), 1)
    }

    fn json(&self, job: Job) -> Value {
        serde_json::from_slice(&fs::read(self.document(job).path()).unwrap()).unwrap()
    }

    fn write(&self, ledger: Value) {
        let path = self.document(Job::Intake).path().to_path_buf();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, ledger.to_string()).unwrap();
    }

    fn wait(&self, seconds: u64) {
        self.clock.now.set(self.clock.now() + seconds);
    }

    fn change<T>(&self, change: impl FnOnce(&mut Ledger, u64) -> T) -> T {
        let now = self.clock.now();
        let document = self.document(Job::Intake).read().unwrap();
        let document = document.unwrap_or_else(|| object(json!({"schema": 1})));
        let mut ledger = Ledger::from_document(document, now).unwrap();
        let value = change(&mut ledger, now);
        self.write(json_of(&ledger));
        value
    }

    /// A round that is killed unless the ticket is used.
    fn begin(&self) -> Ticket {
        self.change(|ledger, now| ledger.begin(&[scope(APP)], now))
    }

    fn end(&self, ticket: &Ticket, keys: &[&str]) {
        let outcomes = BTreeMap::from([(scope(APP), complete(keys))]);
        self.change(|ledger, now| ledger.commit(ticket, outcomes, now).unwrap());
    }

    fn round(&self, keys: &[&str]) {
        self.end(&self.begin(), keys);
    }

    fn failing_round(&self, code: &str) {
        let ticket = self.begin();
        let outcomes = BTreeMap::from([(scope(APP), failed(code))]);
        self.change(|ledger, now| ledger.commit(&ticket, outcomes, now).unwrap());
    }

    fn with_runner<T>(&self, act: impl FnOnce(&Runner) -> T) -> T {
        let unit = WatchedUnit {
            scope: ScopeId::new(Rule::NewIssue, APP),
            name: "Example-Org/App".to_string(),
        };
        let rule = HealthCheck {
            jobs: vec![WatchedJob {
                job: Job::Intake,
                ledger: Some(self.document(Job::Intake)),
                units: vec![unit],
                skipped_checks: SkippedChecks::new(self.unknown.borrow().clone()),
            }],
        };
        act(&Runner {
            ledger: &self.document(Job::Health),
            lock_wait: Duration::ZERO,
            rules: &[&rule as &dyn CheckRule],
            clock: &self.clock,
            skips_checks: false,
        })
    }

    /// Runs `health` and returns what waits then, by key.
    fn check(&self) -> BTreeMap<String, Value> {
        let report = self.with_runner(|runner| runner.run()).result.unwrap();
        let ledger = self.json(Job::Health);
        let items = ledger["scopes"]["health.check"]["intake"]["items"].clone();
        let mut items = object(items);
        items.retain(|_, item| item["state"] == "pending");
        let exit = Exit::of_round(&report.verdict).code();
        assert_eq!(exit, u8::from(items.is_empty()));
        let facts = items.into_iter();
        facts
            .map(|(key, item)| (key, item["facts"].clone()))
            .collect()
    }

    fn codes(&self) -> Vec<String> {
        let found = self.check();
        let codes = found.values().map(|facts| facts["code"].as_str().unwrap());
        codes.map(str::to_string).collect()
    }

    /// The key and the facts of the only item that waits.
    fn only(&self) -> (String, Value) {
        let mut found = self.check();
        assert_eq!(found.len(), 1, "{found:?}");
        found.pop_first().unwrap()
    }

    fn due(&self) -> Due {
        self.with_runner(|runner| runner.claim()).result.unwrap()
    }

    fn close(&self, key: &str) {
        self.due();
        assert_eq!(self.ack(key), [Acked::Done(None)]);
    }

    /// Rounds of `intake` in an hour in which nobody takes the work.
    fn hour_of_rounds(&self, keys: &[&str]) {
        for _ in 0..6 {
            self.wait(10 * MINUTE);
            self.round(keys);
        }
    }

    /// Someone takes up to ten items and finishes them.
    fn work_is_done(&self) {
        self.change(|ledger, now| {
            let taken = ledger.claim(now).items;
            let keys: Vec<_> = taken.into_iter().map(|item| item.key).collect();
            ledger.ack(&keys, None, now);
        });
    }

    fn work_is_done_of(&self, key: &str) {
        self.change(|ledger, now| ledger.ack(&[key.to_string()], None, now));
    }

    fn skips(&self, checks: &[&str]) {
        *self.unknown.borrow_mut() = checks.iter().map(|check| check.to_string()).collect();
    }

    fn memo(&self) -> Value {
        self.json(Job::Health)["scopes"]["health.check"]["intake"]["memo"].clone()
    }

    fn ack(&self, key: &str) -> Vec<Acked> {
        let keys = [key.to_string()];
        self.with_runner(|runner| runner.ack(&keys, None))
            .result
            .unwrap()
    }
}

fn open(rounds: &[(u64, u64)]) -> Value {
    let open: BTreeMap<_, _> = rounds
        .iter()
        .map(|(gen, at)| (gen.to_string(), json!({"at": at})))
        .collect();
    json!({"schema": 1, "gen": 9, "runs": {"open": open}})
}

fn unit_failure(code: &str, class: &str, since: u64, count: u64) -> Value {
    json!({"schema": 1, "scopes": {"new.issue": {APP:
        {"fail": {"code": code, "class": class, "since": since, "count": count}}}}})
}

fn unclaimed(rounds: u64, waiting_since: &[u64]) -> Value {
    let items: BTreeMap<_, _> = waiting_since
        .iter()
        .map(|first| {
            let item = item(json!({"state": "pending", "first": first}));
            (format!("item {first}"), item)
        })
        .collect();
    json!({"schema": 1, "runs": {"unclaimed": rounds},
           "scopes": {"new.issue": {APP: {"items": items}}}})
}

#[test]
fn rounds_that_keep_dying_are_one_failure_that_grows_older_by_the_day() {
    let fx = Fixture::new();
    let mut keys = BTreeSet::new();
    let mut days = BTreeSet::new();
    for hour in 0..=25 {
        fx.begin();
        fx.wait(10 * MINUTE);
        let (key, facts) = fx.only();
        assert_eq!(
            (&facts["code"], &facts["since"]),
            (&json!("round_unfinished"), &json!(NOW))
        );
        keys.insert(key);
        days.insert(facts["days"].as_u64().unwrap());
        assert_eq!(keys.len(), days.len(), "hour {hour}");
        fx.wait(50 * MINUTE);
    }
    let first = &fx.json(Job::Intake)["runs"]["open"]["1"];
    assert_eq!((first, days.len()), (&Value::Null, 2));
}

#[test]
fn a_round_has_ten_minutes_to_end() {
    for (age, codes) in [(599, vec![]), (600, vec!["round_unfinished"])] {
        let fx = Fixture::watching(open(&[(1, NOW - age)]));
        assert_eq!(fx.codes(), codes, "{age}");
    }
}

#[test]
fn several_dead_rounds_are_as_old_as_the_first() {
    let fx = Fixture::watching(open(&[
        (1, NOW - 2 * HOUR),
        (2, NOW - 3 * HOUR),
        (3, NOW - HOUR),
    ]));
    assert_eq!(fx.only().1["since"], NOW - 3 * HOUR);
}

#[test]
fn a_dead_round_is_over_once_a_later_one_ended() {
    let fx = Fixture::new();
    fx.begin();
    fx.wait(HOUR);
    assert_eq!(fx.codes(), ["round_unfinished"]);
    fx.round(&[]);
    assert!(fx.check().is_empty());

    let slow = fx.begin();
    fx.begin();
    fx.wait(HOUR);
    assert_eq!(fx.codes(), ["round_unfinished"]);
    fx.round(&[]);
    fx.end(&slow, &[]);
    assert!(fx.check().is_empty());
}

#[test]
fn a_baseline_does_not_end_the_failure_of_a_dead_round() {
    let fx = Fixture::new();
    fx.begin();
    fx.wait(HOUR);
    let ticket = fx.begin();
    fx.change(|ledger, now| {
        ledger
            .mark_baseline(&ticket, &scope(APP), None, now)
            .unwrap();
        ledger.finish_baseline(&ticket).unwrap();
    });
    assert_eq!(fx.codes(), ["round_unfinished"]);
    fx.round(&[]);
    assert!(fx.check().is_empty());
}

#[test]
fn rounds_that_die_after_a_long_pause_are_the_same_failure() {
    let fx = Fixture::new();
    fx.begin();
    fx.wait(HOUR);
    fx.check();
    fx.wait(2 * DAY);
    fx.begin();
    assert_eq!(fx.only().1["since"], NOW);
    fx.wait(HOUR);
    assert_eq!(fx.only().1["since"], NOW);
}

#[test]
fn rounds_that_die_after_a_recovery_are_a_new_failure() {
    let fx = Fixture::new();
    fx.begin();
    fx.wait(HOUR);
    let (first, _) = fx.only();
    fx.round(&[]);
    fx.begin();
    fx.wait(HOUR);
    let (second, facts) = fx.only();
    assert_ne!(first, second);
    assert_eq!(facts["since"], NOW + HOUR);
}

#[test]
fn a_failed_unit_is_told_when_waiting_does_not_help() {
    let half_hour = 30 * MINUTE;
    let two_hours = 120 * MINUTE;
    let cases = [
        ("timeout", "transient", 1, DAY, None),
        ("timeout", "transient", 2, half_hour - 1, None),
        ("timeout", "transient", 2, half_hour, Some("transient")),
        ("network", "transient", 9, half_hour, Some("transient")),
        ("server_error", "transient", 2, half_hour, Some("transient")),
        ("budget_exhausted", "transient", 1, DAY, None),
        ("budget_exhausted", "transient", 12, two_hours - 1, None),
        (
            "budget_exhausted",
            "transient",
            12,
            two_hours,
            Some("transient"),
        ),
        (
            "budget_exhausted",
            "transient",
            12,
            two_hours + 1,
            Some("transient"),
        ),
        ("auth", "fix", 1, 0, Some("fix")),
        ("a_later_code", "transient", 1, DAY, None),
        ("a_later_code", "transient", 2, half_hour, Some("transient")),
        ("a_later_code", "fix", 1, 0, Some("fix")),
        ("a_later_code", "a_later_class", 1, 0, Some("fix")),
    ];
    for (code, recorded, count, age, told) in cases {
        let fx = Fixture::watching(unit_failure(code, recorded, NOW - age, count));
        let found = fx.check();
        let found = found
            .values()
            .map(|facts| (&facts["code"], &facts["class"]));
        let expected = told.map(|class| (json!(code), json!(class)));
        let expected = expected.iter().map(|(code, class)| (code, class));
        assert!(found.eq(expected), "{code} {recorded} {count} {age}");
    }
}

#[test]
fn a_failure_that_turns_into_another_is_still_one_item() {
    let fx = Fixture::new();
    fx.failing_round("timeout");
    fx.wait(HOUR);
    fx.failing_round("timeout");
    let (first, facts) = fx.only();
    assert_eq!(
        (&facts["code"], &facts["class"]),
        (&json!("timeout"), &json!("transient"))
    );
    fx.failing_round("auth");
    let (second, facts) = fx.only();
    assert_ne!(first, second);
    assert_eq!(
        (&facts["code"], &facts["class"]),
        (&json!("auth"), &json!("fix"))
    );
    assert_eq!(facts["since"], NOW);
}

#[test]
fn a_unit_that_fails_again_after_a_recovery_is_a_new_failure() {
    let fx = Fixture::new();
    fx.failing_round("auth");
    let (first, _) = fx.only();
    fx.wait(HOUR);
    fx.round(&[]);
    assert!(fx.check().is_empty());
    fx.failing_round("auth");
    assert_ne!(fx.only().0, first);
}

#[test]
fn nothing_is_remembered_of_a_failure_that_is_over() {
    let ended = json!({"gen": 9, "at": NOW, "end": NOW, "exit": 1});
    let recoveries: [fn(&Fixture, Value); 2] = [
        |fx, ended| fx.write(json!({"schema": 1, "gen": 9, "runs": {"done": ended}})),
        |fx, _| fs::remove_file(fx.document(Job::Intake).path()).unwrap(),
    ];
    for recover in recoveries {
        for ledger in [
            open(&[(1, NOW - HOUR)]),
            unclaimed(3, &[NOW - HOUR]),
            json!({"schema": 1, "runs": 3}),
        ] {
            let fx = Fixture::watching(ledger);
            fx.only();
            assert_ne!(fx.memo(), json!({}));
            recover(&fx, ended.clone());
            assert!(fx.check().is_empty());
            assert_eq!(fx.memo(), json!({}));
        }
    }
}

#[test]
fn a_ledger_that_breaks_twice_is_two_failures() {
    let fx = Fixture::new();
    let mut keys = BTreeSet::new();
    for _ in 0..2 {
        fx.write(json!({"schema": 1, "scopes": 3}));
        let (key, facts) = fx.only();
        assert_eq!(facts["code"], "ledger_unreadable");
        assert_eq!(facts["since"], fx.clock.now());
        fx.wait(HOUR);
        assert_eq!(fx.only(), (key.clone(), facts));
        keys.insert(key);
        fx.write(json!({"schema": 1}));
        assert!(fx.check().is_empty());
    }
    assert_eq!(keys.len(), 2);
}

#[test]
fn a_ledger_that_cannot_be_read_hides_the_other_failures_until_it_can() {
    let mut ledger = unclaimed(3, &[NOW - 2 * HOUR]);
    ledger["gen"] = json!(9);
    ledger["runs"]["open"] = json!({"1": {"at": NOW - HOUR}});
    let fx = Fixture::watching(ledger.clone());
    let before = fx.check();
    assert_eq!(before.len(), 2);
    fx.write(json!({"schema": 1, "scopes": 3}));
    assert_eq!(fx.codes(), ["ledger_unreadable"]);
    fx.write(ledger);
    assert_eq!(fx.check(), before);
}

#[test]
fn a_recovery_is_remembered_while_the_ledger_cannot_be_read() {
    let fx = Fixture::watching(unclaimed(3, &[NOW - 2 * HOUR]));
    let (first, _) = fx.only();
    fx.write(unclaimed(1, &[NOW - 2 * HOUR]));
    assert!(fx.check().is_empty());
    fx.wait(MINUTE);
    fx.write(json!({"schema": 1, "scopes": 3}));
    assert_eq!(fx.codes(), ["ledger_unreadable"]);
    fx.wait(MINUTE);
    fx.write(unclaimed(3, &[NOW - 2 * HOUR]));
    let (second, facts) = fx.only();
    assert_ne!(first, second);
    assert_eq!(facts["since"], NOW);
}

#[test]
fn work_that_nobody_takes_is_told_after_three_rounds_and_an_hour() {
    let cases = [(3, HOUR - 1, false), (2, HOUR, false), (3, HOUR, true)];
    for (rounds, age, told) in cases {
        let fx = Fixture::watching(unclaimed(rounds, &[NOW - age, NOW]));
        let codes: &[&str] = if told { &["items_unclaimed"] } else { &[] };
        assert_eq!(fx.codes(), codes, "{rounds} {age}");
    }
}

#[test]
fn work_that_was_taken_does_not_count_as_waiting() {
    let claimed = item(json!({"state": "claimed", "claimed": NOW, "first": NOW - DAY}));
    let mut ledger = unclaimed(3, &[NOW]);
    ledger["scopes"]["new.issue"][APP]["items"]["taken"] = claimed;
    assert!(Fixture::watching(ledger).check().is_empty());
}

#[test]
fn work_that_nobody_takes_stays_one_failure_while_items_come_and_go() {
    let fx = Fixture::watching(unclaimed(3, &[NOW - 2 * HOUR, NOW - HOUR]));
    let (key, facts) = fx.only();
    assert_eq!(facts["since"], NOW - 2 * HOUR);
    fx.write(unclaimed(4, &[NOW - HOUR]));
    assert_eq!(fx.only(), (key, facts));
}

#[test]
fn work_that_waits_again_after_it_was_taken_is_a_new_failure() {
    let fx = Fixture::new();
    for _ in 0..7 {
        fx.round(&["k"]);
        fx.wait(10 * MINUTE);
    }
    let (first, facts) = fx.only();
    assert_eq!(
        (&facts["code"], &facts["since"]),
        (&json!("items_unclaimed"), &json!(NOW))
    );
    fx.change(|ledger, now| ledger.claim(now));
    assert!(fx.check().is_empty());
    for _ in 0..7 {
        fx.round(&["later"]);
        fx.wait(10 * MINUTE);
    }
    assert_ne!(fx.only().0, first);
}

#[test]
fn work_taken_between_two_checks_starts_a_new_failure() {
    let fx = Fixture::watching(unclaimed(3, &[NOW - 2 * HOUR]));
    let (first, _) = fx.only();
    fx.write(unclaimed(9, &[NOW - 2 * HOUR]));
    assert_eq!(fx.only().0, first);
    fx.write(unclaimed(4, &[NOW - HOUR]));
    let (second, facts) = fx.only();
    assert_ne!(first, second);
    assert_eq!(facts["since"], NOW);
}

const TWELVE: [&str; 12] = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"];

#[test]
fn work_left_over_after_some_was_taken_is_a_new_failure() {
    for seen_in_between in [true, false] {
        let fx = Fixture::new();
        fx.round(&TWELVE);
        fx.hour_of_rounds(&TWELVE);
        let (first, facts) = fx.only();
        assert_eq!(facts["since"], NOW);
        fx.close(&first);
        fx.wait(MINUTE);
        fx.work_is_done();
        if seen_in_between {
            assert!(fx.check().is_empty());
        }
        let seen = fx.clock.now();
        fx.hour_of_rounds(&TWELVE);
        let (second, facts) = fx.only();
        assert_ne!(first, second);
        let since = if seen_in_between {
            seen
        } else {
            fx.clock.now()
        };
        assert_eq!(facts["since"], since);

        fx.close(&second);
        for _ in 0..22 {
            fx.hour_of_rounds(&TWELVE);
            assert!(fx.check().is_empty());
        }
        fx.hour_of_rounds(&TWELVE);
        fx.hour_of_rounds(&TWELVE);
        let (_, facts) = fx.only();
        assert_eq!(
            (&facts["since"], &facts["days"]),
            (&json!(since), &json!(1))
        );
    }
}

#[test]
fn work_that_comes_back_after_its_lease_is_a_new_failure() {
    let fx = Fixture::new();
    fx.round(&["k"]);
    fx.hour_of_rounds(&["k"]);
    let (first, _) = fx.only();
    fx.close(&first);
    fx.change(|ledger, now| ledger.claim(now));
    assert!(fx.check().is_empty());
    let over = fx.clock.now();
    fx.hour_of_rounds(&["k"]);
    assert!(fx.check().is_empty());
    fx.hour_of_rounds(&["k"]);
    let (second, facts) = fx.only();
    assert_ne!(first, second);
    assert_eq!(facts["since"], over);

    fx.work_is_done();
    assert!(fx.check().is_empty());
    assert_eq!(fx.memo(), json!({}));
}

#[test]
fn a_clock_that_goes_back_does_not_hide_or_repeat_the_work_left_over() {
    let fx = Fixture::watching(unclaimed(5, &[NOW - 2 * HOUR]));
    let (first, _) = fx.only();
    fx.close(&first);
    fx.clock.now.set(NOW - 30 * MINUTE);
    assert!(fx.check().is_empty());

    fx.clock.now.set(NOW - DAY);
    fx.write(unclaimed(1, &[NOW - 2 * HOUR]));
    assert!(fx.check().is_empty());
    fx.clock.now.set(NOW);
    fx.write(unclaimed(3, &[NOW - 2 * HOUR]));
    let (second, facts) = fx.only();
    assert_ne!(first, second);
    assert_eq!(facts["since"], NOW - 2 * HOUR + 1);
    for _ in 0..3 {
        fx.wait(HOUR);
        assert_eq!(fx.only(), (second.clone(), facts.clone()));
    }

    fx.clock.now.set(NOW + 9 * DAY);
    fx.write(unclaimed(1, &[NOW - 2 * HOUR]));
    assert!(fx.check().is_empty());
    fx.clock.now.set(NOW + 4 * HOUR);
    fx.write(unclaimed(3, &[NOW - 2 * HOUR]));
    let (third, facts) = fx.only();
    assert_eq!(facts["since"], NOW + 4 * HOUR);
    fx.wait(HOUR);
    assert_eq!(fx.only().0, third);
}

#[test]
fn a_failure_while_the_clock_is_behind_does_not_bring_back_an_earlier_one() {
    let fx = Fixture::watching(unclaimed(3, &[NOW - 2 * HOUR]));
    let (first, _) = fx.only();
    fx.close(&first);
    fx.clock.now.set(NOW - DAY);
    for (rounds, told) in [(1, false), (3, true), (1, false)] {
        fx.write(unclaimed(rounds, &[NOW - 2 * DAY]));
        assert_eq!(!fx.check().is_empty(), told);
        fx.wait(MINUTE);
    }
    fx.clock.now.set(NOW);
    fx.write(unclaimed(3, &[NOW - 2 * HOUR]));
    assert_ne!(fx.only().0, first);
}

#[test]
fn work_found_after_a_recovery_counts_from_when_it_was_found() {
    let fx = Fixture::new();
    fx.round(&["old"]);
    fx.hour_of_rounds(&["old"]);
    fx.only();
    fx.change(|ledger, now| ledger.claim(now));
    assert!(fx.check().is_empty());
    fx.wait(20 * MINUTE);
    fx.round(&["old", "new"]);
    let found = fx.clock.now();
    fx.work_is_done_of("old");
    fx.hour_of_rounds(&["new"]);
    assert_eq!(fx.only().1["since"], found);
}

#[test]
fn a_memo_without_the_time_of_a_recovery_goes_on() {
    let fx = Fixture::watching(unclaimed(4, &[NOW - 2 * HOUR]));
    let memo = json!({"items_unclaimed": {"since": NOW - 2 * HOUR, "rounds": 4}});
    let health = json!({"schema": 1, "scopes": {"health.check": {"intake": {"memo": memo}}}});
    fs::write(fx.document(Job::Health).path(), health.to_string()).unwrap();
    let (first, facts) = fx.only();
    assert_eq!(facts["since"], NOW - 2 * HOUR);
    fx.write(unclaimed(3, &[NOW - 2 * HOUR]));
    let (second, facts) = fx.only();
    assert_ne!(first, second);
    assert_eq!(facts["since"], NOW);
}

#[test]
fn a_failure_that_goes_on_is_told_again_the_next_day() {
    let fx = Fixture::watching(unit_failure("auth", "fix", NOW, 1));
    let (key, _) = fx.only();
    fx.due();
    assert_eq!(fx.ack(&key), [Acked::Done(None)]);
    fx.wait(DAY - 1);
    assert!(fx.check().is_empty());
    fx.wait(1);
    let (next, facts) = fx.only();
    assert_ne!(next, key);
    assert_eq!(facts["days"], 1);
}

#[test]
fn a_unit_that_panics_in_every_round_is_told_once_a_day() {
    let fx = Fixture::new();
    fx.failing_round("internal_error");
    let (key, _) = fx.only();
    fx.wait(HOUR);
    fx.failing_round("internal_error");
    assert_eq!(fx.only().0, key);
    fx.due();
    assert_eq!(fx.ack(&key), [Acked::Done(None)]);
    fx.wait(DAY - HOUR - 1);
    fx.failing_round("internal_error");
    assert!(fx.check().is_empty());
    fx.wait(1);
    fx.failing_round("internal_error");
    assert_ne!(fx.only().0, key);
}

#[test]
fn two_failures_that_take_turns_are_each_told_once_a_day() {
    let fx = Fixture::new();
    for hour in 0..48 {
        for code in ["auth", "internal_error"] {
            fx.failing_round(code);
            let told = fx.codes();
            let expected: &[&str] = if hour % 24 == 0 { &[code] } else { &[] };
            assert_eq!(told, expected, "{hour}");
            for item in fx.due().items {
                fx.ack(&item.key);
            }
            fx.failing_round("timeout");
            assert!(fx.codes().is_empty(), "{hour}");
            fx.wait(HOUR / 2);
        }
    }
}

#[test]
fn a_failure_handed_out_and_left_alone_is_handed_out_again() {
    let fx = Fixture::watching(unit_failure("auth", "fix", NOW, 1));
    fx.check();
    assert_eq!(fx.due().items[0].attempt, 1);
    fx.wait(HOUR - 1);
    assert!(fx.check().is_empty());
    fx.wait(1);
    fx.only();
    assert_eq!(fx.due().items[0].attempt, 2);
}

#[test]
fn a_failure_that_ends_while_someone_looks_at_it_can_be_closed() {
    let fx = Fixture::watching(unit_failure("auth", "fix", NOW, 1));
    let (key, _) = fx.only();
    fx.due();
    fx.write(json!({"schema": 1}));
    assert!(fx.check().is_empty());
    assert_eq!(fx.ack(&key), [Acked::Done(None)]);
}

#[test]
fn a_failure_is_described_with_verified_facts_only() {
    let fx = Fixture::watching(open(&[(1, NOW - HOUR)]));
    let (digest, facts) = fx.only();
    assert_eq!(
        facts,
        json!({"job": "intake", "rule": null, "failed_unit": null, "check": null,
               "code": "round_unfinished",
               "class": "fix", "since": NOW - HOUR, "days": 0})
    );
    assert_eq!(digest, "6f4e1df55a91e7187c9ce270");

    let fx = Fixture::watching(unit_failure("auth", "fix", NOW - 2 * DAY - HOUR, 1));
    let (digest, facts) = fx.only();
    assert_eq!(
        facts,
        json!({"job": "intake", "rule": "new.issue", "failed_unit": "Example-Org/App",
               "check": null, "code": "auth", "class": "fix", "since": NOW - 2 * DAY - HOUR, "days": 2})
    );
    assert_eq!(digest, "82babd9ca1efd061932e696d");
    let due = fx.due();
    assert!(due.items[0].untrusted.is_empty() && due.items[0].truncated.is_empty());
}

#[test]
fn only_units_in_the_settings_are_told() {
    let fail = json!({"fail": {"code": "auth", "class": "fix", "since": NOW, "count": 1}});
    let fx = Fixture::watching(json!({"schema": 1, "scopes": {
        "new.issue": {"example-org/removed": fail}, "pr.ready": {APP: fail}}}));
    assert!(fx.check().is_empty());
}

#[test]
fn times_ahead_of_the_clock_are_zero_days_old() {
    let ahead = NOW + 3 * DAY;
    let fx = Fixture::watching(unit_failure("auth", "fix", ahead, 1));
    assert_eq!(fx.only().1["days"], 0);

    for ledger in [
        open(&[(1, NOW - HOUR)]),
        json!({"schema": 1, "runs": 3}),
        unclaimed(3, &[NOW - 2 * HOUR]),
    ] {
        let fx = Fixture::watching(ledger);
        fx.check();
        fx.clock.now.set(NOW - HOUR - 30 * MINUTE);
        assert!(fx.check().values().all(|facts| facts["days"] == 0));
    }
}

#[test]
fn a_failure_found_while_the_clock_was_ahead_is_told_every_day() {
    for (code, ledger) in [
        ("round_unfinished", open(&[(1, NOW + 9 * DAY - HOUR)])),
        ("ledger_unreadable", json!({"schema": 1, "runs": 3})),
        (
            "items_unclaimed",
            unclaimed(3, &[NOW + 9 * DAY - 2 * HOUR, NOW - 2 * HOUR]),
        ),
    ] {
        let fx = Fixture::new();
        if code == "items_unclaimed" {
            fx.write(unclaimed(9, &[NOW - 2 * HOUR]));
            let (key, _) = fx.only();
            fx.close(&key);
        }
        fx.clock.now.set(NOW + 9 * DAY);
        fx.write(ledger);
        assert_eq!(fx.only().1["code"], code);
        fx.clock.now.set(NOW);
        for day in 0..3 {
            let (key, facts) = fx.only();
            assert_eq!(facts["since"], NOW, "{code}");
            assert_eq!(facts["days"], day, "{code}");
            fx.close(&key);
            fx.wait(DAY - 1);
            assert!(fx.check().is_empty(), "{code}");
            fx.wait(1);
        }
    }
}

#[test]
fn a_clock_set_back_and_forth_does_not_bring_back_a_failure() {
    let fx = Fixture::watching(unclaimed(3, &[NOW - HOUR]));
    let (first, _) = fx.only();
    fx.close(&first);
    fx.write(unclaimed(4, &[NOW - 2 * DAY, NOW - HOUR]));
    fx.clock.now.set(NOW - DAY);
    let (second, _) = fx.only();
    fx.close(&second);
    fx.write(unclaimed(1, &[NOW - HOUR]));
    assert!(fx.check().is_empty());
    fx.clock.now.set(NOW);
    fx.write(unclaimed(3, &[NOW - HOUR]));
    assert_ne!(fx.only().0, first);
}

#[test]
fn what_a_newer_version_left_in_the_memo_stays() {
    let number = "123456789012345678901234567890";
    let future: Value = serde_json::from_str(&format!(r#"{{"n": [{number}, 1.50]}}"#)).unwrap();
    let ledgers = [
        ("round_unfinished", open(&[(1, NOW - HOUR)])),
        ("ledger_unreadable", json!({"schema": 1, "runs": 3})),
        ("items_unclaimed", unclaimed(3, &[NOW - HOUR])),
    ];
    for (code, ledger) in ledgers {
        let fx = Fixture::watching(ledger);
        fx.check();
        let mut health = fx.json(Job::Health);
        let memo = &mut health["scopes"]["health.check"]["intake"]["memo"];
        memo["x_future"] = future.clone();
        memo[code]["x_future"] = future.clone();
        fs::write(fx.document(Job::Health).path(), health.to_string()).unwrap();
        for _ in 0..2 {
            fx.check();
            assert_eq!(fx.memo()["x_future"], future, "{code}");
            assert_eq!(fx.memo()[code]["x_future"], future, "{code}");
        }
        fs::remove_file(fx.document(Job::Intake).path()).unwrap();
        fx.check();
        assert_eq!(fx.memo(), json!({"x_future": future}));
    }
}

#[test]
fn a_memo_in_another_form_is_ignored() {
    for memo in [
        json!("text"),
        json!({"round_unfinished": {"after": "x"}}),
        json!([1]),
    ] {
        let fx = Fixture::watching(open(&[(1, NOW - HOUR)]));
        let health = fx.document(Job::Health);
        let ledger = json!({"schema": 1, "scopes": {"health.check": {"intake": {"memo": memo}}}});
        fs::write(health.path(), ledger.to_string()).unwrap();
        assert_eq!(fx.only().1["since"], NOW - HOUR);
    }
}

#[test]
fn an_unknown_check_is_told_again_like_any_failure() {
    let fx = Fixture::new();
    fx.skips(&["new.discord"]);
    let (key, facts) = fx.only();
    assert_eq!(facts["code"], "check_unknown");
    assert_eq!(facts["since"], NOW);
    fx.due();
    fx.wait(HOUR - 1);
    assert!(fx.check().is_empty());
    fx.wait(1);
    assert_eq!(fx.only().0, key);
    fx.close(&key);
    fx.wait(DAY - HOUR - 1);
    assert!(fx.check().is_empty());
    fx.wait(1);
    let (next, facts) = fx.only();
    assert_ne!(next, key);
    assert_eq!((&facts["since"], &facts["days"]), (&json!(NOW), &json!(1)));
}

#[test]
fn each_unknown_check_is_a_failure_of_its_own() {
    let fx = Fixture::new();
    fx.skips(&["a"]);
    let (first, _) = fx.only();
    fx.wait(HOUR);
    fx.skips(&["b", "a"]);
    let both = fx.check();
    assert_eq!(both.len(), 2);
    assert!(both.contains_key(&first));
    fx.skips(&["b"]);
    assert!(!fx.check().contains_key(&first));
    fx.wait(HOUR);
    fx.skips(&["b", "a"]);
    let back = fx.check();
    assert!(!back.contains_key(&first));
    assert_eq!(back.len(), 2);
    fx.skips(&[]);
    assert!(fx.check().is_empty());
    assert_eq!(fx.memo(), json!({}));
}

#[test]
fn unknown_checks_of_any_name_do_not_mix() {
    let fx = Fixture::new();
    let long = "x".repeat(100);
    let (one, two) = (format!("{long}1"), format!("{long}2"));
    fx.skips(&[&one, &two, "a\0b", "a", &long]);
    let found = fx.check();
    assert_eq!(found.len(), 5);
    let cut = found.values().filter(|facts| facts["check"] == *long);
    assert_eq!(cut.count(), 3);
    let items = fx.due().items;
    let marked = items.iter().filter(|item| !item.truncated.is_empty());
    let marked: Vec<_> = marked.map(|item| &item.truncated).collect();
    assert_eq!(marked, [&["check"], &["check"]]);
    assert!(items.iter().all(|item| item.untrusted.is_empty()));
}

#[test]
fn the_start_of_an_unknown_check_does_not_need_the_ledger_of_its_job() {
    let fx = Fixture::new();
    fx.skips(&["new.discord"]);
    let (key, _) = fx.only();
    let ledgers: [fn(&Fixture); 4] = [
        |_| {},
        |fx| fx.write(json!({"schema": 1})),
        |fx| fx.write(json!({"schema": 1, "scopes": 3})),
        |fx| fs::remove_file(fx.document(Job::Intake).path()).unwrap(),
    ];
    for change in ledgers {
        change(&fx);
        fx.wait(HOUR);
        assert!(fx.check().contains_key(&key));
    }
}

#[test]
fn an_unknown_check_keeps_what_a_newer_version_noted() {
    let fx = Fixture::new();
    fx.skips(&["new.discord"]);
    fx.clock.now.set(NOW + 9 * DAY);
    fx.only();
    let mut health = fx.json(Job::Health);
    let memo = &mut health["scopes"]["health.check"]["intake"]["memo"];
    let entries = memo["check_unknown"].as_object_mut().unwrap();
    entries.values_mut().next().unwrap()["x_future"] = json!(1);
    fs::write(fx.document(Job::Health).path(), health.to_string()).unwrap();
    fx.clock.now.set(NOW);
    assert_eq!(fx.only().1["since"], NOW);
    let memo = fx.memo();
    let mut entries = memo["check_unknown"].as_object().unwrap().values();
    let kept = json!({"since": NOW, "x_future": 1});
    assert_eq!(entries.next(), Some(&kept));
}
