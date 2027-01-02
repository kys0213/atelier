mod plugins_support;

use atelier::plugins::core::item::Item;
use atelier::shared::dialog::Mode;
use plugins_support::{assert_same, with, Act, Computer, EVERYTHING, OLD_PLUGIN, SKILLS_ONLY};
use std::fs;

const LINK: &str = ".claude/skills/atelier";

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
    assert!(!computer
        .read(".atelier/install.json")
        .contains("claude-code"));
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
