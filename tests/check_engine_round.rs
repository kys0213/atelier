mod check_engine_mocks;

use atelier::check::commands::output::{guarded, Output};
use atelier::check::commands::round::{conclude, tell_round_error};
use atelier::check::core::engine::{
    BaselineMark, Class, Exit, Failure, Ledger, Round, RoundError, Runner, Scan, Verdict,
};
use atelier::check::core::rules::{CheckRule, ScanContext, Seen};
use atelier::config::core::checks::Rule;
use atelier::shared::clock::Clock;
use atelier::shared::store::{AtelierHome, Document, StoreError};
use check_engine_mocks::*;
use serde_json::{json, Map, Value};
use std::cell::{Cell, RefCell};
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const OTHER: &str = "example-org/other";

/// Advances only when a test says so.
struct FakeClock {
    start: Instant,
    elapsed: Cell<Duration>,
}

impl FakeClock {
    fn advance(&self, seconds: u64) {
        self.elapsed
            .set(self.elapsed.get() + Duration::from_secs(seconds));
    }
}

impl Clock for FakeClock {
    fn now(&self) -> u64 {
        NOW + self.elapsed.get().as_secs()
    }

    fn instant(&self) -> Instant {
        self.start + self.elapsed.get()
    }
}

type Read<'a> = Box<dyn Fn(&str, &ScanContext) -> Result<Scan, Failure> + 'a>;

type Mark<'a> = Box<dyn Fn(&str, &ScanContext) -> Result<Option<Value>, Failure> + 'a>;

struct FakeRule<'a> {
    rule: Rule,
    units: Vec<&'a str>,
    needs_baseline: bool,
    read: Read<'a>,
    mark: Mark<'a>,
    asked: RefCell<Vec<String>>,
    memos: RefCell<Vec<Option<Value>>>,
}

impl<'a> FakeRule<'a> {
    fn new(
        units: &[&'a str],
        read: impl Fn(&str, &ScanContext) -> Result<Scan, Failure> + 'a,
    ) -> Self {
        FakeRule {
            rule: Rule::NewIssue,
            units: units.to_vec(),
            needs_baseline: false,
            read: Box::new(read),
            mark: Box::new(|_, _| unreachable!("a round does not mark baselines")),
            asked: RefCell::default(),
            memos: RefCell::default(),
        }
    }
}

impl CheckRule for FakeRule<'_> {
    fn rule(&self) -> Rule {
        self.rule
    }

    fn units(&self) -> Vec<String> {
        self.units.iter().map(|unit| unit.to_string()).collect()
    }

    fn needs_baseline(&self) -> bool {
        self.needs_baseline
    }

    fn scan(
        &self,
        unit: &str,
        memo: Option<&Value>,
        context: &ScanContext,
    ) -> Result<Scan, Failure> {
        self.asked.borrow_mut().push(unit.to_string());
        self.memos.borrow_mut().push(memo.cloned());
        (self.read)(unit, context)
    }

    fn baseline(
        &self,
        unit: &str,
        _recorded: &[Map<String, Value>],
        context: &ScanContext,
    ) -> Result<Seen, Failure> {
        self.asked.borrow_mut().push(unit.to_string());
        let memo = (self.mark)(unit, context)?;
        Ok(Seen { memo, amount: None })
    }

    fn describe_baseline(&self, memo: Option<&Value>) -> Option<String> {
        (memo != Some(&json!("broken"))).then(String::new)
    }
}

fn holds(keys: &[&str]) -> Result<Scan, Failure> {
    Ok(Scan {
        found: found(keys),
        memo: None,
        tells_skipped_checks: false,
    })
}

fn broken() -> Result<Scan, Failure> {
    Err(Failure {
        code: "auth".to_string(),
        class: Class::Fix,
    })
}

fn failure(code: &str) -> Failure {
    Failure {
        code: code.to_string(),
        class: Class::Transient,
    }
}

struct Fixture {
    _home: TempDir,
    ledger: Document,
    clock: FakeClock,
}

impl Fixture {
    fn new() -> Self {
        let home = TempDir::new().unwrap();
        let ledger = AtelierHome::new(Some(home.path().into()))
            .unwrap()
            .document("state/intake.json", 1);
        let clock = FakeClock {
            start: Instant::now(),
            elapsed: Cell::default(),
        };
        Fixture {
            _home: home,
            ledger,
            clock,
        }
    }

    fn run(&self, rule: &FakeRule) -> Round {
        self.run_all(&[rule])
    }

    fn run_all(&self, rules: &[&dyn CheckRule]) -> Round {
        self.runner(rules).run()
    }

    fn runner<'a>(&'a self, rules: &'a [&'a dyn CheckRule]) -> Runner<'a> {
        Runner {
            ledger: &self.ledger,
            lock_wait: Duration::ZERO,
            rules,
            clock: &self.clock,
            skips_checks: false,
        }
    }

    /// The exit code and what the user reads.
    fn finish(&self, rule: &FakeRule) -> (u8, String) {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let exit = guarded(&mut stdout, &mut stderr, |output| {
            conclude(&self.run(rule), output)
        });
        (exit.code(), String::from_utf8(stderr).unwrap())
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&fs::read(self.ledger.path()).unwrap()).unwrap()
    }

    fn write(&self, content: &str) {
        fs::create_dir_all(self.ledger.path().parent().unwrap()).unwrap();
        fs::write(self.ledger.path(), content).unwrap();
    }
}

#[test]
fn a_round_ends_with_what_it_found() {
    type Answer = fn() -> Result<Scan, Failure>;
    let cases: [(&str, Answer, Answer, u8); 4] = [
        ("nothing", || holds(&[]), || holds(&[]), 1),
        ("one item", || holds(&["k"]), || holds(&[]), 0),
        ("an item next to a failure", || holds(&["k"]), broken, 0),
        ("only a failure", || holds(&[]), broken, 5),
    ];
    for (name, app, other, code) in cases {
        let fx = Fixture::new();
        let rule = FakeRule::new(
            &[APP, OTHER],
            |unit, _| {
                if unit == APP {
                    app()
                } else {
                    other()
                }
            },
        );
        assert_eq!(fx.finish(&rule).0, code, "{name}");
        let runs = &fx.json()["runs"];
        assert_eq!(
            (&runs["done"]["exit"], &runs["open"]),
            (&json!(code), &json!({}))
        );
    }
}

#[test]
fn a_slow_round_does_not_hide_the_failure_of_a_later_one() {
    for (later, code) in [(broken as fn() -> _, 5), (|| holds(&[]), 1)] {
        let fx = Fixture::new();
        let slow = FakeRule::new(&[APP], |_, _| {
            fx.finish(&FakeRule::new(&[APP], |_, _| later()));
            holds(&["k"])
        });
        assert_eq!(fx.finish(&slow).0, code);
        let runs = &fx.json()["runs"];
        assert_eq!(
            (&runs["done"]["gen"], &runs["done"]["exit"]),
            (&json!(2), &json!(code))
        );
    }
}

/// What a round of a job with a check that no rule is for ends with.
fn skipping(fx: &Fixture, rule: &FakeRule) -> Exit {
    let rules: [&dyn CheckRule; 1] = [rule];
    let runner = Runner {
        skips_checks: true,
        ..fx.runner(&rules)
    };
    Exit::of_round(&runner.run().result.unwrap().verdict)
}

fn tells(keys: &[&str]) -> Result<Scan, Failure> {
    holds(keys).map(|scan| Scan {
        tells_skipped_checks: true,
        ..scan
    })
}

#[test]
fn a_skipped_check_is_told_only_by_a_round_that_was_stored() {
    let fx = Fixture::new();
    let ended = |rule: &FakeRule| {
        let exit = skipping(&fx, rule);
        (exit.code(), exit.is_told())
    };
    assert_eq!(ended(&FakeRule::new(&[APP], |_, _| holds(&[]))), (3, false));
    let told = FakeRule::new(&[APP], |_, _| tells(&["k"]));
    assert_eq!(ended(&told), (0, false));
    fx.runner(&[&told]).claim().result.unwrap();
    assert_eq!(ended(&told), (3, true));

    let dropped = FakeRule::new(&[APP], |_, _| {
        assert_eq!(ended(&told), (3, true));
        tells(&["k"])
    });
    assert_eq!(ended(&dropped), (3, false));
    let panicking = FakeRule::new(&[APP, OTHER], |unit, _| {
        assert_eq!(unit, APP, "a defect");
        tells(&["k"])
    });
    assert_eq!(ended(&panicking), (5, false));
}

#[test]
fn a_failure_is_recorded_on_its_unit_only() {
    let fx = Fixture::new();
    let rule = FakeRule::new(&[APP, OTHER], |unit, _| {
        if unit == APP {
            holds(&["k"])
        } else {
            broken()
        }
    });
    fx.run(&rule);
    let document = fx.json();
    assert_eq!(at(&document, APP)["fail"], Value::Null);
    assert_eq!(at(&document, APP)["items"]["k"]["state"], "pending");
    assert_eq!(at(&document, OTHER)["fail"]["code"], "auth");
}

#[test]
fn a_failure_is_recorded_with_the_class_of_its_code() {
    for (code, class) in [
        ("timeout", "transient"),
        ("network", "transient"),
        ("rate_limited", "transient"),
        ("server_error", "transient"),
        ("budget_exhausted", "transient"),
        ("baseline_required", "fix"),
        ("unknown", "fix"),
    ] {
        let fx = Fixture::new();
        fx.run(&FakeRule::new(&[APP], |_, _| Err(Failure::new(code))));
        assert_eq!(at(&fx.json(), APP)["fail"]["class"], class, "{code}");
    }
}

#[test]
fn each_rule_reads_its_own_units() {
    let fx = Fixture::new();
    let issues = FakeRule::new(&["Example-Org/App"], |_, _| holds(&["k"]));
    let mut health = FakeRule::new(&["intake", "health"], |_, _| holds(&[]));
    health.rule = Rule::HealthCheck;

    fx.run_all(&[&issues, &health]).result.unwrap();

    assert_eq!(*issues.asked.borrow(), [APP]);
    health.asked.borrow_mut().sort();
    assert_eq!(*health.asked.borrow(), ["health", "intake"]);
}

#[test]
fn a_rule_gets_back_the_memo_it_left() {
    let fx = Fixture::new();
    let memo = json!({"cursor": "7"});
    let rule = FakeRule::new(&[APP], |_, _| {
        Ok(Scan {
            found: vec![],
            memo: Some(memo.clone()),
            tells_skipped_checks: false,
        })
    });
    fx.run(&rule);
    fx.run(&rule);
    assert_eq!(*rule.memos.borrow(), [None, Some(memo.clone())]);
}

#[test]
fn a_saved_round_that_may_not_be_on_disk_keeps_its_verdict() {
    let fx = Fixture::new();
    let mut round = fx.run(&FakeRule::new(&[APP], |_, _| holds(&["k"])));
    round.created = None;
    round.unsynced = Some(io::ErrorKind::StorageFull.into());
    let mut stderr = Vec::new();
    let exit = guarded(&mut Vec::new(), &mut stderr, |output| {
        conclude(&round, output)
    });
    assert_eq!(exit, Exit::OK);
    assert!(String::from_utf8(stderr).unwrap().starts_with("경고: "));
}

#[test]
fn a_start_that_may_not_be_on_disk_is_told_when_the_end_is() {
    let fx = Fixture::new();
    let elsewhere = TempDir::new().unwrap();
    let target = elsewhere.path().join("intake.json");
    fx.write(r#"{"schema":1}"#);
    fs::rename(fx.ledger.path(), &target).unwrap();
    symlink(&target, fx.ledger.path()).unwrap();
    let mode = |mode| fs::set_permissions(elsewhere.path(), PermissionsExt::from_mode(mode));

    // A folder that cannot be read can be written to, but not synced.
    mode(0o300).unwrap();
    let round = fx.run(&FakeRule::new(&[APP], |_, _| {
        mode(0o700).unwrap();
        holds(&[])
    }));
    assert!(round.unsynced.is_some());
    assert_eq!(round.result.unwrap().failures, []);
    let next = fx.run(&FakeRule::new(&[APP], |_, _| holds(&[])));
    assert!(next.unsynced.is_none());
}

#[test]
fn without_units_no_round_starts_and_the_ledger_stays() {
    let fx = Fixture::new();
    let rule = FakeRule::new(&[], |_, _| holds(&[]));
    let codes = || {
        let rules: [&dyn CheckRule; 1] = [&rule];
        let runner = fx.runner(&rules);
        let told = |error: Option<RoundError>| {
            let error = error.expect("a round without units has no result");
            let exit = guarded(&mut Vec::new(), &mut Vec::new(), |output| {
                tell_round_error(&error, output)
            });
            exit.code()
        };
        [
            told(runner.run().result.err()),
            told(runner.baseline().result.err()),
            told(runner.preview().err()),
        ]
    };
    assert_eq!(codes(), [3; 3]);
    assert!(!fx.ledger.path().exists());

    fx.finish(&FakeRule::new(&[APP], |_, _| holds(&["k"])));
    let before = fs::read(fx.ledger.path()).unwrap();
    assert_eq!(codes(), [3; 3]);
    assert_eq!(fs::read(fx.ledger.path()).unwrap(), before);
}

#[test]
fn forgotten_work_is_told_only_when_it_is_gone_from_the_ledger() {
    let start = |fx: &Fixture| {
        fx.finish(&FakeRule::new(&[APP, OTHER], |_, _| holds(&["k"])));
    };
    let told = |stderr: &str| stderr.matches("example-org/other").count();

    let fx = Fixture::new();
    start(&fx);
    let temporary = temporary_of(&fx);
    fs::create_dir(&temporary).unwrap();
    let rule = FakeRule::new(&[APP], |_, _| holds(&["k"]));
    let (code, stderr) = fx.finish(&rule);
    assert_eq!((code, told(&stderr)), (4, 0), "{stderr}");
    fs::remove_dir(&temporary).unwrap();
    let (code, stderr) = fx.finish(&rule);
    assert_eq!((code, told(&stderr)), (0, 1), "{stderr}");

    let fx = Fixture::new();
    start(&fx);
    let cut_short = FakeRule::new(&[APP], |_, _| {
        fs::create_dir(temporary_of(&fx)).unwrap();
        holds(&[])
    });
    let (code, stderr) = fx.finish(&cut_short);
    assert_eq!((code, told(&stderr)), (4, 1), "{stderr}");
    assert_eq!(at(&fx.json(), OTHER), &Value::Null);
}

fn temporary_of(fx: &Fixture) -> std::path::PathBuf {
    fx.ledger.path().with_file_name("intake.json.atelier.tmp")
}

#[test]
fn a_unit_without_a_baseline_is_not_read() {
    let fx = Fixture::new();
    fx.write(
        &json!({"schema": 1, "scopes": {"new.issue":
            {APP: {"baseline": {"at": NOW - DAY}}}}})
        .to_string(),
    );
    let mut rule = FakeRule::new(&[APP, OTHER], |_, _| holds(&[]));
    rule.needs_baseline = true;

    assert_eq!(fx.finish(&rule).0, 5);
    assert_eq!(*rule.asked.borrow(), [APP]);
    let document = fx.json();
    let fail = &at(&document, OTHER)["fail"];
    assert_eq!(fail["code"], "baseline_required");
}

#[test]
fn a_unit_without_a_baseline_says_so_even_when_the_time_has_ended() {
    let fx = Fixture::new();
    let marked = json!({"schema": 1, "scopes": {"new.issue":
        {APP: {"baseline": {"at": NOW - DAY}}}}});
    fx.write(&marked.to_string());
    let mut rule = FakeRule::new(&[APP, OTHER], |_, _| {
        fx.clock.advance(45);
        holds(&[])
    });
    rule.needs_baseline = true;
    assert_eq!(fx.finish(&rule).0, 5);
    let document = fx.json();
    assert_eq!(at(&document, OTHER)["fail"]["code"], "baseline_required");
}

#[test]
fn units_left_when_the_time_ends_come_first_in_the_next_round() {
    let fx = Fixture::new();
    let units = ["example-org/a", "example-org/b", "example-org/c"];
    let rule = FakeRule::new(&units, |_, context| {
        assert!(context.deadline.remaining().is_some());
        fx.clock.advance(23);
        holds(&[])
    });

    assert_eq!(fx.finish(&rule).0, 5);
    assert_eq!(*rule.asked.borrow(), units[..2]);
    let document = fx.json();
    let fail = &at(&document, units[2])["fail"];
    assert_eq!(fail["code"], "budget_exhausted");

    rule.asked.borrow_mut().clear();
    fx.finish(&rule);
    assert_eq!(rule.asked.borrow()[0], units[2]);
}

/// Runs rounds in which the units take `seconds`, and fail when they do not get
/// that much. A unit never gets more than 20 seconds.
fn read_in_rounds(seconds: &[u64], rounds: usize) -> Vec<Vec<String>> {
    let fx = Fixture::new();
    let names: Vec<_> = (0..seconds.len())
        .map(|index| format!("example-org/{index}"))
        .collect();
    let units: Vec<_> = names.iter().map(String::as_str).collect();
    let read = RefCell::new(Vec::new());
    let rule = FakeRule::new(&units, |unit, context| {
        let index = units.iter().position(|name| *name == unit).unwrap();
        let limit = context.deadline.remaining().unwrap().as_secs().min(20);
        fx.clock.advance(seconds[index].min(limit));
        if seconds[index] > limit {
            return Err(failure("timeout"));
        }
        read.borrow_mut().push(unit.to_string());
        holds(&[])
    });
    let round = |_| {
        fx.finish(&rule);
        read.take()
    };
    (0..rounds).map(round).collect()
}

#[test]
fn a_unit_that_the_end_of_the_time_cut_off_keeps_its_turn() {
    let fx = Fixture::new();
    let units = ["example-org/a", "example-org/b"];
    let rule = FakeRule::new(&units, |unit, _| {
        if unit == units[0] {
            fx.clock.advance(40);
            return holds(&[]);
        }
        fx.clock.advance(5);
        Err(failure("timeout"))
    });
    assert_eq!(fx.finish(&rule).0, 5);
    let document = fx.json();
    let fail = &at(&document, units[1])["fail"];
    assert_eq!(
        (&fail["code"], &fail["class"]),
        (&json!("budget_exhausted"), &json!("transient"))
    );

    rule.asked.borrow_mut().clear();
    assert_eq!(fx.finish(&rule).0, 5);
    assert_eq!(*rule.asked.borrow(), [units[1], units[0]]);
}

#[test]
fn every_unit_is_read_within_two_rounds() {
    let read = read_in_rounds(&[8; 6], 4);
    for pair in read.windows(2) {
        let mut both = pair.concat();
        both.sort();
        both.dedup();
        assert_eq!(both.len(), 6, "{read:?}");
    }
}

#[test]
fn units_that_always_take_too_long_do_not_hold_up_the_others() {
    for slow in 1..=3 {
        let mut seconds = vec![60; slow];
        seconds.extend([8; 5]);
        let read = read_in_rounds(&seconds, 12);
        for unit in slow..seconds.len() {
            let name = format!("example-org/{unit}");
            let times = read.iter().filter(|round| round.contains(&name)).count();
            assert!(times >= 4, "{name} {times} {read:?}");
        }
    }
}

#[test]
fn a_unit_that_uses_all_the_time_gives_up_its_turn() {
    let fx = Fixture::new();
    let units = ["example-org/a", "example-org/b"];
    let rule = FakeRule::new(&units, |unit, _| {
        if unit == units[0] {
            fx.clock.advance(45);
            return Err(failure("timeout"));
        }
        holds(&["k"])
    });
    assert_eq!(fx.finish(&rule).0, 5);
    assert_eq!(at(&fx.json(), units[0])["fail"]["code"], "timeout");
    assert_eq!(fx.finish(&rule).0, 0);
}

#[test]
fn a_rule_is_told_how_much_time_is_left() {
    let fx = Fixture::new();
    let left = RefCell::new(Vec::new());
    let rule = FakeRule::new(&["example-org/a", "example-org/b"], |_, context| {
        left.borrow_mut().push(context.deadline.remaining());
        fx.clock.advance(44);
        holds(&[])
    });
    assert_eq!(fx.finish(&rule).0, 1);
    let seconds = |count| Some(Duration::from_secs(count));
    assert_eq!(*left.borrow(), [seconds(45), seconds(1)]);
}

#[test]
fn the_ledger_is_free_while_a_rule_reads() {
    let fx = Fixture::new();
    let rule = FakeRule::new(&[APP], |_, _| {
        let touched = fx
            .ledger
            .update(Duration::ZERO, |_| Ok::<_, StoreError>(()));
        assert!(touched.is_ok());
        holds(&[])
    });
    assert_eq!(fx.finish(&rule).0, 1);
}

#[test]
fn a_round_that_cannot_write_its_end_is_not_no_change() {
    let removed: fn(&Fixture) = |fx| fs::remove_file(fx.ledger.path()).unwrap();
    let replaced: fn(&Fixture) = |fx| fx.write(r#"{"schema":1}"#);
    let damaged: fn(&Fixture) = |fx| fx.write("{");
    let malformed: fn(&Fixture) = |fx| fx.write(r#"{"schema":1,"scopes":5}"#);
    let unwritable: fn(&Fixture) = |fx| {
        let temporary = fx.ledger.path().with_file_name("intake.json.atelier.tmp");
        fs::create_dir(temporary).unwrap();
    };
    for (name, damage, line) in [
        ("removed", removed, "오류[file_changed]: "),
        ("replaced", replaced, "오류[file_changed]: "),
        ("damaged", damaged, "오류: "),
        ("malformed", malformed, "오류: "),
        ("unwritable", unwritable, "오류: "),
    ] {
        for keys in [&[][..], &["k"]] {
            let fx = Fixture::new();
            fx.finish(&FakeRule::new(&[APP], |_, _| holds(&[])));
            let rule = FakeRule::new(&[APP], |_, _| {
                damage(&fx);
                holds(keys)
            });
            let (code, stderr) = fx.finish(&rule);
            assert_eq!(code, 4, "{name}");
            assert!(stderr.starts_with(line), "{name}: {stderr}");
        }
    }
}

#[test]
fn a_ledger_that_cannot_be_read_stops_the_round_before_it_reads() {
    let fx = Fixture::new();
    fx.write(r#"{"schema":2}"#);
    let rule = FakeRule::new(&[APP], |_, _| holds(&[]));
    assert_eq!(fx.finish(&rule).0, 4);
    assert!(rule.asked.borrow().is_empty());
}

#[test]
fn waiting_too_long_for_the_lock_can_be_tried_again() {
    let fx = Fixture::new();
    let rule = FakeRule::new(&[APP], |_, _| holds(&["k"]));
    let held = fx.ledger.update(Duration::ZERO, |_| {
        let (code, stderr) = fx.finish(&rule);
        assert_eq!(code, 4);
        assert!(stderr.starts_with("오류[lock_busy]: "), "{stderr}");
        Ok::<_, StoreError>(())
    });
    held.unwrap();
    assert!(rule.asked.borrow().is_empty());
    assert_eq!(fx.finish(&rule).0, 0);
}

#[test]
fn a_new_ledger_is_announced_even_when_the_round_cannot_end() {
    let fx = Fixture::new();
    let path = fx.ledger.path().display().to_string();
    let announced = format!("새 처리 기록을 만들었습니다: {path}\n");
    let removing = FakeRule::new(&[APP], |_, _| {
        fs::remove_file(fx.ledger.path()).unwrap();
        holds(&[])
    });
    let quiet = FakeRule::new(&[APP], |_, _| holds(&[]));

    let (code, stderr) = fx.finish(&removing);
    assert!(code == 4 && stderr.starts_with(&announced), "{stderr}");
    assert_eq!(fx.finish(&quiet), (1, announced));
    assert_eq!(fx.finish(&quiet), (1, String::new()));
}

#[test]
fn a_panic_fails_its_unit_and_the_others_are_read() {
    for (keys, code) in [(&["k"][..], 0), (&[], 5)] {
        let fx = Fixture::new();
        let rule = FakeRule::new(&[APP, OTHER], |unit, _| {
            assert_ne!(unit, APP, "a mistake in the rule");
            holds(keys)
        });
        let preview = fx.runner(&[&rule]).preview().unwrap().report;
        assert_eq!(Exit::of_round(&preview.verdict).code(), code);
        assert_eq!(preview.failures[0].code, "internal_error");

        assert_eq!(fx.finish(&rule).0, code);
        let document = fx.json();
        let fail = json!({"code": "internal_error", "class": "fix", "since": NOW, "count": 1});
        assert_eq!(at(&document, APP)["fail"], fail);
        assert_eq!(at(&document, OTHER)["fail"], Value::Null);
        let items = at(&document, OTHER)["items"].as_object().unwrap();
        assert_eq!(items.len(), keys.len());
    }
}

#[test]
fn a_unit_that_panicked_is_handed_out_next_to_the_items_of_another() {
    let fx = Fixture::new();
    let rule = FakeRule::new(&[APP, OTHER], |unit, _| {
        assert_ne!(unit, APP, "a mistake in the rule");
        holds(&["k"])
    });
    assert_eq!(fx.finish(&rule).0, 0);
    let due = fx.runner(&[&rule]).claim().result.unwrap();
    assert_eq!(
        (&due.items[0].key[..], &due.items[0].scope),
        ("k", &scope(OTHER))
    );
    let failing: Vec<_> = due
        .failing
        .iter()
        .map(|it| (&it.scope, &it.code[..]))
        .collect();
    assert_eq!(failing, [(&scope(APP), "internal_error")]);
}

#[test]
fn a_panic_is_not_put_down_to_the_end_of_the_time() {
    let fx = Fixture::new();
    let rule = FakeRule::new(&[APP, OTHER], |unit, _| {
        fx.clock.advance(23);
        assert_ne!(unit, OTHER, "a mistake in the rule");
        holds(&[])
    });
    assert_eq!(fx.finish(&rule).0, 5);
    let fail = json!({"code": "internal_error", "class": "fix", "since": NOW + 46, "count": 1});
    assert_eq!(at(&fx.json(), OTHER)["fail"], fail);
}

#[test]
fn a_panic_changes_nothing_that_is_known_of_its_unit() {
    let fx = Fixture::new();
    let read = |keys: &'static [&str], cursor: &'static str| {
        move |_: &str, _: &ScanContext| {
            let memo = Some(json!({"cursor": cursor}));
            holds(keys).map(|scan| Scan { memo, ..scan })
        }
    };
    fx.finish(&FakeRule::new(&[APP], read(&["done"], "1")));
    let mut ledger = Ledger::from_document(object(fx.json()), NOW).unwrap();
    ledger.claim(NOW);
    ledger.ack(&["done".to_string()], None, NOW);
    fx.write(&json_of(&ledger).to_string());
    fx.finish(&FakeRule::new(&[APP], read(&["done", "waits"], "2")));
    let before = fx.json();

    for count in [1, 2] {
        fx.clock.advance(MINUTE);
        fx.run(&FakeRule::new(&[APP], |_, _| panic!("a mistake")));
        let document = fx.json();
        for name in ["items", "memo", "baseline"] {
            assert_eq!(at(&document, APP)[name], at(&before, APP)[name], "{name}");
        }
        let fail = json!({"code": "internal_error", "class": "fix",
                          "since": NOW + MINUTE, "count": count});
        assert_eq!(at(&document, APP)["fail"], fail);
    }

    let fixed = FakeRule::new(&[APP], read(&["done", "waits", "new", "newer"], "4"));
    assert_eq!(fx.run(&fixed).result.unwrap().added, 2);
    assert_eq!(*fixed.memos.borrow(), [Some(json!({"cursor": "2"}))]);
    let document = fx.json();
    let states = ["done", "waits", "new", "newer"].map(|key| {
        let item = &at(&document, APP)["items"][key];
        item["state"].as_str().unwrap()
    });
    assert_eq!(states, ["done", "pending", "pending", "pending"]);
    assert_eq!(at(&document, APP)["fail"], Value::Null);
}

#[test]
fn a_panic_in_a_baseline_fails_its_unit_and_marks_the_others() {
    let fx = Fixture::new();
    let first = Cell::new(true);
    let rule = marking(&[APP, OTHER], |_| {
        assert!(!first.replace(false), "a mistake in the rule");
        Ok(Some(json!({"floor": "7"})))
    });
    let marked = fx.runner(&[&rule]).baseline().result.unwrap();
    let failure = marked[0].result.as_ref().unwrap_err();
    assert_eq!(failure.code, "internal_error");
    assert!(marked[1].result.is_ok());
    let document = fx.json();
    assert_eq!(at(&document, APP)["baseline"], Value::Null);
    assert_eq!(at(&document, OTHER)["memo"], json!({"floor": "7"}));
}

#[test]
fn units_that_are_always_slow_do_not_keep_the_others_from_a_baseline() {
    for run_between in [false, true] {
        let fx = Fixture::new();
        let units = ["example-org/a", "example-org/b", "example-org/c", OTHER];
        let mut rule = marking(&units, |_| unreachable!());
        rule.mark = Box::new(|unit, context| {
            let needed = if units[..2].contains(&unit) { 60 } else { 8 };
            let limit = context.deadline.remaining().unwrap().as_secs().min(20);
            fx.clock.advance(needed.min(limit));
            if needed > limit {
                return Err(failure("timeout"));
            }
            Ok(Some(json!({"floor": "7"})))
        });
        for _ in 0..3 {
            fx.runner(&[&rule]).baseline().result.unwrap();
            if run_between {
                fx.run(&rule).result.unwrap();
            }
        }
        let document = fx.json();
        let marked = units.map(|unit| at(&document, unit)["baseline"] != Value::Null);
        assert_eq!(marked, [false, false, true, true], "{run_between}");
    }
}

#[test]
fn a_unit_without_a_baseline_does_not_count_as_the_first_one_read() {
    let fx = Fixture::new();
    fx.write(
        &json!({"schema": 1, "scopes": {"new.issue":
            {OTHER: {"baseline": {"at": NOW - DAY}}}}})
        .to_string(),
    );
    let mut rule = FakeRule::new(&[APP, OTHER], |_, _| {
        fx.clock.advance(45);
        Err(failure("timeout"))
    });
    rule.needs_baseline = true;
    assert_eq!(fx.finish(&rule).0, 5);
    let document = fx.json();
    assert_eq!(at(&document, APP)["fail"]["code"], "baseline_required");
    assert_eq!(at(&document, OTHER)["fail"]["code"], "timeout");
    assert_ne!(at(&document, OTHER)["gen"], 0);
}

/// Panics outside the reading of a unit.
struct PanicsBetweenUnits;

impl CheckRule for PanicsBetweenUnits {
    fn rule(&self) -> Rule {
        Rule::NewIssue
    }

    fn units(&self) -> Vec<String> {
        vec![APP.to_string()]
    }

    fn needs_baseline(&self) -> bool {
        panic!("a mistake")
    }

    fn scan(&self, _: &str, _: Option<&Value>, _: &ScanContext) -> Result<Scan, Failure> {
        unreachable!()
    }

    fn baseline(
        &self,
        _: &str,
        _: &[Map<String, Value>],
        _: &ScanContext,
    ) -> Result<Seen, Failure> {
        unreachable!()
    }

    fn describe_baseline(&self, _: Option<&Value>) -> Option<String> {
        unreachable!()
    }
}

#[test]
fn a_panic_outside_the_reading_of_a_unit_ends_the_round_without_a_verdict() {
    let fx = Fixture::new();
    fx.finish(&FakeRule::new(&[APP], |_, _| holds(&["k"])));
    let before = fx.json();
    let exit = guarded(&mut Vec::new(), &mut Vec::new(), |output| {
        conclude(&fx.run_all(&[&PanicsBetweenUnits]), output)
    });
    assert_eq!(exit, Exit::FAILED);
    let after = fx.json();
    assert_eq!(after["runs"]["done"], before["runs"]["done"]);
    assert_eq!(after["scopes"], before["scopes"]);
}

/// Needs a baseline; `mark` answers for every unit.
fn marking<'a>(
    units: &[&'a str],
    mark: impl Fn(&ScanContext) -> Result<Option<Value>, Failure> + 'a,
) -> FakeRule<'a> {
    let mut rule = FakeRule::new(units, |_, _| holds(&[]));
    rule.needs_baseline = true;
    rule.mark = Box::new(move |_, context| mark(context));
    rule
}

#[test]
fn a_baseline_is_not_locked_while_it_reads_and_stops_when_the_time_ends() {
    let fx = Fixture::new();
    let rule = marking(&[APP, OTHER], |_| {
        let locked = fx
            .ledger
            .update(Duration::ZERO, |_| Ok::<_, StoreError>(()));
        locked.unwrap();
        fx.clock.advance(45);
        Ok(Some(json!({"floor": "7"})))
    });
    let marked = fx.runner(&[&rule]).baseline().result.unwrap();
    let results: Vec<_> = marked
        .iter()
        .map(|unit| match &unit.result {
            Ok((mark, _)) => format!("{mark:?}"),
            Err(failure) => failure.code.clone(),
        })
        .collect();
    assert_eq!(results, ["Marked", "budget_exhausted"]);
    assert_eq!(at(&fx.json(), APP)["memo"], json!({"floor": "7"}));
    assert_eq!(at(&fx.json(), OTHER)["baseline"], Value::Null);

    fx.runner(&[&rule]).baseline().result.unwrap();
    assert_eq!(*rule.asked.borrow(), [APP, OTHER]);
    assert_eq!(fx.json()["runs"]["open"], json!({}));
}

#[test]
fn a_baseline_marked_by_another_command_in_the_meantime_is_the_one_reported() {
    let fx = Fixture::new();
    let first = marking(&[APP], |_| Ok(Some(json!({"floor": "7"}))));
    let second = marking(&[APP], |_| {
        fx.runner(&[&first]).baseline().result.unwrap();
        Ok(Some(json!({"floor": "9"})))
    });
    let marked = fx.runner(&[&second]).baseline().result.unwrap();
    let (mark, memo) = marked[0].result.as_ref().unwrap();
    assert_eq!(*mark, BaselineMark::AlreadyMarked);
    assert_eq!(memo, &Some(json!({"floor": "7"})));
}

#[test]
fn only_the_first_of_two_repairs_replaces_a_broken_baseline() {
    let fx = Fixture::new();
    let broken = marking(&[APP], |_| Ok(Some(json!("broken"))));
    fx.runner(&[&broken]).baseline().result.unwrap();
    let first = marking(&[APP], |_| Ok(Some(json!("first"))));
    let second = marking(&[APP], |_| {
        let marked = fx.runner(&[&first]).baseline().result.unwrap();
        let mark = marked[0].result.as_ref().unwrap().0;
        assert_eq!(mark, BaselineMark::Remade);
        Ok(Some(json!("second")))
    });
    let marked = fx.runner(&[&second]).baseline().result.unwrap();
    let (mark, memo) = marked[0].result.as_ref().unwrap();
    assert_eq!(*mark, BaselineMark::AlreadyMarked);
    assert_eq!(memo, &Some(json!("first")));
}

#[test]
fn a_baseline_whose_ledger_disappears_writes_nothing() {
    let fx = Fixture::new();
    let first = marking(&[APP], |_| Ok(None));
    fx.runner(&[&first]).baseline().result.unwrap();
    for reads in [true, false] {
        let ledger = fs::read(fx.ledger.path()).unwrap();
        let removing = marking(&[APP, OTHER], |_| {
            fs::remove_file(fx.ledger.path()).unwrap();
            let failure = || Failure {
                code: "auth".to_string(),
                class: Class::Fix,
            };
            reads.then_some(None).ok_or_else(failure)
        });
        let error = fx.runner(&[&removing]).baseline().result.unwrap_err();
        assert!(error.line().starts_with("오류[file_changed]: "));
        assert!(!fx.ledger.path().exists());
        fs::write(fx.ledger.path(), ledger).unwrap();
    }
}

#[test]
fn a_rule_without_a_baseline_is_not_asked_for_one() {
    let fx = Fixture::new();
    let mut rule = marking(&[APP], |_| unreachable!());
    rule.needs_baseline = false;
    assert!(fx.runner(&[&rule]).baseline().result.unwrap().is_empty());
}

#[test]
fn an_item_nobody_acknowledged_comes_back_when_its_lease_ends() {
    let fx = Fixture::new();
    let rule = FakeRule::new(&[APP], |_, _| holds(&["k"]));
    fx.run(&rule);
    let claim = || {
        let due = fx.runner(&[&rule]).claim().result.unwrap();
        let attempts: Vec<_> = due.items.iter().map(|item| item.attempt).collect();
        (due.at, attempts)
    };
    assert_eq!(claim(), (NOW, vec![1]));
    fx.clock.advance(HOUR - 1);
    assert_eq!(fx.finish(&rule).0, 1);
    assert_eq!(claim(), (NOW + HOUR - 1, vec![]));
    fx.clock.advance(1);
    assert_eq!(claim().1, [0; 0]);
    assert_eq!(fx.finish(&rule).0, 0);
    assert_eq!(claim().1, [2]);

    let keys = ["k".to_string()];
    fx.runner(&[&rule]).ack(&keys, None).result.unwrap();
    fx.clock.advance(HOUR);
    assert_eq!(fx.finish(&rule).0, 1);
}

struct Closed;

impl Write for Closed {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Fails only once the buffered text has to leave.
struct FullDisk;

impl Write for FullDisk {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        Ok(text.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::ErrorKind::StorageFull.into())
    }
}

#[test]
fn a_lost_answer_is_a_failure_that_loses_no_item() {
    let broken: [Box<dyn Write>; 2] = [Box::new(Closed), Box::new(FullDisk)];
    for mut stdout in broken {
        let fx = Fixture::new();
        let rule = FakeRule::new(&[APP], |_, _| holds(&["k"]));
        let exit = guarded(&mut stdout, &mut Vec::new(), |output| {
            let exit = conclude(&fx.run(&rule), output);
            assert_eq!(exit, Exit::OK);
            output.answer("1\n");
            exit
        });
        assert_eq!(exit, Exit::FAILED);

        let report = fx.run(&rule).result.unwrap();
        assert_eq!((report.verdict, report.added), (Verdict::Pending, 0));
        let mut ledger = Ledger::from_document(object(fx.json()), NOW).unwrap();
        let due = ledger.claim(NOW);
        assert_eq!((due.items.len(), due.items[0].attempt), (1, 1));
    }
}

#[test]
fn a_lost_answer_hides_neither_no_change_nor_another_failure() {
    let fx = Fixture::new();
    let quiet = FakeRule::new(&[APP], |_, _| holds(&[]));
    let answer = |exit: Exit| {
        guarded(&mut Closed, &mut Closed, |output: &mut Output| {
            output.say("a note");
            output.answer("text\n");
            exit
        })
    };
    let report = fx.run(&quiet).result.unwrap();
    let no_change = Exit::of_round(&report.verdict);
    assert_eq!(no_change.code(), 1);
    assert_eq!(answer(no_change), Exit::FAILED);
    for exit in [Exit::USAGE, Exit::BAD_CONFIG, Exit::LEDGER, Exit::FAILED] {
        assert_eq!(answer(exit), exit);
    }
}

#[test]
fn a_command_that_answers_keeps_its_exit() {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let exit = guarded(&mut stdout, &mut stderr, |output| {
        output.answer("text\n");
        output.say("a note");
        Exit::OK
    });
    assert_eq!(exit, Exit::OK);
    assert_eq!((stdout, stderr), (b"text\n".to_vec(), b"a note\n".to_vec()));

    let lost_note = guarded(&mut Vec::new(), &mut Closed, |output| {
        output.say("a note");
        Exit::OK
    });
    assert_eq!(lost_note, Exit::OK);
}

#[test]
fn panics_unwind_in_every_build() {
    let manifest = include_str!("../Cargo.toml");
    let setting = manifest.lines().find(|line| line.starts_with("panic"));
    assert_eq!(setting, None);
}
