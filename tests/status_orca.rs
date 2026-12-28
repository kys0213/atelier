//! The Orca section of `status` with Orca in memory.

mod ade_support;

use ade_support::orca::{Fault, World};
use ade_support::{armed, claimed, registered, stored, unrelated, AT};
use atelier::ade::core::record::{Field, InstallRecord};
use atelier::ade::core::texts::texts;
use atelier::config::core::key::Job;
use atelier::sources::orca::{Automation, Run};
use atelier::status::commands::orca::{section, Place};
use serde_json::{json, Value};

const INTAKE: Job = Job::Intake;
const HEALTH: Job = Job::Health;
const REPO: &str = "example-org/app";
const INSTALL: &str = "atelier ade plugin install --orca";
const UNCLAIMED: &str = "아무도 가져가지 않습니다";
const PERMISSION: &str = "실행할 권한";
const MINUTE: u64 = 60;

fn shown(world: &World) -> String {
    let files = world.files();
    section(&Place {
        files: &files,
        orca: world,
        clock: world,
        elsewhere: Vec::new(),
    })
}

fn run(status: &str) -> Run {
    Run {
        status: status.to_string(),
        created_at: 1,
    }
}

fn on(automation: Automation) -> Automation {
    Automation {
        enabled: true,
        ..automation
    }
}

fn entry(record: InstallRecord, job: Job) -> Value {
    Value::Object(record.into_document())["jobs"][job.name()].clone()
}

fn ledger(exit: u8) -> Value {
    json!({"schema": 1, "gen": 1,
        "runs": {"done": {"gen": 1, "at": AT - 5, "end": AT - 3, "exit": exit}},
        "scopes": {"new.issue": {REPO: {"gen": 1, "baseline": {"at": 1}, "memo": {"floor": "7"}}}}})
}

/// Both automations are on, and `intake` is as `record` and `automation` say.
fn with(record: InstallRecord, automation: Option<Automation>) -> World {
    let world = World::new();
    let health = on(stored(HEALTH));
    let jobs =
        json!({"intake": entry(record, INTAKE), "health": entry(armed(HEALTH, &health), HEALTH)});
    world.write("install.json", json!({"schema": 1, "jobs": jobs}));
    world.write(
        "config.json",
        json!({"schema": 1, "repos": [REPO], "account": "octocat"}),
    );
    std::fs::create_dir_all(world.path("state")).unwrap();
    for job in Job::ALL {
        world.write(&format!("state/{}.json", job.name()), ledger(1));
    }
    let mut automations = vec![health, on(unrelated())];
    automations.extend(automation);
    *world.automations.borrow_mut() = automations;
    world
}

fn healthy() -> World {
    with(armed(INTAKE, &stored(INTAKE)), Some(on(stored(INTAKE))))
}

#[track_caller]
fn assert_shows(world: &World, parts: &[&str]) -> String {
    let shown = shown(world);
    for part in parts {
        assert!(shown.contains(part), "no {part:?} in\n{shown}");
    }
    assert_eq!(world.changes(), [""; 0]);
    shown
}

#[test]
fn automations_that_work_have_nothing_to_do() {
    let world = healthy();
    *world.runs.borrow_mut() = vec![
        run("completed"),
        run("skipped_precheck"),
        run("failed"),
        run("skipped_precheck"),
        run("skipped_other"),
    ];
    let parts = [
        "Orca 자동화",
        "atelier/intake: 켜짐",
        "atelier/health: 켜짐",
        "확인 · 변화 없음",
        "실행 2회",
        "건너뜀 3회",
        "정확하지 않",
        "할 일 없음",
    ];
    let shown = assert_shows(&world, &parts);
    assert!(!shown.contains("할 일:"), "{shown}");
    assert!(!shown.contains("시작 실패"), "{shown}");
}

#[test]
fn a_run_whose_agent_did_not_start_is_counted_apart() {
    let world = healthy();
    let statuses = [
        "pending",
        "dispatching",
        "dispatched",
        "completed",
        "dispatch_failed",
        "dispatch_failed",
        "skipped_missed",
    ];
    *world.runs.borrow_mut() = statuses.map(run).to_vec();
    assert_shows(&world, &["실행 4회, 시작 실패 2회, 건너뜀 1회"]);
}

fn runs(statuses: &[(&str, u64)]) -> Vec<Run> {
    let runs = statuses.iter().map(|(status, created_at)| Run {
        created_at: *created_at,
        ..run(status)
    });
    runs.collect()
}

#[test]
fn a_last_round_that_orca_could_not_start_is_told() {
    let refused = "skipped_unavailable";
    for (statuses, todo) in [
        (&[(refused, 3)][..], true),
        (&[(refused, 3), ("completed", 2)], true),
        (&[("completed", 2), (refused, 3)], true),
        (&[(refused, 3), ("skipped_precheck", 4)], false),
        (&[("skipped_precheck", 4), (refused, 3)], false),
        (&[("completed", 4), (refused, 3)], false),
        (&[("skipped_missed", 4), (refused, 3)], false),
        (&[], false),
    ] {
        let world = healthy();
        *world.runs.borrow_mut() = runs(statuses);
        let shown = assert_shows(&world, &["atelier/intake: 켜짐", "atelier/health: 켜짐"]);
        let told = shown.matches("할 일: Orca가 최근 회차를 시작하지 못했습니다");
        assert_eq!(told.count(), if todo { 2 } else { 0 }, "{shown}");
        assert_eq!(shown.contains("봇이 멈춰 있는지"), todo, "{shown}");
        assert_eq!(shown.contains("할 일 없음"), !todo, "{shown}");
    }

    let world = healthy();
    *world.runs.borrow_mut() = runs(&[(refused, 3)]);
    for job in Job::ALL {
        world.change(job, |automation| automation.enabled = false);
    }
    let shown = assert_shows(&world, &["건너뜀 1회", "할 일 없음"]);
    assert!(!shown.contains("봇이 멈춰"), "{shown}");
}

#[test]
fn a_last_round_whose_agent_did_not_start_is_told_as_a_notice() {
    let failed = "dispatch_failed";
    for (statuses, told) in [
        (&[(failed, 3)][..], true),
        (&[(failed, 3), (failed, 2), (failed, 1)], true),
        (&[(failed, 3), ("completed", 2)], true),
        (&[("completed", 2), (failed, 3)], true),
        (&[(failed, 3), ("skipped_precheck", 4)], false),
        (&[("skipped_precheck", 4), (failed, 3)], false),
        (&[("completed", 4), (failed, 3)], false),
        (&[("dispatching", 4), (failed, 3)], false),
        (&[], false),
    ] {
        let world = healthy();
        *world.runs.borrow_mut() = runs(statuses);
        let shown = assert_shows(&world, &["atelier/intake: 켜짐", "atelier/health: 켜짐"]);
        let notices = shown.matches("알림: Orca가 최근 회차에서 에이전트를 시작하지 못했습니다");
        assert_eq!(notices.count(), if told { 2 } else { 0 }, "{shown}");
        assert_eq!(shown.contains("실행 기록에서 이유를"), told, "{shown}");
        assert_eq!(shown.contains("시작에 성공하면"), told, "{shown}");
        assert_eq!(shown.contains("할 일 없음"), !told, "{shown}");
        assert!(!shown.contains("할 일:"), "{shown}");
    }

    let world = healthy();
    *world.runs.borrow_mut() = runs(&[("skipped_unavailable", 4), (failed, 3)]);
    let shown = assert_shows(&world, &["할 일: Orca가 최근 회차를 시작하지 못했습니다"]);
    assert!(!shown.contains("에이전트를 시작하지"), "{shown}");

    let world = healthy();
    *world.runs.borrow_mut() = runs(&[(failed, 3)]);
    for job in Job::ALL {
        world.change(job, |automation| automation.enabled = false);
    }
    let shown = assert_shows(&world, &["시작 실패 1회", "할 일 없음"]);
    assert!(!shown.contains("에이전트를 시작하지"), "{shown}");
}

#[test]
fn without_a_registration_orca_is_not_started() {
    for record in [None, Some(json!({"schema": 1, "jobs": {}}))] {
        let world = World::new();
        if let Some(record) = record {
            world.write("install.json", record);
        }
        let shown = shown(&world);
        assert!(shown.contains("등록하지 않았습니다"), "{shown}");
        assert!(shown.contains(INSTALL), "{shown}");
        assert!(!shown.contains("할 일"), "{shown}");
        assert_eq!(world.calls(), [""; 0]);
    }
}

#[test]
fn the_end_of_the_last_check_is_told() {
    let at = |text: &str| format!("확인 · {text}");
    for (exit, told, todo) in [
        (0, "처리할 건이 있음", false),
        (1, "변화 없음", false),
        (5, "atelier check preview intake", true),
        (9, "종료 코드 9", true),
    ] {
        let world = healthy();
        world.write("state/intake.json", ledger(exit));
        let shown = assert_shows(&world, &[told]);
        assert_eq!(shown.contains("할 일:"), todo, "{shown}");
        assert!(todo || shown.contains(&at(told)), "{shown}");
    }
    let world = healthy();
    std::fs::remove_file(world.path("state/health.json")).unwrap();
    assert_shows(&world, &["확인한 적 없음"]);
    for broken in ["{", r#"{"schema": 1, "scopes": 3}"#, r#"{"schema": 2}"#] {
        world.write("state/health.json", broken);
        assert_shows(&world, &["할 일:", "state/health.json"]);
    }
}

#[test]
fn what_is_left_of_a_registration_has_a_next_step() {
    let ours = || stored(INTAKE);
    let edited = |automation: Automation| Automation {
        prompt: format!("my own\n{}", texts(INTAKE).mark),
        ..automation
    };
    let old = Automation {
        prompt: format!("older\n{}", texts(INTAKE).mark),
        ..ours()
    };
    let mut arming = registered(INTAKE, &ours());
    let registration = arming.entry_mut(INTAKE).unwrap();
    registration.registration_mut().unwrap().begin_arming(AT);
    let mut replacing = armed(INTAKE, &ours());
    let registration = replacing.entry_mut(INTAKE).unwrap();
    let registration = registration.registration_mut().unwrap();
    registration.begin_replacing(Field::Prompt, &old);

    let enable = "orca automations edit 'auto-intake' --enabled";
    let cases = [
        (claimed(INTAKE), None, true, vec![INSTALL]),
        (claimed(INTAKE), Some(ours()), true, vec!["꺼짐", INSTALL]),
        (
            armed(INTAKE, &old),
            Some(on(old.clone())),
            true,
            vec!["옛 글", INSTALL],
        ),
        (
            registered(INTAKE, &ours()),
            Some(ours()),
            true,
            vec!["꺼짐", INSTALL],
        ),
        (
            registered(INTAKE, &ours()),
            Some(on(ours())),
            true,
            vec!["켜짐", INSTALL],
        ),
        (arming, Some(ours()), true, vec!["꺼짐", enable]),
        (
            registered(INTAKE, &ours()),
            Some(edited(ours())),
            true,
            vec![enable],
        ),
        (replacing, Some(on(edited(ours()))), true, vec![INSTALL]),
        (
            armed(INTAKE, &ours()),
            Some(on(edited(ours()))),
            false,
            vec!["직접 고친 값: 프롬프트"],
        ),
        (
            armed(INTAKE, &ours()),
            Some(on(Automation {
                rrule: None,
                ..ours()
            })),
            false,
            vec!["직접 고친 값: 주기"],
        ),
        (
            armed(INTAKE, &ours()),
            Some(ours()),
            false,
            vec!["Orca에서 끈", enable],
        ),
        (
            armed(INTAKE, &ours()),
            None,
            false,
            vec![
                "목록에 없음",
                "Orca에서 지웠거나 Orca의 profile을 바꾼 것",
                "등록한 profile에서 실행하세요",
                "정말 지웠을 때만 `atelier ade plugin uninstall --orca`",
            ],
        ),
    ];
    for (index, (record, automation, todo, parts)) in cases.into_iter().enumerate() {
        let world = with(record, automation);
        let shown = assert_shows(&world, &parts);
        assert_eq!(shown.contains("할 일:"), todo, "{index}\n{shown}");
        assert_eq!(shown.contains("할 일 없음"), !todo, "{index}\n{shown}");
    }
}

#[test]
fn a_value_that_the_record_does_not_know_is_not_called_changed() {
    let mut record = claimed(INTAKE);
    let entry = record.entry_mut(INTAKE).unwrap();
    entry.adopt(&stored(INTAKE));
    entry.registration_mut().unwrap().arm(AT);
    let zone = |automation: Automation| {
        let mut automation = on(automation);
        let others = &mut automation.others;
        others.insert("timezone".to_string(), json!("UTC"));
        automation
    };
    let world = with(record, Some(zone(stored(INTAKE))));
    let shown = assert_shows(&world, &["atelier/intake: 켜짐", "할 일 없음"]);
    assert!(!shown.contains("직접 고친 값"), "{shown}");

    let known = armed(INTAKE, &stored(INTAKE));
    let world = with(known, Some(zone(stored(INTAKE))));
    assert_shows(&world, &["직접 고친 값: 그 밖의 설정", "할 일 없음"]);
}

#[test]
fn automations_that_stop_an_install_are_told() {
    let world = with(claimed(INTAKE), Some(stored(INTAKE)));
    let twin = Automation {
        id: "twin".to_string(),
        ..stored(INTAKE)
    };
    world.automations.borrow_mut().push(twin);
    assert_shows(&world, &["할 일:", "auto-intake, twin"]);

    let mut record = world.json("install.json");
    record["jobs"].as_object_mut().unwrap().remove("intake");
    world.write("install.json", record);
    world
        .automations
        .borrow_mut()
        .retain(|a| a.id != "auto-intake" && a.id != "twin");
    assert_shows(
        &world,
        &["atelier/intake: 등록되지 않음", "할 일:", INSTALL],
    );
}

#[test]
fn a_missing_value_or_baseline_is_told() {
    let world = healthy();
    world.write(
        "config.json",
        json!({"schema": 1, "repos": [REPO, "example-org/other"], "x": 1}),
    );
    let parts = [
        "경고:",
        "기준이 없는 저장소",
        "atelier check baseline intake",
        "atelier config set account",
    ];
    assert_shows(&world, &parts);
    world.write("config.json", json!({"schema": 1, "account": "octocat"}));
    assert_shows(&world, &["할 일:", "--repo"]);
}

#[test]
fn a_part_that_cannot_be_read_does_not_hide_the_rest() {
    let world = healthy();
    world.running.set(false);
    let shown = assert_shows(&world, &["할 일:", "Orca가 실행 중이", "확인 · 변화 없음"]);
    assert!(!shown.contains("할 일 없음"), "{shown}");

    // status, automations, runs, runs
    for call in [1, 2] {
        let world = healthy();
        world.fail(call, Fault::NotDone);
        assert_shows(&world, &["제한 시간", "확인 · 변화 없음"]);
    }
    for call in [3, 4] {
        let world = healthy();
        world.fail(call, Fault::NotDone);
        let parts = [
            "실행 기록을 읽지 못",
            "atelier/intake: 켜짐",
            "atelier/health: 켜짐",
            "실행 0회",
        ];
        let shown = assert_shows(&world, &parts);
        assert!(!shown.contains("할 일 없음"), "{shown}");
    }
}

#[test]
fn a_file_that_cannot_be_used_is_told_before_orca_is_started() {
    for (file, content) in [
        ("config.json", "{"),
        ("config.json", r#"{"schema": 1, "repos": 3}"#),
        ("install.json", "{"),
        ("install.json", r#"{"schema": 2}"#),
        (
            "install.json",
            r#"{"schema": 1, "jobs": {"intake": {"id": "a"}}}"#,
        ),
    ] {
        let world = healthy();
        world.write(file, content);
        let shown = shown(&world);
        assert!(
            shown.contains(file) && shown.contains("확인 · 변화 없음"),
            "{shown}"
        );
        assert!(
            shown.contains("실패:") && !shown.contains("할 일 없음"),
            "{shown}"
        );
        assert_eq!(world.calls(), [""; 0]);
    }
}

#[test]
fn text_of_orca_cannot_reach_the_terminal() {
    let mut theirs = stored(INTAKE);
    theirs.id = "a\u{1b}b".to_string();
    let world = with(armed(INTAKE, &theirs), Some(theirs));
    let shown = assert_shows(&world, &["Orca에서 끈"]);
    assert!(
        !shown.contains('\u{1b}') && !shown.contains("automations edit"),
        "{shown}"
    );
}

#[test]
fn a_copy_of_the_user_is_told() {
    let copy = |id: &str, enabled| Automation {
        id: id.to_string(),
        name: "my copy".to_string(),
        enabled,
        ..stored(INTAKE)
    };
    for (own, copies, todo) in [
        (true, vec![copy("copy-1", true)], true),
        (true, vec![copy("copy-1", false)], false),
        (
            true,
            vec![copy("copy-1", false), copy("copy-2", true)],
            true,
        ),
        (false, vec![copy("copy-1", true)], true),
        (false, vec![copy("copy-1", false)], false),
        (
            false,
            vec![copy("copy-1", false), copy("copy-2", false)],
            false,
        ),
    ] {
        let world = with(
            armed(INTAKE, &stored(INTAKE)),
            own.then(|| on(stored(INTAKE))),
        );
        world.automations.borrow_mut().extend(copies.clone());
        let shown = assert_shows(&world, &["my copy"]);
        for copy in copies {
            let label = if copy.enabled { "할 일:" } else { "알림:" };
            let line = shown.lines().find(|line| line.contains(&copy.id)).unwrap();
            assert!(line.trim_start().starts_with(label), "{shown}");
        }
        assert_eq!(shown.contains("할 일:"), todo, "{shown}");
        assert_eq!(shown.contains("할 일 없음"), !todo, "{shown}");
    }
}

#[test]
fn a_repo_that_goes_on_failing_is_told_beside_work_that_waits() {
    let failing = |exit: u8, code: &str, since: u64, count: u64| {
        let world = healthy();
        let class = if code == "network" {
            "transient"
        } else {
            "fix"
        };
        let mut ledger = ledger(exit);
        ledger["scopes"]["new.issue"][REPO]["fail"] =
            json!({"code": code, "class": class, "since": since, "count": count});
        world.write("state/intake.json", ledger);
        world
    };
    let told = ["할 일:", REPO, "new.issue", "atelier check preview intake"];
    for (exit, code, minutes, count, todo) in [
        (0, "auth", 0, 1, true),
        (5, "auth", 0, 1, true),
        (0, "network", 30, 2, true),
        (0, "network", 29, 2, false),
        (0, "network", 30, 1, false),
        (5, "network", 29, 2, false),
    ] {
        let world = failing(exit, code, AT - minutes * MINUTE, count);
        let shown = assert_shows(&world, if todo { &told } else { &[] });
        assert_eq!(shown.contains("할 일:"), todo, "{shown}");
        assert_eq!(shown.contains(&format!("code {code}")), todo, "{shown}");
        assert_eq!(shown.contains("할 일 없음"), !todo, "{shown}");
    }

    let world = failing(0, "auth", 1_000_000_000, 9);
    assert_shows(&world, &["2001-09-0"]);
    world.change(INTAKE, |a| a.enabled = false);
    let shown = assert_shows(&world, &["Orca에서 끈"]);
    assert!(!shown.contains("할 일:"), "{shown}");

    let world = failing(0, "auth", AT, 1);
    let mut left = world.json("state/intake.json");
    let scope = left["scopes"]["new.issue"][REPO].clone();
    left["scopes"]["new.issue"] = json!({REPO: ledger(0)["scopes"]["new.issue"][REPO],
                                         "example-org/removed": scope});
    world.write("state/intake.json", left);
    let shown = assert_shows(&world, &["할 일 없음"]);
    assert!(!shown.contains("removed"), "{shown}");
}

fn with_checks(job: Job, checks: &[&str]) -> World {
    let world = healthy();
    world.write(
        "config.json",
        json!({"schema": 1, "repos": [REPO], "account": "octocat",
               "jobs": {job.name(): {"checks": checks}}}),
    );
    world
}

#[test]
fn a_check_that_this_version_does_not_know_is_told() {
    const LATER: &str = "new.discord";
    let skipped = "할 일: 이 버전이 모르는 점검을 건너뜁니다";
    let stopped = "할 일: 이 버전이 아는 점검이 없어 확인이 멈춰 있습니다";
    for (job, known) in [(INTAKE, "new"), (HEALTH, "health")] {
        for exit in [0, 1, 3] {
            let world = with_checks(job, &[known, LATER]);
            world.write(&format!("state/{}.json", job.name()), ledger(exit));
            let shown = assert_shows(&world, &["경고:", LATER, skipped]);
            assert_eq!(shown.matches(skipped).count(), 1, "{shown}");
            assert!(!shown.contains("할 일 없음"), "{shown}");
            assert!(!shown.contains("실패"), "{shown}");
        }
        let world = with_checks(job, &[LATER]);
        let shown = assert_shows(&world, &["경고:", LATER, stopped]);
        assert!(!shown.contains(skipped), "{shown}");
    }
}

#[test]
fn a_round_that_skipped_a_check_is_no_failure() {
    let world = healthy();
    world.write("state/intake.json", ledger(3));
    let shown = assert_shows(&world, &["확인 · 아는 점검에는 변화 없음", "할 일 없음"]);
    assert!(!shown.contains("실패"), "{shown}");
}

#[test]
fn a_skipped_check_of_a_job_that_the_user_turned_off_is_only_a_warning() {
    let world = with_checks(INTAKE, &["new", "new.discord"]);
    world.change(INTAKE, |automation| automation.enabled = false);
    let shown = assert_shows(&world, &["경고:", "new.discord", "할 일 없음"]);
    assert!(!shown.contains("할 일:"), "{shown}");
}

#[test]
fn a_check_that_stopped_is_told_after_a_day() {
    const DAY: u64 = 24 * 60 * 60;
    let told = ["할 일:", "24시간", "atelier check preview health"];
    let assert_told = |world: &World, limit: u64| {
        let mut intake = ledger(1);
        intake["runs"]["done"]["end"] = json!(AT + DAY);
        world.write("state/intake.json", intake);
        world.now.set(limit);
        let shown = assert_shows(world, &["atelier/health: 켜짐"]);
        assert!(!shown.contains("24시간"), "{shown}");
        world.now.set(limit + 1);
        assert_shows(world, &told);
    };
    let ended = healthy();
    assert_told(&ended, AT - 3 + DAY);

    let never = healthy();
    std::fs::remove_file(never.path("state/health.json")).unwrap();
    assert_told(&never, AT + 50 + DAY);

    let mut open = ledger(1);
    open["gen"] = json!(3);
    open["runs"] = json!({"open": {"2": {"at": AT + DAY}, "3": {"at": AT + DAY + 5}}});
    let unfinished = healthy();
    unfinished.write("state/health.json", open);
    assert_told(&unfinished, AT + 50 + DAY);

    let mut record = registered(HEALTH, &stored(HEALTH));
    let registration = record.entry_mut(HEALTH).unwrap().registration_mut();
    registration.unwrap().begin_arming(AT + 50);
    let cut = healthy();
    let mut jobs = cut.json("install.json");
    jobs["jobs"]["health"] = entry(record, HEALTH);
    cut.write("install.json", jobs);
    std::fs::remove_file(cut.path("state/health.json")).unwrap();
    assert_told(&cut, AT + 50 + DAY);

    for job in Job::ALL {
        ended.change(job, |a| a.enabled = false);
    }
    let shown = assert_shows(&ended, &["할 일 없음"]);
    assert!(!shown.contains("24시간"), "{shown}");
}

/// `rounds` ended with work that nobody took, the oldest since `since`.
fn waiting_ledger(rounds: u64, since: u64) -> Value {
    let item = |first: u64| {
        json!({"state": "pending", "first": first, "seen": first, "tries": 0,
                                "facts": {}, "untrusted": {}})
    };
    let mut left = ledger(0);
    left["runs"]["unclaimed"] = json!(rounds);
    left["scopes"]["new.issue"][REPO]["items"] = json!({"7": item(since), "8": item(AT)});
    left
}

fn waiting(job: Job, rounds: u64, since: u64) -> World {
    let world = healthy();
    let left = waiting_ledger(rounds, since);
    world.write(&format!("state/{}.json", job.name()), left);
    world
}

#[test]
fn work_that_nobody_takes_is_told_after_three_rounds_and_an_hour() {
    for job in Job::ALL {
        for (rounds, age, todo) in [
            (0, 0, false),
            (3, 60 * MINUTE - 1, false),
            (2, 60 * MINUTE, false),
            (3, 60 * MINUTE, true),
        ] {
            let world = waiting(job, rounds, AT - age);
            let parts: &[&str] = if todo {
                &["할 일:", UNCLAIMED, PERMISSION, "atelier"]
            } else {
                &["할 일 없음"]
            };
            let shown = assert_shows(&world, parts);
            assert_eq!(shown.contains(UNCLAIMED), todo, "{shown}");
            assert_eq!(shown.contains("할 일 없음"), !todo, "{shown}");
        }
    }
}

#[test]
fn work_that_waits_for_a_job_that_the_user_stopped_is_not_told() {
    let world = waiting(INTAKE, 3, AT - 60 * MINUTE);
    world.change(INTAKE, |automation| automation.enabled = false);
    let shown = assert_shows(&world, &["Orca에서 끈", "할 일 없음"]);
    assert!(!shown.contains(UNCLAIMED), "{shown}");
    world
        .automations
        .borrow_mut()
        .retain(|automation| automation.id != "auto-intake");
    let shown = assert_shows(&world, &["목록에 없습니다", "할 일 없음"]);
    assert!(!shown.contains(UNCLAIMED), "{shown}");
}

#[test]
fn a_job_that_may_have_stopped_before_it_was_on_is_not_called_turned_off() {
    let mut told = registered(INTAKE, &stored(INTAKE));
    let registration = told.entry_mut(INTAKE).unwrap().registration_mut().unwrap();
    registration.begin_arming(AT);
    registration.leave_to_user(AT);
    let either = "켜다가 멈췄거나 Orca에서 끈 자동화입니다";
    let enable = "orca automations edit 'auto-intake' --enabled";

    let world = with(told, Some(stored(INTAKE)));
    let mut left = waiting_ledger(3, AT - 60 * MINUTE);
    left["runs"]["done"]["exit"] = json!(5);
    for ledger in [ledger(1), left] {
        world.write("state/intake.json", ledger);
        let shown = assert_shows(&world, &["꺼짐", either, enable, "할 일 없음"]);
        assert!(!shown.contains("할 일:"), "{shown}");
    }

    let world = with(armed(INTAKE, &stored(INTAKE)), Some(stored(INTAKE)));
    let shown = assert_shows(&world, &["알림: Orca에서 끈 자동화입니다", enable]);
    assert!(!shown.contains("켜다가"), "{shown}");
}

#[test]
fn work_that_waits_for_a_job_that_cannot_start_needs_the_settings_first() {
    let checks = |checks: &[&str]| {
        json!({"schema": 1, "repos": [REPO], "account": "octocat",
               "jobs": {"intake": {"checks": checks}}})
    };
    for config in [
        json!({"schema": 1, "account": "octocat"}),
        checks(&[]),
        checks(&["new.discord"]),
    ] {
        let world = waiting(INTAKE, 3, AT - 60 * MINUTE);
        world.write("config.json", config);
        let shown = assert_shows(&world, &[UNCLAIMED, "설정"]);
        assert!(!shown.contains(PERMISSION), "{shown}");
    }
}

#[test]
fn a_job_with_no_check_is_told() {
    for job in Job::ALL {
        let world = with_checks(job, &[]);
        let unset = format!("atelier config set jobs.{}.checks --unset", job.name());
        let shown = assert_shows(&world, &["할 일: 점검 목록이 비어 있어", &unset]);
        assert_eq!(shown.matches("할 일:").count(), 1, "{shown}");
        assert!(!shown.contains("할 일 없음"), "{shown}");
    }
}

#[test]
fn what_the_settings_lack_is_told_without_orca() {
    let no_repos = json!({"schema": 1, "account": "octocat"});
    let no_baseline =
        json!({"schema": 1, "repos": [REPO, "example-org/other"], "account": "octocat"});
    let no_checks = json!({"schema": 1, "repos": [REPO], "account": "octocat",
                           "jobs": {"intake": {"checks": []}}});
    let cases = [
        (no_repos, "볼 저장소가 없습니다"),
        (no_baseline, "기준이 없는 저장소"),
        (no_checks, "점검 목록이 비어 있어"),
    ];
    let stops: [fn(&World); 3] = [
        |world| world.running.set(false),
        |world| world.fail(1, Fault::NotDone),
        |world| world.fail(2, Fault::NotDone),
    ];
    for (config, told) in cases {
        for stop in stops {
            let world = healthy();
            world.write("config.json", config.clone());
            stop(&world);
            let parts = ["atelier/intake: 켜짐을 확인하지 못함", told];
            let shown = assert_shows(&world, &parts);
            assert!(!shown.contains("Orca에서 끈"), "{shown}");
            assert!(!shown.contains("할 일 없음"), "{shown}");
        }

        let not_registered = healthy();
        not_registered.write("config.json", config.clone());
        let mut record = not_registered.json("install.json");
        record["jobs"].as_object_mut().unwrap().remove("intake");
        not_registered.write("install.json", record);
        not_registered.running.set(false);
        let shown = assert_shows(&not_registered, &["Orca가 실행 중이"]);
        assert!(!shown.contains(told), "{shown}");

        let broken = healthy();
        broken.write("config.json", config);
        broken.write("install.json", "{");
        let shown = assert_shows(&broken, &["install.json"]);
        assert!(!shown.contains(told), "{shown}");
    }
}

#[test]
fn work_that_nobody_takes_is_told_without_orca() {
    let world = waiting(INTAKE, 3, AT - 60 * MINUTE);
    world.running.set(false);
    assert_shows(&world, &[UNCLAIMED, PERMISSION]);
}

#[test]
fn text_of_a_broken_ledger_cannot_reach_the_terminal() {
    let of_repo = json!({"schema": 1, "scopes": {"new.issue": {"example-org/a\u{1b}[2Jb": 3}}});
    let of_item = json!({"schema": 1, "scopes": {"new.issue": {REPO:
        {"items": {"k\u{1b}[2J\u{202e}": {"state": "done"}}}}}});
    for broken in [of_repo, of_item] {
        let world = healthy();
        world.write("state/intake.json", broken);
        let shown = assert_shows(&world, &["할 일:", "state/intake.json", "\\u{1b}[2J"]);
        assert!(!shown.contains(['\u{1b}', '\u{202e}']), "{shown}");
        assert!(!shown.contains("기준이 없는 저장소"), "{shown}");
    }
}
