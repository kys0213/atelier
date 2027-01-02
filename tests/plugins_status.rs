mod plugins_support;

use atelier::plugins::core::item::Item;
use atelier::status::core::claude_cli::ListError;
use plugins_support::{assert_same, with, Act, Computer, EVERYTHING, OLD_PLUGIN, SKILLS_ONLY};
use serde_json::json;
use std::fs;
use std::time::Duration;

const SETTINGS: &str = ".claude/settings.json";

#[test]
fn each_item_has_a_line() {
    let computer = Computer::new();
    let told = computer.status();
    assert_eq!(told.code, Some(0));
    let lines: Vec<&str> = told.text.lines().collect();
    assert_eq!(
        lines,
        [
            "claude-code/skills=NOT_INSTALLED",
            "claude-code/style=NOT_INSTALLED",
            "claude-code/rules=NOT_INSTALLED",
            "claude-code/guard=NOT_INSTALLED",
            "claude-code/push-check=NOT_INSTALLED",
            "claude-code/agent-teams=NOT_INSTALLED",
            "claude-code/model-check=NOT_INSTALLED",
        ]
    );
    computer.done(&SKILLS_ONLY);
    let skills = format!("claude-code/skills=OK ({})\n", env!("CARGO_PKG_VERSION"));
    assert!(computer.status().text.starts_with(&skills));
}

#[test]
fn it_changes_nothing() {
    let computer = Computer::new();
    let before = computer.files();
    computer.status();
    assert_same(&computer.files(), &before, "");
}

#[test]
fn a_guard_that_does_not_run_is_not_enforced() {
    let mut computer = Computer::new();
    computer.done(&with(&[Item::Guard, Item::PushCheck]));
    let usual = computer.read(SETTINGS);
    assert_eq!(computer.status_of("guard"), "ENFORCED");

    computer.write(
        SETTINGS,
        &usual.replacen('{', "{\"disableAllHooks\": true,", 1),
    );
    for item in ["guard", "push-check"] {
        assert_eq!(computer.status_of(item), "DISABLED", "{item}");
    }
    assert_eq!(computer.status().code, Some(1));

    let wrong = usual.replacen(
        "\"type\": \"command\"",
        "\"type\": \"command\", \"timeout\": 0",
        1,
    );
    computer.write(SETTINGS, &wrong);
    assert_ne!(computer.status_of("guard"), "ENFORCED");
    assert_eq!(computer.status_of("push-check"), "DISABLED");

    computer.write(SETTINGS, &usual.replacen("Write|Edit", "Write", 1));
    assert_eq!(computer.status_of("guard"), "MODIFIED");
    computer.write(SETTINGS, "{ // broken");
    assert_eq!(computer.status_of("guard"), "UNKNOWN");
    fs::remove_file(computer.path(SETTINGS)).unwrap();
    assert_eq!(computer.status_of("guard"), "MISSING");

    computer.write(SETTINGS, &usual);
    computer.cli.0 = Err("파일이 없습니다".to_string());
    assert_eq!(computer.status_of("guard"), "UNKNOWN");
}

#[test]
fn other_empty_lists_of_hooks_do_not_matter() {
    let computer = Computer::new();
    computer.write(SETTINGS, r#"{"hooks": {"Stop": []}}"#);
    computer.done(&with(&[Item::Guard]));
    assert_eq!(computer.status_of("guard"), "ENFORCED");
    let before = computer.read(SETTINGS);
    computer.done(&Act::Update);
    assert_eq!(computer.read(SETTINGS), before);
    computer.done(&Act::Uninstall);
    assert_eq!(
        computer.settings(),
        serde_json::json!({"hooks": {"Stop": []}})
    );
}

#[test]
fn a_guard_that_was_not_chosen_is_told_too() {
    let computer = Computer::new();
    computer.done(&with(&[Item::Guard]));
    fs::remove_dir_all(computer.path(".atelier")).unwrap();
    assert_eq!(computer.status_of("guard"), "ENFORCED");
}

#[test]
fn skills_that_claude_code_does_not_load_are_told() {
    let mut computer = Computer::new();
    computer.done(&EVERYTHING);
    computer.claude.is_own_off = true;
    assert_eq!(computer.status_of("skills"), "DISABLED");
    assert_eq!(computer.status_of("style"), "DISABLED");
    assert_eq!(computer.status().code, Some(0));

    computer.claude.installed = vec![OLD_PLUGIN];
    assert_eq!(computer.status_of("skills"), "SHADOWED");
    assert_eq!(computer.status().code, Some(1));

    computer.claude.fails = Some(ListError::TimedOut(Duration::from_secs(5)));
    assert_eq!(computer.status_of("skills"), "UNKNOWN");
}

#[test]
fn skills_that_claude_code_loads_with_errors_are_told() {
    let mut computer = Computer::new();
    computer.done(&EVERYTHING);
    let told = "Hook load failed";
    for errors in [
        json!([told, "Path not found"]),
        json!([{ "message": told }]),
        json!(told),
        json!({ "hooks": told }),
    ] {
        computer.claude.own_errors = errors;
        let ran = computer.status();
        assert_eq!(ran.code, Some(1));
        assert!(ran.text.contains(told), "{}", ran.text);
        for item in ["skills", "style", "push-check"] {
            assert_eq!(computer.status_of(item), "UNKNOWN", "{item}");
        }
    }
    computer.claude.own_errors = json!([]);
    assert_eq!(computer.status_of("skills"), "OK");
}

#[test]
fn what_it_cannot_know_about_the_guard_is_told() {
    let computer = Computer::new();
    computer.done(&with(&[Item::Guard]));
    let told = computer.status().text;
    let line = told.lines().find(|line| line.contains("guard=ENFORCED"));
    for limit in ["저장소 설정", "관리 설정", "실행 인자", "다른 값이 틀려"] {
        assert!(line.unwrap().contains(limit), "{limit}: {told}");
    }
}

#[test]
fn a_guard_of_an_earlier_form_is_told_and_brought_up_to_date() {
    let computer = Computer::new();
    let guard = |matcher: &str, target: &str| {
        let command = format!("atelier git guard {target}");
        json!({ "matcher": matcher, "hooks": [{ "type": "command", "command": command }] })
    };
    let guards = [guard("Write|Edit", "write"), guard("Bash", "commit")];
    let settings = json!({ "hooks": { "PreToolUse": guards } });
    computer.write(SETTINGS, &settings.to_string());
    assert_eq!(computer.status_of("guard"), "OUTDATED");
    computer.done(&SKILLS_ONLY);
    assert_eq!(computer.status_of("guard"), "ENFORCED");
}

#[test]
fn control_characters_stay_on_their_line() {
    let mut computer = Computer::new();
    computer.done(&SKILLS_ONLY);
    computer.cli.0 = Err("one\ntwo".to_string());
    computer.done(&Act::Update);
    computer.write(SETTINGS, "");
    assert_eq!(computer.status().text.lines().count(), 7);
}
