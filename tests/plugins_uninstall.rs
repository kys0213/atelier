mod plugins_support;

use atelier::plugins::core::item::Item;
use atelier::shared::dialog::Mode;
use atelier::status::core::claude_cli::ListError;
use plugins_support::{assert_same, with, Act, Computer, EVERYTHING, OLD_PLUGIN, SKILLS_ONLY};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt as _;

const LINK: &str = ".claude/skills/atelier";
const RULE: &str = ".claude/rules/atelier/spec-writing.md";

#[test]
fn nothing_of_atelier_is_left() {
    let computer = Computer::new();
    computer.write(".claude/settings.json", "{\n  \"a\": 1\n}\n");
    computer.write(".claude/CLAUDE.md", "# mine\n");
    computer.write(".claude/skills/mine/SKILL.md", "mine");
    let before = computer.files();
    computer.done(&EVERYTHING);
    let ran = computer.run(&Act::Uninstall);
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert!(ran.text.contains("CLI를 지워도 됩니다"), "{}", ran.text);

    let mut after = computer.files();
    after.retain(|path, _| !path.starts_with(".atelier"));
    after.remove(".claude/rules/");
    assert_same(&after, &before, "");
    assert!(!computer.has(".atelier/agents"));
    assert!(!computer
        .read(".atelier/install.json")
        .contains("claude-code"));
    assert_eq!(computer.status().code, Some(0));
}

#[test]
fn what_the_user_changed_stays_and_is_told() {
    let computer = Computer::new();
    computer.done(&EVERYTHING);
    let claude_md = computer
        .read(".claude/CLAUDE.md")
        .replacen("\n#", "\nmine\n#", 1);
    computer.write(".claude/CLAUDE.md", &claude_md);
    let rule = ".claude/rules/atelier/plan-writing.md";
    computer.write(rule, "mine");
    let skill = format!("{LINK}/skills/git/SKILL.md");
    computer.write(&skill, "mine");
    let folder = fs::canonicalize(computer.path(LINK)).unwrap();

    let ran = computer.run(&Act::Uninstall);
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert_eq!(computer.read(".claude/CLAUDE.md"), claude_md);
    assert_eq!(computer.read(rule), "mine");
    assert!(!computer.has(".claude/rules/atelier/spec-writing.md"));
    assert!(!computer.has(LINK));
    let name = folder.file_name().unwrap().to_str().unwrap();
    for left in ["CLAUDE.md", "plan-writing.md", name] {
        assert!(ran.text.contains(left), "{left}: {}", ran.text);
    }
    let kept = fs::read_to_string(folder.join("skills/git/SKILL.md"));
    assert_eq!(kept.unwrap(), "mine");
}

#[test]
fn a_hook_that_starts_the_cli_is_left_for_the_user() {
    let computer = Computer::new();
    computer.done(&with(&[Item::Guard]));
    let text = computer.read(".claude/settings.json");
    let changed = text.replace("git guard write", "git guard write --opaque-exec allow");
    computer.write(".claude/settings.json", &changed);
    let ran = computer.run(&Act::Uninstall);
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    assert!(ran.text.contains("CLI를 지우기 전에"), "{}", ran.text);
    let left = computer.read(".claude/settings.json");
    assert!(left.contains("guard write") && !left.contains("guard commit"));

    let computer = Computer::new();
    let own = r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "\"$HOME\"/.local/bin/atelier session push-check"}]}]}}"#;
    computer.write(".claude/settings.json", own);
    computer.done(&SKILLS_ONLY);
    let ran = computer.run(&Act::Uninstall);
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    assert!(ran.text.contains("hooks.Stop"), "{}", ran.text);
}

#[test]
fn only_hooks_that_start_the_cli_are_left_for_the_user() {
    for (command, args, code) in [
        ("atelier git guard write", "", 1),
        ("\\\"$HOME\\\"/.local/bin/atelier session push-check", "", 1),
        ("x=`atelier session push-check`", "", 1),
        (
            "/home/me/.local/bin/atelier",
            r#", "args": ["git", "guard", "commit"]"#,
            1,
        ),
        ("cat", r#", "args": ["/home/me/atelier", "notes"]"#, 1),
        ("cd ~/atelier && make", "", 0),
        ("echo atelier", "", 0),
    ] {
        let computer = Computer::new();
        let settings = format!(
            r#"{{"hooks": {{"Stop": [{{"hooks": [{{"type": "command", "command": "{command}"{args}}}]}}]}}}}"#
        );
        computer.write(".claude/settings.json", &settings);
        let ran = computer.run(&Act::Uninstall);
        assert_eq!(ran.code, Some(code), "{command}: {}", ran.text);
    }
}

#[test]
fn it_works_without_a_record() {
    for left in [".atelier/install.json", ".atelier"] {
        let computer = Computer::new();
        computer.done(&with(&[Item::Rules, Item::Guard]));
        let path = computer.path(left);
        match path.is_dir() {
            true => fs::remove_dir_all(path).unwrap(),
            false => fs::remove_file(path).unwrap(),
        }
        let ran = computer.run(&Act::Uninstall);
        assert_eq!(ran.code, Some(0), "{}", ran.text);
        assert!(!computer.has(LINK), "{left}");
        assert!(!computer.has(".claude/rules/atelier"));
        assert!(!computer.read(".claude/settings.json").contains("atelier"));
        assert_eq!(computer.read(".claude/CLAUDE.md"), "");
    }
}

#[test]
fn it_works_without_claude_and_the_cli() {
    let mut computer = Computer::new();
    computer.done(&EVERYTHING);
    computer.claude.fails = Some(atelier::status::core::claude_cli::ListError::ClaudeNotFound);
    computer.cli.0 = Err("파일이 없습니다".to_string());
    let ran = computer.run(&Act::Uninstall);
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert!(!computer.has(LINK));
}

#[test]
fn the_rules_and_the_guard_of_the_old_plugin_stay() {
    let mut computer = Computer::new();
    computer.done(&EVERYTHING);
    computer.claude.installed = vec![OLD_PLUGIN];
    let ran = computer.run(&Act::Uninstall);
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    assert!(!computer.has(LINK));
    for left in ["CLAUDE.md", "rules/atelier/spec-writing.md"] {
        assert!(computer.has(&format!(".claude/{left}")), "{left}");
    }
    assert!(computer
        .read(".claude/settings.json")
        .contains("guard write"));
}

const AGENT_TEAMS: &str = "CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS";

#[test]
fn an_agent_team_setting_left_for_the_old_plugin_is_still_atelier_s() {
    let mut computer = Computer::new();
    computer.done(&with(&[Item::AgentTeams]));
    computer.claude.installed = vec![OLD_PLUGIN];
    for _ in 0..2 {
        computer.done(&Act::Uninstall);
        assert!(computer.read(".claude/settings.json").contains(AGENT_TEAMS));
    }
    // Nothing is installed.
    let before = computer.files();
    assert_eq!(computer.status_of("skills"), "NOT_INSTALLED");
    assert_eq!(computer.status().code, Some(0));
    computer.done(&Act::Update);
    assert_same(&computer.files(), &before, "");

    computer.claude.installed.clear();
    computer.done(&Act::Uninstall);
    assert_eq!(computer.read(".claude/settings.json"), "{}\n");
    let record = computer.read(".atelier/install.json");
    assert!(!record.contains("claude-code"), "{record}");
}

#[test]
fn what_was_left_can_be_installed_again() {
    let mut computer = Computer::new();
    computer.done(&EVERYTHING);
    computer.claude.installed = vec![OLD_PLUGIN];
    computer.run(&Act::Uninstall);
    computer.claude.installed.clear();
    let ran = computer.run_in(Mode::Ask, &SKILLS_ONLY, "n\nn\nn\nn\ny\n");
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert_eq!(computer.status_of("skills"), "OK");
    assert_eq!(computer.status_of("rules"), "OK");
    assert_eq!(computer.status_of("style"), "NOT_INSTALLED");
    computer.done(&Act::Uninstall);
    assert!(!computer.has(LINK));
}

#[test]
fn a_part_of_what_was_left_stays() {
    let mut computer = Computer::new();
    computer.done(&EVERYTHING);
    computer.claude.installed = vec![OLD_PLUGIN];
    computer.run(&Act::Uninstall);
    let record: Value = serde_json::from_str(&computer.read(".atelier/install.json")).unwrap();
    let written = &record["agents"]["claude-code"]["written"];
    assert_eq!(*written, json!({ "agent_teams": true }));

    computer.claude.installed.clear();
    fs::remove_file(computer.path(RULE)).unwrap();
    let mut settings = computer.settings();
    let guards = settings["hooks"]["PreToolUse"].as_array_mut().unwrap();
    guards.pop();
    computer.write(".claude/settings.json", &settings.to_string());
    let before = computer.files();
    computer.run(&SKILLS_ONLY);
    let after = computer.files();
    for (path, content) in &before {
        let is_rule = path.starts_with(".claude/rules") || path.ends_with("CLAUDE.md");
        assert!(!is_rule || after.get(path) == Some(content), "{path}");
    }
    assert_eq!(computer.settings()["hooks"], settings["hooks"]);
}

#[test]
fn another_settings_folder_waits_for_the_rest_of_the_removal() {
    let mut computer = Computer::new();
    computer.done(&with(&[Item::AgentTeams]));
    computer.claude.installed = vec![OLD_PLUGIN];
    computer.done(&Act::Uninstall);
    computer.claude.installed.clear();
    computer.use_config_dir("work");
    let ran = computer.run(&SKILLS_ONLY);
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    let way_out = "atelier plugins uninstall --agent claude-code";
    assert!(ran.text.contains(way_out), "{}", ran.text);

    computer.use_config_dir(".claude");
    computer.done(&Act::Uninstall);
    computer.use_config_dir("work");
    computer.done(&SKILLS_ONLY);
}

#[test]
fn the_rules_of_the_old_plugin_stay_without_claude_too() {
    for is_on in [true, false] {
        let mut computer = Computer::new();
        computer.done(&EVERYTHING);
        let mut settings = computer.settings();
        settings["enabledPlugins"][OLD_PLUGIN] = json!(is_on);
        computer.write(".claude/settings.json", &settings.to_string());
        computer.claude.fails = Some(ListError::ClaudeNotFound);
        let (settings, rule) = (computer.read(".claude/settings.json"), computer.read(RULE));
        for act in [Act::Update, Act::Uninstall] {
            let ran = computer.run(&act);
            assert!(ran.text.contains("옛 플러그인"), "{}", ran.text);
            assert_eq!(computer.read(".claude/settings.json"), settings);
            assert_eq!(computer.read(RULE), rule);
        }
    }
}

#[test]
fn a_rule_of_a_newer_version_is_told_until_it_is_gone() {
    let computer = Computer::new();
    computer.done(&with(&[Item::Rules]));
    let mut record: Value = serde_json::from_str(&computer.read(".atelier/install.json")).unwrap();
    record["agents"]["claude-code"]["written"]["rules"]["new.md"] = json!("digest");
    computer.write(".atelier/install.json", &record.to_string());
    let new = ".claude/rules/atelier/new.md";
    computer.write(new, "of a newer version");
    for _ in 0..2 {
        let ran = computer.run(&Act::Uninstall);
        assert_eq!(ran.code, Some(1), "{}", ran.text);
        assert!(ran.text.contains("rules/atelier/new.md"), "{}", ran.text);
        assert!(computer.has(new));
        assert!(!computer.has(RULE));
    }
    fs::remove_file(computer.path(new)).unwrap();
    computer.done(&Act::Uninstall);
    let record = computer.read(".atelier/install.json");
    assert!(!record.contains("claude-code"), "{record}");
}

#[test]
fn folders_that_were_removed_in_part_are_removed() {
    let computer = Computer::new();
    computer.done(&EVERYTHING);
    let folder = fs::canonicalize(computer.path(LINK)).unwrap();
    let locked = folder.join("skills/git");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let ran = computer.run(&Act::Uninstall);
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    let own = computer.path(".atelier/agents/claude-code");
    let left = || {
        let mut left = fs::read_dir(&own).unwrap();
        let folder = left.next().unwrap().unwrap().path();
        assert!(left.next().is_none());
        folder
    };
    let folder = left();
    let told = format!("{}: ", folder.display());
    assert!(ran.text.contains(&told), "{told} {}", ran.text);
    computer.run(&Act::Uninstall);
    assert_eq!(left(), folder);
    let locked = folder.join("skills/git");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    let ran = computer.run(&Act::Uninstall);
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert!(!ran.text.contains("고친 파일"), "{}", ran.text);
    assert!(!own.exists());
}

#[test]
fn nothing_to_remove_is_fine() {
    let computer = Computer::new();
    let before = computer.files();
    for mode in [Mode::Show, Mode::Unasked, Mode::Apply] {
        let ran = computer.run_in(mode, &Act::Uninstall, "");
        assert_eq!(ran.code, Some(0), "{}", ran.text);
        assert_same(&computer.files(), &before, "");
    }
}
