mod check_engine_mocks;

use atelier::check::commands::output::{guarded, Output};
use atelier::check::commands::round::conclude;
use atelier::check::core::engine::{
    BaselineMark, Class, Exit, Failure, Ledger, Round, Runner, Scan, Verdict,
};
use atelier::check::core::rules::{CheckRule, ScanContext};
use atelier::config::core::checks::Rule;
use atelier::shared::clock::Clock;
use atelier::shared::store::{AtelierHome, Document, StoreError};
use check_engine_mocks::*;
use serde_json::{json, Map, Value};
use std::cell::{Cell, RefCell};
use std::fs;
use std::io::{self, Write};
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

type Mark<'a> = Box<dyn Fn(&ScanContext) -> Result<Option<Value>, Failure> + 'a>;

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
            mark: Box::new(|_| unreachable!("a round does not mark baselines")),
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
    ) -> Result<Option<Value>, Failure> {
        self.asked.borrow_mut().push(unit.to_string());
        (self.mark)(context)
    }

    fn describe_baseline(&self, memo: Option<&Value>) -> Option<String> {
        (memo != Some(&json!("broken"))).then(String::new)
    }
}

fn holds(keys: &[&str]) -> Result<Scan, Failure> {
    Ok(Scan {
        found: found(keys),
        memo: None,
    })
}

fn broken() -> Result<Scan, Failure> {
    Err(Failure {
        code: "auth".to_string(),
        class: Class::Fix,
    })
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
fn a_round_without_units_is_not_no_change() {
    let fx = Fixture::new();
    assert_eq!(fx.finish(&FakeRule::new(&[], |_, _| holds(&[]))).0, 5);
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
fn a_panicking_rule_ends_in_a_failure_and_writes_no_verdict() {
    let fx = Fixture::new();
    fx.finish(&FakeRule::new(&[APP], |_, _| holds(&[])));
    let done = fx.json()["runs"]["done"].clone();
    let rule = FakeRule::new(&[APP], |_, _| panic!("a mistake in the rule"));

    assert_eq!(fx.finish(&rule).0, 5);
    assert_eq!(fx.json()["runs"]["done"], done);
    let next = FakeRule::new(&[APP], |_, _| holds(&["k"]));
    assert_eq!(fx.finish(&next).0, 0);
}

/// Needs a baseline; `mark` answers for every unit.
fn marking<'a>(
    units: &[&'a str],
    mark: impl Fn(&ScanContext) -> Result<Option<Value>, Failure> + 'a,
) -> FakeRule<'a> {
    let mut rule = FakeRule::new(units, |_, _| holds(&[]));
    rule.needs_baseline = true;
    rule.mark = Box::new(mark);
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
