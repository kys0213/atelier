//! `ade plugin uninstall` as the binary, with a fake `orca` and a fake `gh`.

mod ade_binary;
mod ade_support;
mod check_home;
mod fake_command;
mod orca_inside;

use ade_binary::{assert_ends, in_terminal, Ade};
use atelier::shared::store::{AtelierHome, LOCK_WAIT};
use check_home::{Outcome, APP};
use serde_json::{json, Value};
use std::fs;

const UNINSTALL: [&str; 3] = ["plugin", "uninstall", "--orca"];

fn uninstall(ade: &Ade, args: &[&str]) -> Outcome {
    ade.run(&mut ade.command(&[&UNINSTALL, args].concat()))
}

/// A home in which both automations are registered.
fn registered() -> Ade {
    let ade = Ade::new();
    let install = ["plugin", "install", "--orca", "--repo", APP, "--yes"];
    assert_ends(&ade.run(&mut ade.command(&install)), 0, &[]);
    assert_eq!(ade.automations().len(), 2);
    fs::remove_file(ade.at("bin/orca.args")).unwrap();
    ade
}

fn record(ade: &Ade) -> Value {
    serde_json::from_slice(&fs::read(ade.at(".atelier/install.json")).unwrap()).unwrap()
}

#[test]
fn answer_as_orca() {
    ade_binary::answer();
}

#[test]
fn both_automations_are_removed_and_can_be_registered_again() {
    let ade = registered();
    let config = fs::read(ade.at(".atelier/config.json")).unwrap();
    let ledger = fs::read(ade.at(".atelier/state/intake.json")).unwrap();
    let mut command = ade.command(&[&UNINSTALL[..], &["--yes"]].concat());
    let ended = ade.run(command.env("ORCA_PANE", "x"));
    let parts = ["지운 자동화: atelier/intake", "지운 자동화: atelier/health"];
    assert_ends(&ended, 0, &parts);
    assert_eq!(ended.stderr, "");
    assert_eq!(ade.automations(), [Value::Null; 0]);
    assert_eq!(record(&ade)["jobs"], json!({}));
    assert_eq!(fs::read(ade.at(".atelier/config.json")).unwrap(), config);
    assert_eq!(
        fs::read(ade.at(".atelier/state/intake.json")).unwrap(),
        ledger
    );
    let env = fs::read_to_string(ade.at("bin/orca.env")).unwrap();
    assert!(!env.contains("ORCA_"), "{env}");

    let install = ade.command(&["plugin", "install", "--orca", "--yes"]);
    assert_ends(&ade.run(&mut { install }), 0, &["atelier/intake: 켜짐"]);
}

#[test]
fn an_automation_that_the_user_changed_is_only_turned_off() {
    let ade = registered();
    let mut automations = json!(ade.automations());
    automations[1]["name"] = json!("my health");
    fs::write(ade.at("bin/orca.stored"), automations.to_string()).unwrap();
    let ended = uninstall(&ade, &["--yes"]);
    let parts = [
        "지운 자동화: atelier/intake",
        "끄기만 한 자동화: my health",
        "이름",
    ];
    assert_ends(&ended, 0, &parts);
    let left = ade.automations();
    assert_eq!(left.len(), 1);
    assert_eq!(
        (&left[0]["name"], &left[0]["enabled"]),
        (&json!("my health"), &json!(false))
    );
}

#[test]
fn a_run_that_only_shows_the_plan_leaves_no_trace() {
    let ade = registered();
    let (before, automations) = (ade.0.snapshot(), ade.automations());
    for (args, code) in [
        (&[][..], 1),
        (&["--dry-run"], 0),
        (&["--dry-run", "--yes"], 0),
    ] {
        let shown = uninstall(&ade, args);
        let parts = ["지움", "아무것도 바꾸지 않았습니다", "`--yes`"];
        assert_ends(&shown, code, &parts);
        assert_eq!(
            (&ade.0.snapshot(), &ade.automations()),
            (&before, &automations)
        );
    }
    let empty = Ade::new();
    assert_ends(
        &uninstall(&empty, &["--dry-run"]),
        0,
        &["바꾸지 않았습니다"],
    );
    assert_ends(&uninstall(&empty, &[]), 0, &["바꿀 것이 없습니다"]);
    assert!(!empty.at(".atelier").exists());
}

#[test]
fn a_dry_run_that_shows_a_plan_ends_with_0_also_for_a_broken_record() {
    let ade = registered();
    fs::write(ade.at(".atelier/install.json"), "{").unwrap();
    for (args, code) in [(&["--dry-run"][..], 0), (&[], 1), (&["--yes"], 1)] {
        assert_ends(&uninstall(&ade, args), code, &["install.json"]);
    }
}

#[test]
fn a_missing_or_wrong_argument_ends_with_2() {
    let ade = registered();
    let usage = |args: &[&str], told: &str| {
        assert_ends(&ade.run(&mut ade.command(args)), 2, &[told]);
    };
    usage(&["plugin", "uninstall"], "--orca");
    usage(&["plugin", "uninstall", "--yes"], "--orca");
    usage(&["plugin", "uninstall", "--orca", "--bot", "x"], "'--bot'");
    usage(
        &["plugin", "uninstall", "--orca", "--repo", APP],
        "'--repo'",
    );
    assert!(!ade.orca_was_called());
}

#[test]
fn variables_that_point_at_another_computer_stop_the_uninstall() {
    let ade = registered();
    for (name, value) in [
        ("ORCA_ENVIRONMENT", "far-secret"),
        ("ORCA_PAIRING_CODE", "far-secret"),
        ("ORCA_PAIRING_CODE", "local"),
    ] {
        for mode in ["--dry-run", "--yes"] {
            let mut command = ade.command(&[&UNINSTALL[..], &[mode]].concat());
            let ended = ade.run(command.env(name, value));
            let again = "env -u ORCA_ENVIRONMENT -u ORCA_PAIRING_CODE \
                         atelier ade plugin uninstall --orca";
            assert_ends(&ended, 2, &[name, again]);
            assert!(!(ended.stdout + &ended.stderr).contains("secret"));
        }
    }
    assert!(!ade.orca_was_called());
    assert_eq!(ade.automations().len(), 2);
    for (name, value) in [
        ("ORCA_ENVIRONMENT", ""),
        ("ORCA_ENVIRONMENT", "local"),
        ("ORCA_PAIRING_CODE", ""),
    ] {
        let mut command = ade.command(&[&UNINSTALL[..], &["--dry-run"]].concat());
        assert_ends(&ade.run(command.env(name, value)), 0, &["지움"]);
    }
}

#[test]
fn an_uninstall_waits_for_an_install() {
    let ade = registered();
    let home = AtelierHome::new(Some(ade.at("").into())).unwrap();
    let lock = home.lock("ade-install", LOCK_WAIT).unwrap();
    let busy = uninstall(&ade, &["--yes"]);
    assert_ends(&busy, 1, &[]);
    assert!(
        busy.stderr.starts_with("오류[lock_busy]: "),
        "{}",
        busy.stderr
    );
    assert!(!ade.orca_was_called());
    drop(lock);
    assert_ends(&uninstall(&ade, &["--yes"]), 0, &["지운 자동화"]);
}

#[test]
fn an_uninstall_needs_neither_gh_nor_the_installed_program() {
    let ade = registered();
    fs::remove_file(ade.at(".local/bin/atelier")).unwrap();
    fs::remove_file(ade.at("bin/gh")).unwrap();
    assert_ends(&uninstall(&ade, &["--yes"]), 0, &["지운 자동화"]);
}

#[test]
fn an_orca_that_is_missing_is_told_with_the_places() {
    let ade = registered();
    let mut config: Value =
        serde_json::from_slice(&fs::read(ade.at(".atelier/config.json")).unwrap()).unwrap();
    config["paths"]["orca"] = json!(ade.at("missing/orca"));
    ade.0.configure(config);
    let before = record(&ade);
    let ended = uninstall(&ade, &["--yes"]);
    let looked = "찾아본 곳: 설정의 paths.orca. 정하지 않았으면 PATH와 /Applications/Orca.app/";
    assert_ends(&ended, 1, &["할 일:", looked, "바꾸지 않았습니다"]);
    let shown = format!("{}{}", ended.stdout, ended.stderr);
    assert!(!shown.contains(ade.at("").to_str().unwrap()), "{shown}");
    assert!(!ade.orca_was_called());
    assert_eq!((record(&ade), ade.automations().len()), (before, 2));
}

#[test]
fn a_report_that_nobody_reads_is_not_a_success() {
    let ade = registered();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let mut command = ade.command(&[&UNINSTALL[..], &["--dry-run"]].concat());
    assert_eq!(command.stdout(writer).status().unwrap().code(), Some(1));
}

#[test]
fn a_terminal_is_asked_before_anything_changes() {
    for (answer, code, left) in [("n\n", 1, 2), ("\u{4}", 1, 2), ("y\n", 0, 0)] {
        let ade = registered();
        let (ended, shown) = in_terminal(ade.command(&UNINSTALL), answer);
        assert_eq!(ended, Some(code), "{shown}");
        assert!(shown.contains("계속할까요? [y/N]"), "{shown}");
        assert_eq!(ade.automations().len(), left);
    }
}

#[test]
fn a_changed_value_that_atelier_does_not_know_keeps_the_automation() {
    let ade = registered();
    let mut stored = json!(ade.automations());
    stored[0]["timezone"] = json!("UTC");
    fs::write(ade.at("bin/orca.stored"), stored.to_string()).unwrap();
    let ended = uninstall(&ade, &["--yes"]);
    let parts = ["직접 고친 값: 그 밖의 설정", "지운 자동화: atelier/health"];
    assert_ends(&ended, 0, &parts);
    let left = ade.automations();
    assert_eq!((left.len(), &left[0]["enabled"]), (1, &json!(false)));
}

#[test]
fn what_only_orca_changed_does_not_keep_an_automation() {
    let ade = Ade::new();
    fs::write(ade.at("bin/orca.tidies"), "").unwrap();
    let install = ["plugin", "install", "--orca", "--repo", APP, "--yes"];
    let ended = ade.run(&mut ade.command(&install));
    let parts = ["atelier/intake: 켜짐", "atelier/health: 켜짐"];
    assert_ends(&ended, 0, &parts);
    let again = ade.run(&mut ade.command(&install));
    assert_ends(&again, 0, &["바꿀 것이 없습니다"]);
    let rrule = &ade.automations()[0]["rrule"];
    assert_eq!(rrule, "RRULE:FREQ=HOURLY;INTERVAL=1");

    fs::write(ade.at("bin/orca.agent"), "codex").unwrap();
    let ended = uninstall(&ade, &["--yes"]);
    let parts = ["지운 자동화: atelier/intake", "지운 자동화: atelier/health"];
    assert_ends(&ended, 0, &parts);
    assert_eq!(ade.automations(), [Value::Null; 0]);
}

#[test]
fn the_help_tells_which_profile_to_use() {
    let help = Ade::new()
        .command(&["plugin", "uninstall", "--help"])
        .output();
    let help = String::from_utf8(help.unwrap().stdout).unwrap();
    assert!(help.contains("Orca profile"), "{help}");
}
