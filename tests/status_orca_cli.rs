//! `status` as the binary, with a fake `orca` in a temporary HOME.

mod ade_binary;
mod ade_support;
mod check_home;
mod fake_command;
mod orca_inside;

use ade_binary::{assert_ends, Ade};
use check_home::{Outcome, APP};
use serde_json::{json, Value};
use std::fs;
use std::process::Command;

const PLUGIN: &str = "옛 플러그인 atelier@kys-claude-plugin";

#[test]
fn answer_as_orca() {
    ade_binary::answer();
}

fn status(ade: &Ade) -> Command {
    let mut command = ade.atelier(&["status"]);
    command.env("TZ", "UTC");
    command
}

fn registered() -> Ade {
    let ade = Ade::new();
    let install = ["plugin", "install", "--orca", "--repo", APP, "--yes"];
    assert_ends(&ade.run(&mut ade.command(&install)), 0, &[]);
    fs::remove_file(ade.at("bin/orca.args")).unwrap();
    ade
}

fn assert_reports(ended: &Outcome, parts: &[&str]) {
    let version = concat!("atelier ", env!("CARGO_PKG_VERSION"), "\n");
    assert_ends(ended, 0, &[parts, &["Orca 자동화", PLUGIN]].concat());
    assert!(ended.stdout.starts_with(version), "{}", ended.stdout);
    assert_eq!(ended.stderr, "");
}

#[test]
fn the_state_is_told_and_nothing_is_changed() {
    let ade = registered();
    let ledger = ade.at(".atelier/state/intake.json");
    let mut known: Value = serde_json::from_slice(&fs::read(&ledger).unwrap()).unwrap();
    known["runs"]["done"]["end"] = json!(1_700_000_000);
    fs::write(&ledger, known.to_string()).unwrap();
    let own = || {
        let all = ade.0.snapshot().into_iter();
        let own = all.filter(|(path, _)| path.starts_with(ade.at(".atelier")));
        own.collect::<Vec<_>>()
    };
    let (files, automations) = (own(), ade.automations());
    let ended = ade.run(&mut status(&ade));
    let parts = [
        "atelier/intake: 켜짐 · 2023-11-14 22:13 확인 · 변화 없음",
        "atelier/health: 켜짐",
        "실행 1회",
        "건너뜀 1회",
        "24시간 넘게",
    ];
    assert_reports(&ended, &parts);
    assert!(own() == files && ade.automations() == automations);
}

#[test]
fn a_list_of_repos_that_was_emptied_is_told_while_intake_is_on() {
    let todo = "할 일: 새 이슈를 볼 저장소가 없습니다";
    let add = "atelier ade plugin install --orca --repo <owner/repo>";
    let empty_the_file = |ade: &Ade| {
        let config = fs::read(ade.at(".atelier/config.json")).unwrap();
        let mut config: Value = serde_json::from_slice(&config).unwrap();
        config["repos"] = json!([]);
        ade.0.configure(config);
    };
    let unset = |ade: &Ade| {
        let mut command = ade.atelier(&["config", "set", "repos", "--unset"]);
        assert_ends(&ade.run(&mut command), 0, &[]);
    };
    let ways: [&dyn Fn(&Ade); 2] = [&unset, &empty_the_file];
    for empty in ways {
        let ade = registered();
        let before = ade.run(&mut status(&ade));
        assert!(!before.stdout.contains(todo), "{}", before.stdout);
        empty(&ade);
        for _ in ["before the next check", "after it"] {
            let ended = ade.run(&mut status(&ade));
            assert_reports(&ended, &["atelier/intake: 켜짐", todo, add]);
            assert!(!ended.stdout.contains("할 일 없음"), "{}", ended.stdout);
            let check = ade.run(&mut ade.atelier(&["check", "run", "intake"]));
            assert_eq!(check.code, 3, "{}", check.stderr);
        }
    }
}

#[test]
fn a_check_of_a_newer_version_is_told_after_a_real_check() {
    let ade = registered();
    let config = fs::read(ade.at(".atelier/config.json")).unwrap();
    let mut config: Value = serde_json::from_slice(&config).unwrap();
    config["jobs"] = json!({"intake": {"checks": ["new", "new.discord"]}});
    ade.0.configure(config);
    let check = ade.run(&mut ade.atelier(&["check", "run", "intake"]));
    assert_eq!(check.code, 3, "{}", check.stderr);
    let parts = [
        "경고: 모르는 점검이라 건너뜁니다: \"new.discord\"",
        "atelier를 업데이트하세요",
        "아는 점검에는 변화 없음",
        "할 일: 이 버전이 모르는 점검을 건너뜁니다",
    ];
    assert_reports(&ade.run(&mut status(&ade)), &parts);
}

#[test]
fn a_computer_without_a_registration_is_left_alone() {
    let ade = Ade::new();
    assert_reports(&ade.run(&mut status(&ade)), &["등록하지 않았습니다"]);
    assert!(!ade.orca_was_called() && !ade.at(".atelier").exists());
}

#[test]
fn another_computer_is_ignored_and_told() {
    let ade = registered();
    for (name, value, told) in [
        ("ORCA_ENVIRONMENT", "far-secret", true),
        ("ORCA_PAIRING_CODE", "far-secret", true),
        ("ORCA_ENVIRONMENT", "local", false),
        ("ORCA_ENVIRONMENT", "", false),
    ] {
        let ended = ade.run(status(&ade).env(name, value));
        assert_reports(&ended, &["atelier/intake: 켜짐"]);
        assert_eq!(ended.stdout.contains(name), told, "{}", ended.stdout);
        assert!(!ended.stdout.contains("secret"));
        let env = fs::read_to_string(ade.at("bin/orca.env")).unwrap();
        assert!(!env.contains("ORCA_"), "{env}");
    }
}

#[test]
fn a_missing_orca_or_home_does_not_hide_the_rest() {
    let ade = registered();
    fs::write(ade.at("bin/orca.off"), "").unwrap();
    let off = ade.run(&mut status(&ade));
    assert_reports(
        &off,
        &["할 일: Orca가 실행 중이 아닙니다", "확인 · 변화 없음"],
    );
    fs::remove_file(ade.at("bin/orca.off")).unwrap();
    let mut config: Value =
        serde_json::from_slice(&fs::read(ade.at(".atelier/config.json")).unwrap()).unwrap();
    config["paths"]["orca"] = json!(ade.at("missing/orca"));
    ade.0.configure(config);
    assert_reports(
        &ade.run(&mut status(&ade)),
        &["paths.orca", "찾아본 곳", "확인 · 변화 없음"],
    );
    for home in ["", "relative"] {
        let ended = ade.run(status(&ade).env("HOME", home));
        assert_reports(&ended, &["HOME"]);
    }
}
