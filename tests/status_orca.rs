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

fn shown(world: &World) -> String {
    let files = world.files();
    section(&Place {
        files: &files,
        orca: world,
        clock: world,
        elsewhere: Vec::new(),
    })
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
    let run = |status: &str| Run {
        status: status.to_string(),
        started_at: None,
    };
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
            vec!["Orca에서 지운", "uninstall --orca"],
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
        assert_shows(&world, &parts);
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
