//! Replacing the old plugin, and going back to it.

mod plugins_support;

use atelier::git::core::guard_command::GuardCommand;
use atelier::git::types::{GuardTargetKind, HookScope};
use atelier::plugins::core::block;
use atelier::plugins::core::item::Item;
use atelier::shared::dialog::Mode;
use atelier::status::core::claude_cli::ListError;
use plugins_support::{
    assert_same, with, without, Act, Computer, Fault, Installed, Killed, Ran, OLD, OLD_PLUGIN,
    SKILLS_ONLY,
};
use serde_json::{json, Value};
use std::cell::Cell;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::rc::Rc;

const LINK: &str = ".claude/skills/atelier";
const CLAUDE_MD: &str = ".claude/CLAUDE.md";
const SETTINGS: &str = ".claude/settings.json";
const OLD_RULE: &str = ".claude/rules/atelier/plan-writing.md";
const OTHER_RULE: &str = ".claude/rules/atelier/spec-writing.md";
const OLD_BLOCK: &str = include_str!("fixtures/old-rules/CLAUDE.md");
const OLD_RULE_TEXT: &str = include_str!("fixtures/old-rules/plan-writing.md");
const AGENT_TEAMS: &str = "CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS";
const ONE_LINE: &str = "claude plugin install atelier --marketplace kys0213/kys-claude-plugin";

/// A computer with the old plugin and nothing else of it.
fn with_plugin_only() -> Computer {
    let computer = Computer::new();
    computer.claude.add(OLD);
    computer
}

fn guards() -> Value {
    let guard = |target, matcher: &str| {
        let command = GuardCommand::new(target, None).render(HookScope::User);
        json!({
            "matcher": matcher,
            "hooks": [{ "type": "command", "command": command, "onFailure": "block" }],
        })
    };
    json!({ "PreToolUse": [
        guard(GuardTargetKind::Write, "Write|Edit"),
        guard(GuardTargetKind::Commit, "Bash"),
    ] })
}

fn change_settings(computer: &Computer, change: impl FnOnce(&mut Value)) {
    let mut settings = computer.settings();
    change(&mut settings);
    computer.write(SETTINGS, &format!("{settings:#}"));
}

/// The old plugin with rules of an old version and the guard.
fn with_old() -> Computer {
    let computer = with_plugin_only();
    computer.write(CLAUDE_MD, &format!("# mine\n\n{OLD_BLOCK}\nmore\n"));
    let other = atelier::assets::content("rules/policies/spec-writing.md").unwrap();
    for rule in ["doc-dependency", "rules-writing", "spec-writing"] {
        let path = format!("rules/policies/{rule}.md");
        let text = atelier::assets::content(&path).unwrap();
        computer.write(&format!(".claude/rules/atelier/{rule}.md"), text);
    }
    assert_eq!(computer.read(OTHER_RULE), other);
    computer.write(OLD_RULE, OLD_RULE_TEXT);
    change_settings(&computer, |settings| {
        settings["model"] = json!("opus");
        settings["hooks"] = guards();
        settings["env"][AGENT_TEAMS] = json!("1");
    });
    computer
}

fn with_agent_teams_off() -> Computer {
    let computer = with_old();
    change_settings(&computer, |settings| {
        settings["pluginConfigs"][OLD_PLUGIN]["options"]["agent_teams"] = json!(false);
        settings.as_object_mut().unwrap().shift_remove("env");
    });
    computer
}

fn assert_code(ran: &Ran, code: i32) {
    assert_eq!(ran.code, Some(code), "{}", ran.text);
}

fn assert_told(ran: &Ran, told: &str) {
    assert!(ran.text.contains(told), "{told}: {}", ran.text);
}

/// The user can copy the line.
fn assert_command(ran: &Ran, command: &str) {
    let is_it = |line: &str| line.trim() == command;
    assert!(ran.text.lines().any(is_it), "{command}: {}", ran.text);
}

fn assert_refused(computer: &Computer, act: &Act, told: &str) {
    let before = computer.files();
    let ran = computer.run(act);
    assert_code(&ran, 1);
    assert_told(&ran, told);
    assert_same(&computer.files(), &before, told);
    assert!(computer.claude.calls.borrow().is_empty(), "{told}");
}

#[test]
fn the_skills_replace_the_old_plugin_and_keep_what_it_had() {
    let computer = with_old();
    let ran = computer.run(&SKILLS_ONLY);
    assert_code(&ran, 0);
    assert!(!computer.claude.has_old());
    for (item, status) in [
        ("skills", "OK"),
        ("style", "OK"),
        ("rules", "OK"),
        ("guard", "ENFORCED"),
        ("push-check", "OK"),
        ("agent-teams", "OK"),
        ("model-check", "OK"),
    ] {
        assert_eq!(computer.status_of(item), status, "{item}");
    }
    assert_eq!(computer.settings()["model"], "opus");
    let block = block::template();
    let claude_md = computer.read(CLAUDE_MD);
    assert_eq!(claude_md, format!("# mine\n\n{block}\n\nmore\n"));
    assert_eq!(computer.backups_of(OLD_RULE), [OLD_RULE_TEXT]);
    assert_eq!(computer.backups_of(SETTINGS).len(), 1);
    assert_told(&ran, ONE_LINE);
    assert_told(&ran, "다시 시작");

    computer.done(&SKILLS_ONLY);
    assert_eq!(computer.claude.calls.borrow().len(), 1);
}

#[test]
fn what_the_old_plugin_did_not_install_is_not_added() {
    let computer = with_plugin_only();
    computer.done(&SKILLS_ONLY);
    assert_eq!(computer.status_of("rules"), "NOT_INSTALLED");
    assert_eq!(computer.status_of("guard"), "NOT_INSTALLED");
    assert_eq!(computer.status_of("style"), "OK");
    assert!(!computer.has(CLAUDE_MD));
}

#[test]
fn a_part_of_the_rules_or_the_guard_is_not_completed() {
    let computer = with_old();
    let rules = computer.read(CLAUDE_MD).replace(OLD_BLOCK, "");
    computer.write(CLAUDE_MD, &rules);
    change_settings(&computer, |settings| {
        let guards = settings["hooks"]["PreToolUse"].as_array_mut().unwrap();
        guards.pop();
    });
    let ran = computer.run(&SKILLS_ONLY);
    assert_code(&ran, 1);
    assert_eq!(computer.status_of("skills"), "OK");
    assert_eq!(computer.status_of("rules"), "NOT_INSTALLED");
    assert_eq!(computer.status_of("guard"), "MODIFIED");
    assert_eq!(computer.read(CLAUDE_MD), rules);
    assert_eq!(computer.read(OLD_RULE), OLD_RULE_TEXT);
}

#[test]
fn the_choice_of_the_old_plugin_for_agent_teams_is_kept() {
    let computer = with_agent_teams_off();
    let ran = computer.run(&SKILLS_ONLY);
    assert_code(&ran, 0);
    assert_eq!(computer.status_of("agent-teams"), "NOT_INSTALLED");
    assert!(computer.settings().get("env").is_none());
    assert_command(&ran, &format!("{ONE_LINE} --config agent_teams=false"));

    let computer = with_plugin_only();
    computer.done(&SKILLS_ONLY);
    assert_eq!(computer.settings()["env"][AGENT_TEAMS], "1");
}

#[test]
fn items_can_be_added_and_left_out() {
    let computer = with_agent_teams_off();
    computer.done(&Act::Install {
        with: &[Item::AgentTeams],
        without: &[Item::Style, Item::Guard],
    });
    assert_eq!(computer.status_of("agent-teams"), "OK");
    assert_eq!(computer.status_of("style"), "NOT_INSTALLED");
    assert_eq!(computer.status_of("guard"), "NOT_INSTALLED");
    assert_eq!(computer.status_of("push-check"), "OK");
}

#[test]
fn what_the_user_changed_stays_theirs() {
    let computer = with_old();
    computer.write(OLD_RULE, "mine");
    change_settings(&computer, |settings| {
        let hook = &mut settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"];
        let command = hook.as_str().unwrap();
        *hook = json!(command.replace("guard write", "guard write --opaque-exec allow"));
    });
    let ran = computer.run(&SKILLS_ONLY);
    assert_code(&ran, 1);
    assert!(!computer.claude.has_old());
    assert_eq!(computer.read(OLD_RULE), "mine");
    assert_eq!(computer.status_of("skills"), "OK");
    assert_eq!(computer.status_of("rules"), "MODIFIED");
    assert_eq!(computer.status_of("guard"), "MODIFIED");
}

#[test]
fn a_computer_that_is_not_ready_is_left_alone() {
    type Break = fn(&mut Computer);
    let cases: [(&str, Break); 16] = [
        ("종료 코드 3", |computer| {
            computer.claude.fails = Some(ListError::Failed(Some(3)));
        }),
        ("꺼져", |computer| {
            computer.claude.installed.borrow_mut()[0].is_on = false;
        }),
        ("Hook load failed", |computer| {
            computer.claude.installed.borrow_mut()[0].error = Some("Hook load failed");
        }),
        ("atelier@other", |computer| {
            computer.claude.add(Installed {
                id: "atelier@other",
                ..OLD
            });
        }),
        ("atelier가 만들지 않은 것", |computer| {
            computer.write(&format!("{LINK}/SKILL.md"), "mine");
        }),
        ("로드하지 않습니다", |computer| {
            computer.claude.is_old = true;
        }),
        ("~/.local/bin/atelier", |computer| {
            computer.cli.0 = Err("파일이 없습니다".to_string());
        }),
        ("plugins/cache/kys-claude-plugin/atelier", |computer| {
            change_settings(computer, |settings| {
                let command = "bash ~/.claude/plugins/cache/kys-claude-plugin/atelier/0.1/x.sh";
                settings["hooks"]["Stop"] =
                    json!([{ "hooks": [{ "type": "command", "command": command }] }]);
            });
        }),
        ("두 번", |computer| {
            computer.write(SETTINGS, r#"{"a": 1, "a": 2}"#);
        }),
        ("JSON", |computer| {
            computer.write(SETTINGS, "// mine\n{}");
        }),
        ("atelier@skills-dir", |computer| {
            change_settings(computer, |settings| {
                settings["enabledPlugins"]["atelier@skills-dir"] = json!(false);
            });
        }),
        ("marketplace add kys0213/kys-claude-plugin", |computer| {
            computer.claude.has_no_marketplace = true;
        }),
        ("marketplace update kys-claude-plugin", |computer| {
            computer.claude.has_no_marketplace_folder = true;
        }),
        ("CLAUDE.md", |computer| make_read_only(computer, CLAUDE_MD)),
        ("plan-writing.md", |computer| {
            make_read_only(computer, OLD_RULE)
        }),
        ("rules/atelier", |computer| {
            make_read_only(computer, ".claude/rules/atelier");
        }),
    ];
    for (told, break_it) in cases {
        let mut computer = with_old();
        break_it(&mut computer);
        assert_refused(&computer, &SKILLS_ONLY, told);
        let rules = computer.path(".claude/rules/atelier");
        fs::set_permissions(rules, Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn a_rule_that_cannot_be_written_can_still_be_left_out() {
    let computer = Computer::new();
    computer.done(&with(&[Item::Rules]));
    make_read_only(&computer, OLD_RULE);
    computer.done(&without(&[Item::Rules]));
    assert!(!computer.has(OLD_RULE));
}

#[test]
fn a_rule_that_was_kept_before_is_only_removed() {
    let computer = with_old();
    make_read_only(&computer, OLD_RULE);
    assert_refused(&computer, &without(&[Item::Rules]), "plan-writing.md");

    let computer = with_old();
    computer.done(&SKILLS_ONLY);
    computer.claude.add(OLD);
    computer.claude.calls.borrow_mut().clear();
    let rules = ".claude/rules/atelier";
    make_read_only(&computer, rules);
    assert_refused(&computer, &without(&[Item::Rules]), rules);
    fs::set_permissions(computer.path(rules), Permissions::from_mode(0o755)).unwrap();

    make_read_only(&computer, OLD_RULE);
    computer.done(&without(&[Item::Rules]));
    assert!(!computer.has(OLD_RULE));
    assert_eq!(computer.backups_of(OLD_RULE), [OLD_RULE_TEXT]);

    computer.done(&Act::Restore);
    assert_eq!(computer.read(OLD_RULE), OLD_RULE_TEXT);
}

fn make_read_only(computer: &Computer, rel: &str) {
    let path = computer.path(rel);
    let mode = if path.is_dir() { 0o555 } else { 0o444 };
    fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}

#[test]
fn a_changed_folder_of_skills_is_not_loaded_in_place_of_the_old_plugin() {
    let computer = with_old();
    computer.done(&SKILLS_ONLY);
    computer.claude.add(OLD);
    computer.claude.calls.borrow_mut().clear();
    computer.write(&format!("{LINK}/skills/git/SKILL.md"), "mine");
    assert_refused(&computer, &SKILLS_ONLY, "파일을 고쳐서");

    let computer = with_old();
    let fault = Fault::UninstallEndsTheLists;
    computer.claude.fault.set(Some(fault));
    computer.run(&SKILLS_ONLY);
    computer.claude.recover();
    computer.claude.calls.borrow_mut().clear();
    computer.write(&format!("{LINK}/skills/git/SKILL.md"), "mine");
    assert_refused(&computer, &SKILLS_ONLY, "파일을 고쳐서");
}

#[test]
fn skills_that_are_there_already_have_to_load_too() {
    let mut computer = with_old();
    computer.done(&SKILLS_ONLY);
    computer.claude.add(OLD);
    computer.claude.calls.borrow_mut().clear();
    computer.claude.is_old = true;
    assert_refused(&computer, &SKILLS_ONLY, "로드하지 않습니다");
}

#[test]
fn a_dry_run_shows_every_check_and_writes_nothing() {
    let computer = with_old();
    let before = computer.files();
    for (mode, code) in [(Mode::Show, 0), (Mode::Unasked, 1)] {
        let ran = computer.run_in(mode, &SKILLS_ONLY, "");
        assert_code(&ran, code);
        for told in [OLD_PLUGIN, "0.68.3", "다시 설치할 수 있음", CLAUDE_MD] {
            assert_told(&ran, told.trim_start_matches(".claude/"));
        }
        assert_same(&computer.files(), &before, "");
    }
    assert!(computer.claude.calls.borrow().is_empty());
}

#[test]
fn a_link_that_claude_code_does_not_see_is_taken_back() {
    let mut computer = with_old();
    computer.claude.is_own_unseen = true;
    let ran = computer.run(&SKILLS_ONLY);
    assert_code(&ran, 1);
    assert!(!computer.has(LINK));
    assert!(computer.claude.calls.borrow().is_empty());
    assert!(!computer.read(".atelier/install.json").contains("agents"));
    assert_eq!(computer.read(OLD_RULE), OLD_RULE_TEXT);

    computer.claude.is_own_unseen = false;
    computer.done(&SKILLS_ONLY);
}

#[test]
fn the_list_decides_and_not_the_exit_code() {
    let computer = with_old();
    computer.claude.fault.set(Some(Fault::UninstallFails));
    computer.done(&SKILLS_ONLY);
    assert_eq!(computer.status_of("rules"), "OK");

    let computer = with_old();
    computer.claude.fault.set(Some(Fault::UninstallDoesNothing));
    let ran = computer.run(&SKILLS_ONLY);
    assert_code(&ran, 1);
    assert_eq!(computer.claude.calls.borrow().len(), 1);
    assert_eq!(computer.read(OLD_RULE), OLD_RULE_TEXT);
    assert_under_way(&computer);
    computer.claude.recover();
    computer.done(&SKILLS_ONLY);
}

fn assert_under_way(computer: &Computer) {
    let ran = computer.status();
    assert_code(&ran, 1);
    assert_told(&ran, "claude-code/skills=UNKNOWN (");
    assert_told(&ran, "atelier plugins install --agent claude-code");
    let before = computer.files();
    let ran = computer.run(&Act::Update);
    assert_code(&ran, 1);
    assert_told(&ran, "atelier plugins install --agent claude-code");
    assert_same(&computer.files(), &before, "");
}

#[test]
fn the_old_plugin_comes_back_when_neither_loads() {
    let computer = with_agent_teams_off();
    computer.claude.fault.set(Some(Fault::UninstallTurnsOwnOff));
    let ran = computer.run(&SKILLS_ONLY);
    assert_code(&ran, 1);
    assert!(computer.claude.has_old());
    assert_eq!(
        *computer.claude.calls.borrow(),
        [
            format!("uninstall {OLD_PLUGIN}"),
            format!("install {OLD_PLUGIN} --config agent_teams=false"),
        ]
    );
    assert_eq!(computer.read(OLD_RULE), OLD_RULE_TEXT);

    let computer = with_old();
    computer.claude.fault.set(Some(Fault::UninstallTurnsOwnOff));
    computer.claude.has_old();
    let ran = computer.run(&SKILLS_ONLY);
    assert_told(&ran, "다시 설치했습니다");
}

/// What was chosen and where the skills are, without the folders that nobody
/// loads.
fn installation(computer: &Computer) -> std::collections::BTreeMap<String, String> {
    let mut files = computer.files();
    let current = ".atelier/agents/claude-code/current";
    files.retain(|path, _| {
        let is_claude = path.starts_with(".claude/") && path != ".claude/skills/";
        is_claude || path == current || path == ".atelier/install.json"
    });
    files
}

fn with_an_earlier_choice() -> Computer {
    let computer = Computer::new();
    computer.done(&with(&[Item::Style, Item::AgentTeams]));
    computer.claude.add(OLD);
    computer
}

fn with_a_rest_of_an_earlier_one() -> Computer {
    let computer = with_an_earlier_choice();
    computer.done(&Act::Uninstall);
    computer
}

#[test]
fn an_earlier_installation_is_there_again_when_it_is_taken_back() {
    let more = with(&[Item::ModelCheck]);
    for prepared in [with_an_earlier_choice, with_a_rest_of_an_earlier_one] {
        let before = installation(&prepared());
        after_every_kill(prepared, &more, |computer, told| {
            if !computer.claude.has_old() {
                return;
            }
            let fault = Fault::UninstallTurnsOwnOff;
            computer.claude.fault.set(Some(fault));
            assert_code(&computer.run(&with(&[Item::PushCheck])), 1);
            computer.claude.recover();
            assert_same(&installation(computer), &before, told);
            let current = ".atelier/agents/claude-code/current";
            let manifest = format!("{current}/.claude-plugin/plugin.json");
            assert_eq!(computer.has(&manifest), computer.has(current), "{told}");
        });
    }
}

#[test]
fn it_goes_on_after_the_old_plugin_is_gone() {
    for fault in [Fault::UninstallEndsTheLists, Fault::UninstallBreaksClaudeMd] {
        let computer = with_agent_teams_off();
        let claude_md = computer.read(CLAUDE_MD);
        computer.claude.fault.set(Some(fault));
        let ran = computer.run(&SKILLS_ONLY);
        assert_code(&ran, 1);
        assert!(!computer.claude.has_old());
        assert_eq!(computer.read(OLD_RULE), OLD_RULE_TEXT);

        computer.claude.recover();
        computer.write(CLAUDE_MD, &claude_md);
        assert_under_way(&computer);
        let ran = computer.run(&SKILLS_ONLY);
        assert_code(&ran, 0);
        assert_eq!(computer.status_of("rules"), "OK");
        assert_eq!(computer.status_of("style"), "OK");
        assert_eq!(computer.status_of("agent-teams"), "NOT_INSTALLED");
        assert_eq!(computer.claude.calls.borrow().len(), 1);
        computer.done(&Act::Restore);
        let calls = computer.claude.calls.borrow();
        assert!(calls[1].ends_with("--config agent_teams=false"));
    }
}

/// Kills `act` after every number of writes. What `check` tells then has to
/// hold after `again`.
fn after_every_kill(prepared: fn() -> Computer, act: &Act, check: impl Fn(&Computer, &str)) {
    for writes in 0.. {
        let computer = prepared();
        let left = Rc::new(Cell::new(writes));
        let ran = computer.run_on(|disk| Box::new(Killed { disk, left }), Mode::Apply, act, "");
        check(&computer, &format!("after {writes} writes"));
        if !ran.text.contains("killed") {
            assert!(writes > 3, "{}", ran.text);
            return;
        }
    }
}

#[test]
fn a_migration_goes_on_after_any_write() {
    let whole = with_old();
    whole.done(&SKILLS_ONLY);
    after_every_kill(with_old, &SKILLS_ONLY, |computer, told| {
        let is_loaded = computer.claude.has_old() || computer.has(LINK);
        assert!(is_loaded, "{told}: nothing is loaded");
        let ran = computer.run(&SKILLS_ONLY);
        assert_eq!(ran.code, Some(0), "{told}: {}", ran.text);
        assert_same(&computer.files(), &whole.files(), told);
    });
}

#[test]
fn a_migration_that_stopped_can_be_taken_back() {
    let old = with_old().files();
    after_every_kill(with_old, &SKILLS_ONLY, |computer, told| {
        let is_recorded = computer.has(".atelier/install.json")
            && computer.read(".atelier/install.json").contains("moved");
        let ran = computer.run(&Act::Restore);
        if !is_recorded {
            assert_eq!(ran.code, Some(1), "{told}: {}", ran.text);
            return;
        }
        assert_eq!(ran.code, Some(0), "{told}: {}", ran.text);
        assert_restored(computer, &old, told);
    });
}

/// Everything in the folder of Claude Code is as it was.
fn assert_restored(
    computer: &Computer,
    old: &std::collections::BTreeMap<String, String>,
    told: &str,
) {
    let only_claude = |files: &std::collections::BTreeMap<String, String>| {
        let mut files = files.clone();
        files.retain(|path, _| {
            path.starts_with(".claude/") && path != SETTINGS && path != ".claude/skills/"
        });
        files
    };
    assert!(computer.claude.has_old(), "{told}");
    assert_same(&only_claude(&computer.files()), &only_claude(old), told);
    let old: Value = serde_json::from_str(&old[SETTINGS]).unwrap();
    for key in ["model", "hooks", "env", "enabledPlugins"] {
        assert_eq!(computer.settings()[key], old[key], "{told}: {key}");
    }
    assert!(!computer.read(".atelier/install.json").contains("agents"));
}

#[test]
fn going_back_restores_the_plugin_and_its_rules() {
    let computer = with_old();
    let old = computer.files();
    computer.done(&SKILLS_ONLY);
    let ran = computer.run(&Act::Restore);
    assert_code(&ran, 0);
    assert_told(&ran, "CLI를 지우지 마세요");
    assert_restored(&computer, &old, "");
    assert_eq!(
        computer.claude.calls.borrow()[1],
        format!("install {OLD_PLUGIN}")
    );
}

#[test]
fn going_back_goes_on_after_any_write() {
    fn migrated() -> Computer {
        let computer = with_old();
        computer.done(&SKILLS_ONLY);
        computer
    }
    let old = with_old().files();
    after_every_kill(migrated, &Act::Restore, |computer, told| {
        if computer.read(".atelier/install.json").contains("moved") {
            let before = computer.files();
            let ran = computer.run(&Act::Update);
            let rules = |files: &std::collections::BTreeMap<String, String>| {
                (files[CLAUDE_MD].clone(), files[OLD_RULE].clone())
            };
            assert_eq!(rules(&computer.files()), rules(&before), "{}", ran.text);
            let ran = computer.run(&Act::Restore);
            assert_eq!(ran.code, Some(0), "{told}: {}", ran.text);
        }
        assert_restored(computer, &old, told);
    });
}

#[test]
fn a_migration_after_a_stopped_restoration_can_be_taken_back() {
    fn migrated() -> Computer {
        let computer = with_old();
        computer.done(&SKILLS_ONLY);
        computer
    }
    fn without_rules() -> Computer {
        let computer = with_old();
        computer.done(&without(&[Item::Rules]));
        computer
    }
    let old = with_old().files();
    for prepared in [migrated, without_rules] {
        after_every_kill(prepared, &Act::Restore, |computer, told| {
            let ran = computer.run(&SKILLS_ONLY);
            assert_eq!(ran.code, Some(0), "{told}: {}", ran.text);
            computer.done(&Act::Restore);
            assert_restored(computer, &old, told);
        });
    }
}

#[test]
fn going_back_tells_whether_there_is_a_guard() {
    let computer = with_old();
    computer.done(&SKILLS_ONLY);
    let ran = computer.run(&Act::Restore);
    assert_told(&ran, "옛 플러그인과 guard가");
    assert!(!ran.text.contains("guard가 없습니다"), "{}", ran.text);

    let computer = with_old();
    computer.done(&without(&[Item::Guard]));
    let ran = computer.run(&Act::Restore);
    assert_code(&ran, 0);
    assert!(!ran.text.contains("옛 플러그인과 guard가"), "{}", ran.text);
    assert_told(&ran, "guard가 없습니다");
}

#[test]
fn what_the_user_removed_stays_away_after_a_stopped_restoration() {
    fn removed() -> Computer {
        let computer = with_old();
        computer.done(&SKILLS_ONLY);
        fs::remove_file(computer.path(OLD_RULE)).unwrap();
        computer.write(CLAUDE_MD, "# mine\n");
        computer
    }
    after_every_kill(removed, &Act::Restore, |computer, told| {
        computer.run(&Act::Restore);
        assert!(!computer.has(OLD_RULE), "{told}");
        assert_eq!(computer.read(CLAUDE_MD), "# mine\n", "{told}");
    });
}

#[test]
fn a_migration_after_a_stopped_uninstall_takes_over_the_same() {
    fn stopped() -> Computer {
        let computer = with_old();
        let fault = Fault::UninstallDoesNothing;
        computer.claude.fault.set(Some(fault));
        assert_code(&computer.run(&SKILLS_ONLY), 1);
        computer.claude.recover();
        computer
    }
    let whole = with_old();
    whole.done(&SKILLS_ONLY);
    after_every_kill(stopped, &Act::Uninstall, |computer, told| {
        computer.run(&SKILLS_ONLY);
        assert_eq!(computer.status().text, whole.status().text, "{told}");
    });
}

#[test]
fn rules_that_changed_can_still_be_restored_when_neither_loads() {
    let old = with_old().files();
    after_every_kill(with_old, &SKILLS_ONLY, |computer, told| {
        let is_moving =
            |computer: &Computer| computer.read(".atelier/install.json").contains("under_way");
        if computer.claude.has_old() || !is_moving(computer) {
            return;
        }
        computer.claude.is_own_off.set(true);
        assert_code(&computer.run(&SKILLS_ONLY), 1);
        assert!(computer.claude.has_old(), "{told}");
        computer.claude.recover();
        if computer.read(".atelier/install.json").contains("moved") {
            computer.done(&Act::Restore);
        }
        assert_restored(computer, &old, told);
    });
}

#[test]
fn going_back_removes_what_the_old_plugin_did_not_have() {
    let computer = with_agent_teams_off();
    fs::remove_file(computer.path(OTHER_RULE)).unwrap();
    let old = computer.files();
    computer.done(&with(&[Item::AgentTeams]));
    assert!(computer.has(OTHER_RULE));
    computer.done(&Act::Restore);
    assert_restored(&computer, &old, "");
}

#[test]
fn going_back_leaves_what_the_user_changed() {
    let computer = with_old();
    computer.done(&SKILLS_ONLY);
    computer.write(OLD_RULE, "mine");
    let ran = computer.run(&Act::Restore);
    assert_code(&ran, 0);
    assert_eq!(computer.read(OLD_RULE), "mine");
    assert_told(&ran, "고친 것이라 그대로");
}

#[test]
fn going_back_leaves_a_block_that_the_user_changed() {
    let computer = with_old();
    computer.done(&SKILLS_ONLY);
    let (begin, rest) = block::template().split_once('\n').unwrap();
    computer.write(CLAUDE_MD, &format!("{begin}\nmine\n{rest}\n"));
    let changed = computer.read(CLAUDE_MD);
    let ran = computer.run(&Act::Restore);
    assert_code(&ran, 0);
    assert_eq!(computer.read(CLAUDE_MD), changed);
    assert_told(&ran, "CLAUDE.md 은 고친 것이라 그대로");
}

#[test]
fn rules_that_were_left_out_come_back() {
    let old = with_old().files();
    let acts: [&[Act]; 2] = [
        &[without(&[Item::Rules])],
        &[SKILLS_ONLY, without(&[Item::Rules])],
    ];
    for acts in acts {
        let computer = with_old();
        acts.iter().for_each(|act| computer.done(act));
        assert!(!computer.has(OLD_RULE));
        computer.done(&Act::Restore);
        assert_restored(&computer, &old, "");
    }

    let computer = with_old();
    computer.done(&without(&[Item::Rules]));
    computer.write(CLAUDE_MD, "# another\n");
    computer.done(&Act::Restore);
    let claude_md = computer.read(CLAUDE_MD);
    assert_eq!(
        claude_md,
        format!("# another\n\n{}\n", OLD_BLOCK.trim_end())
    );
}

/// Deletes what was there before the migration and installs it again.
fn placed_again(computer: &Computer) {
    fs::remove_file(computer.path(OTHER_RULE)).unwrap();
    let claude_md = computer.read(CLAUDE_MD);
    let block = block::find(&claude_md).unwrap().unwrap().text;
    computer.write(CLAUDE_MD, &claude_md.replace(block, ""));
    computer.done(&SKILLS_ONLY);
    assert!(computer.has(OTHER_RULE));
    assert!(computer.read(CLAUDE_MD).contains(block::template()));
}

#[test]
fn rules_that_were_placed_again_are_not_taken_for_new_ones() {
    let changed_block = || {
        let (begin, rest) = block::template().split_once('\n').unwrap();
        format!("{begin}\nmine\n{rest}\n")
    };
    for (rule, claude_md) in [
        (None, None),
        (Some("mine"), Some(changed_block())),
        (None, Some(format!("{}\n", block::template()))),
    ] {
        let computer = with_old();
        let has_old_block = claude_md.is_none();
        rule.inspect(|rule| computer.write(OTHER_RULE, rule));
        claude_md.inspect(|text| computer.write(CLAUDE_MD, text));
        computer.done(&SKILLS_ONLY);
        placed_again(&computer);
        let rule = computer.read(OTHER_RULE);
        let ran = computer.run(&Act::Restore);
        assert_code(&ran, 0);
        assert_eq!(computer.read(OTHER_RULE), rule);
        let claude_md = computer.read(CLAUDE_MD);
        assert!(block::find(&claude_md).unwrap().is_some(), "{claude_md}");
        let left = match has_old_block {
            true => vec!["spec-writing.md"],
            false => vec!["spec-writing.md", "CLAUDE.md"],
        };
        for left in left {
            let is_told = |line: &str| line.contains(left) && line.contains("백업이 없어");
            assert!(ran.text.lines().any(is_told), "{left}: {}", ran.text);
        }
    }

    let computer = with_old();
    computer.done(&SKILLS_ONLY);
    let rule = computer.read(OTHER_RULE);
    placed_again(&computer);
    computer.done(&without(&[Item::Rules]));
    computer.done(&Act::Restore);
    assert_eq!(computer.read(OTHER_RULE), rule);
    let claude_md = computer.read(CLAUDE_MD);
    assert!(block::find(&claude_md).unwrap().is_some(), "{claude_md}");
}

#[test]
fn rules_placed_again_between_two_migrations_stay_too() {
    let computer = with_old();
    computer.done(&SKILLS_ONLY);
    computer.claude.add(OLD);
    computer.done(&SKILLS_ONLY);
    placed_again(&computer);
    computer.done(&Act::Restore);
    assert!(computer.has(OTHER_RULE));

    let computer = with_old();
    fs::remove_file(computer.path(OTHER_RULE)).unwrap();
    computer.done(&SKILLS_ONLY);
    computer.claude.add(OLD);
    computer.done(&SKILLS_ONLY);
    computer.done(&Act::Restore);
    assert!(!computer.has(OTHER_RULE));
}

#[test]
fn a_rule_that_comes_back_is_as_private_as_before() {
    let computer = with_old();
    let private = Permissions::from_mode(0o600);
    fs::set_permissions(computer.path(OLD_RULE), private).unwrap();
    computer.done(&without(&[Item::Rules]));
    computer.done(&Act::Restore);
    assert_eq!(computer.read(OLD_RULE), OLD_RULE_TEXT);
    let mode = |rel: &str| {
        let metadata = fs::metadata(computer.path(rel)).unwrap();
        metadata.permissions().mode() & 0o777
    };
    assert_eq!(mode(OLD_RULE), 0o600);
    assert_ne!(mode(OTHER_RULE), 0o600);
}

#[test]
fn an_option_that_is_not_applied_is_told() {
    let turn_off = format!("claude plugin install {OLD_PLUGIN} --config agent_teams=false");
    let computer = with_agent_teams_off();
    computer.done(&SKILLS_ONLY);
    let fault = Fault::InstallIgnoresOptions;
    computer.claude.fault.set(Some(fault));
    let ran = computer.run(&Act::Restore);
    assert_code(&ran, 1);
    assert!(computer.claude.has_old());
    assert!(!ran.text.contains("으로 되돌렸습니다"), "{}", ran.text);
    assert!(ran.text.contains(&turn_off), "{}", ran.text);
    assert_eq!(computer.read(OLD_RULE), OLD_RULE_TEXT);

    let computer = with_agent_teams_off();
    computer.claude.fault.set(Some(Fault::UninstallTurnsOwnOff));
    let ran = computer.run(&SKILLS_ONLY);
    assert!(!ran.text.contains(&turn_off), "{}", ran.text);
}

#[test]
fn a_restoration_that_stopped_is_told_how_to_finish() {
    let computer = with_old();
    computer.done(&SKILLS_ONLY);
    let backups = [CLAUDE_MD, OLD_RULE].map(|rel| {
        let folder = computer.path(rel);
        let folder = folder.parent().unwrap().to_path_buf();
        let names = fs::read_dir(folder).unwrap();
        let mut names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let start = format!("{}.bak-", rel.rsplit('/').next().unwrap());
        names.find(|name| name.starts_with(&start)).unwrap()
    });
    computer.claude.add(OLD);
    let restore = "atelier plugins uninstall --agent claude-code --restore-plugin";
    let ran = computer.status();
    assert_told(&ran, "claude-code/skills=SHADOWED");
    assert_told(&ran, restore);
    let ran = computer.run(&Act::Uninstall);
    assert_told(&ran, restore);
    for backup in backups {
        assert_told(&ran, &backup);
    }
}

#[test]
fn rules_that_the_user_removed_stay_away_and_are_told() {
    let computer = with_old();
    computer.done(&SKILLS_ONLY);
    fs::remove_file(computer.path(OLD_RULE)).unwrap();
    computer.write(CLAUDE_MD, "# mine\n");
    let ran = computer.run(&Act::Restore);
    assert_code(&ran, 0);
    assert!(!computer.has(OLD_RULE));
    assert_eq!(computer.read(CLAUDE_MD), "# mine\n");
    for gone in ["plan-writing.md", "CLAUDE.md"] {
        let is_told = |line: &str| line.contains(gone) && line.contains("직접 지운");
        assert!(ran.text.lines().any(is_told), "{gone}: {}", ran.text);
    }
}

#[test]
fn going_back_tells_a_rule_of_a_newer_version() {
    let computer = with_old();
    computer.done(&SKILLS_ONLY);
    let record = computer.read(".atelier/install.json");
    let mut record: Value = serde_json::from_str(&record).unwrap();
    record["agents"]["claude-code"]["written"]["rules"]["new.md"] = json!("digest");
    computer.write(".atelier/install.json", &record.to_string());
    computer.write(".claude/rules/atelier/new.md", "of a newer version");
    let ran = computer.run(&Act::Restore);
    assert_code(&ran, 1);
    assert_told(&ran, "new.md");
}

#[test]
fn going_back_without_a_backup_tells_what_is_not_restored() {
    let computer = with_old();
    computer.done(&SKILLS_ONLY);
    let current = computer.read(OLD_RULE);
    for entry in fs::read_dir(computer.path(".claude/rules/atelier")).unwrap() {
        let path = entry.unwrap().path();
        if path.to_str().unwrap().contains(".bak-") {
            fs::remove_file(path).unwrap();
        }
    }
    let ran = computer.run(&Act::Restore);
    assert_code(&ran, 1);
    assert_told(&ran, "백업");
    assert!(computer.claude.has_old());
    assert_eq!(computer.read(OLD_RULE), current);
}

#[test]
fn a_rule_that_an_update_changed_first_is_restored_too() {
    let computer = with_old();
    let was = computer.read(OTHER_RULE);
    computer.done(&SKILLS_ONLY);
    let digest = |text: &str| atelier::plugins::core::released::digest(text);
    let record = computer.read(".atelier/install.json");
    let record = record.replace(&digest(&was), &digest("another version"));
    computer.write(".atelier/install.json", &record);
    computer.write(OTHER_RULE, "another version");
    computer.done(&Act::Update);
    computer.done(&Act::Restore);
    assert_eq!(computer.read(OTHER_RULE), "another version");
}

#[test]
fn the_new_skills_stay_when_the_old_plugin_does_not_install() {
    let computer = with_old();
    computer.done(&SKILLS_ONLY);
    computer.claude.fault.set(Some(Fault::InstallDoesNothing));
    let before = computer.files();
    assert_code(&computer.run(&Act::Restore), 1);
    assert_same(&computer.files(), &before, "");
}

#[test]
fn the_new_skills_stay_when_the_old_plugin_does_not_load() {
    for (fault, told) in [
        (Fault::InstallDoesNotLoad, "Hook load failed"),
        (Fault::InstallFindsNoFolder, "Plugin directory not found"),
    ] {
        let computer = with_old();
        let old = computer.files();
        computer.done(&SKILLS_ONLY);
        computer.claude.fault.set(Some(fault));
        for _ in 0..2 {
            let ran = computer.run(&Act::Restore);
            assert_code(&ran, 1);
            assert_told(&ran, told);
            assert_eq!(computer.status_of("skills"), "OK");
        }
        computer.claude.recover();
        for plugin in computer.claude.installed.borrow_mut().iter_mut() {
            plugin.error = None;
        }
        computer.done(&Act::Restore);
        assert_restored(&computer, &old, told);
    }
}

#[test]
fn an_old_plugin_that_neither_loads_nor_goes_away_is_told() {
    let computer = with_old();
    computer.done(&SKILLS_ONLY);
    computer.claude.add(Installed {
        error: Some("Hook load failed"),
        ..OLD
    });
    let remove = format!("claude plugin uninstall {OLD_PLUGIN} --scope user");
    for ran in [computer.run(&Act::Restore), computer.status()] {
        assert_code(&ran, 1);
        assert_told(&ran, "Hook load failed");
        assert_told(&ran, &remove);
        assert!(!ran.text.contains("그대로 둡니다"), "{}", ran.text);
    }
    assert!(computer.claude.has_old());
}

#[test]
fn a_plugin_that_was_installed_is_not_told_as_unchanged() {
    let computer = with_old();
    let old = computer.files();
    computer.done(&SKILLS_ONLY);
    computer.claude.fault.set(Some(Fault::InstallEndsTheLists));
    let ran = computer.run(&Act::Restore);
    assert_code(&ran, 1);
    assert!(!ran.text.contains("바꾸지 않았습니다"), "{}", ran.text);
    assert_told(&ran, "--restore-plugin");
    assert!(computer.has(LINK));
    computer.claude.recover();
    computer.done(&Act::Restore);
    assert_restored(&computer, &old, "");
}

#[test]
fn another_version_than_before_is_told() {
    let computer = with_plugin_only();
    computer.claude.installed.borrow_mut()[0].version = "0.68.1";
    computer.done(&SKILLS_ONLY);
    let ran = computer.run(&Act::Restore);
    assert_told(&ran, "0.68.1");
    assert_told(&ran, "0.68.3");
}

#[test]
fn the_marketplace_is_added_when_it_is_gone() {
    let mut computer = with_old();
    computer.done(&SKILLS_ONLY);
    computer.claude.has_no_marketplace = true;
    computer.done(&Act::Restore);
    assert_eq!(
        computer.claude.calls.borrow()[1],
        ONE_LINE.trim_start_matches("claude plugin ")
    );
}

#[test]
fn without_a_migration_there_is_nothing_to_go_back_to() {
    let removed = with_old();
    removed.done(&SKILLS_ONLY);
    let ran = removed.run(&Act::Uninstall);
    assert_told(&ran, ONE_LINE);
    removed.claude.calls.borrow_mut().clear();
    assert_refused(&removed, &Act::Restore, ONE_LINE);

    let new = Computer::new();
    new.done(&SKILLS_ONLY);
    assert_refused(&new, &Act::Restore, ONE_LINE);
    let ran = new.run(&Act::Uninstall);
    assert!(!ran.text.contains(ONE_LINE), "{}", ran.text);
}

#[test]
fn an_uninstall_that_stopped_still_knows_the_old_plugin() {
    fn migrated() -> Computer {
        let computer = with_agent_teams_off();
        computer.done(&SKILLS_ONLY);
        computer
    }
    after_every_kill(migrated, &Act::Uninstall, |computer, told| {
        if computer.read(".atelier/install.json").contains("agents") {
            let ran = computer.run(&Act::Uninstall);
            assert_eq!(ran.code, Some(0), "{told}: {}", ran.text);
            assert_command(&ran, &format!("{ONE_LINE} --config agent_teams=false"));
        }
    });
    let old = with_agent_teams_off().files();
    after_every_kill(migrated, &Act::Uninstall, |computer, told| {
        if computer.read(".atelier/install.json").contains("agents") {
            let ran = computer.run(&Act::Restore);
            assert_eq!(ran.code, Some(0), "{told}: {}", ran.text);
            let claude = computer.claude.calls.borrow();
            assert!(claude[1].ends_with("--config agent_teams=false"), "{told}");
            assert_eq!(computer.read(CLAUDE_MD), old[CLAUDE_MD], "{told}");
            assert_eq!(computer.read(OLD_RULE), OLD_RULE_TEXT, "{told}");
        }
    });
}

#[test]
fn removing_it_while_the_old_plugin_is_still_there_leaves_that_alone() {
    let computer = with_old();
    computer.claude.fault.set(Some(Fault::UninstallDoesNothing));
    computer.run(&SKILLS_ONLY);
    computer.claude.recover();
    let old = with_old().files();
    let ran = computer.run(&Act::Uninstall);
    assert!(!ran.text.contains(ONE_LINE), "{}", ran.text);
    assert_restored(&computer, &old, "");
}

#[test]
fn a_plugin_that_was_installed_again_is_replaced_again() {
    let computer = with_old();
    computer.done(&without(&[Item::Style]));
    computer.claude.add(OLD);
    assert_eq!(computer.status_of("skills"), "SHADOWED");
    computer.done(&SKILLS_ONLY);
    assert!(!computer.claude.has_old());
    assert_eq!(computer.status_of("style"), "NOT_INSTALLED");
    assert_eq!(computer.status_of("guard"), "ENFORCED");
}

#[test]
fn going_back_ends_before_the_last_migration() {
    let computer = with_old();
    fs::remove_file(computer.path(OLD_RULE)).unwrap();
    computer.done(&SKILLS_ONLY);
    computer.claude.add(OLD);
    computer.write(OLD_RULE, OLD_RULE_TEXT);
    computer.done(&SKILLS_ONLY);
    computer.done(&Act::Restore);
    assert_eq!(computer.read(OLD_RULE), OLD_RULE_TEXT);
    // Nothing changed it between the migrations.
    assert!(computer.read(CLAUDE_MD).contains(OLD_BLOCK));
}

#[test]
fn a_plugin_of_a_repository_stays_and_is_told() {
    let computer = Computer::new();
    for scope in ["project", "local"] {
        computer.claude.add(Installed {
            scope,
            folder: Some("/work/it's here"),
            ..OLD
        });
    }
    computer.done(&SKILLS_ONLY);
    assert!(computer.claude.calls.borrow().is_empty());
    let ran = computer.status();
    assert_code(&ran, 0);
    for scope in ["project", "local"] {
        assert_told(
            &ran,
            &format!(
                r"(cd '/work/it'\''s here' && claude plugin uninstall {OLD_PLUGIN} --scope {scope})"
            ),
        );
    }
}

#[test]
fn only_what_is_not_inherited_is_asked() {
    let computer = with_old();
    let ran = computer.run_in(Mode::Ask, &SKILLS_ONLY, "y\n");
    assert_code(&ran, 0);
    assert!(!ran.text.contains("놓을까요"), "{}", ran.text);

    let computer = with_plugin_only();
    let ran = computer.run_in(Mode::Ask, &SKILLS_ONLY, "n\ny\ny\n");
    assert_code(&ran, 0);
    assert_eq!(ran.text.matches("놓을까요").count(), 2, "{}", ran.text);
    assert_eq!(computer.status_of("rules"), "NOT_INSTALLED");
    assert_eq!(computer.status_of("guard"), "ENFORCED");
}
