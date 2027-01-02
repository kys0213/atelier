//! `atelier git setup guard` and `atelier drift sync` where `atelier plugins`
//! has installed something.

mod plugins_home;

use plugins_home::Home;
use serde_json::json;

const SKILLS: &str = "plugins install --agent claude-code --yes";
const GUARD: &str = "git setup guard --project-dir . --scope user";
const SYNC_BLOCK: &str = "drift sync --target claude-md";
const SYNC_RULES: &str = "drift sync --target user-rules";
const RULE: &str = ".claude/rules/atelier/spec-writing.md";

/// A plugin folder with another block and another rule.
fn add_other_root(home: &Home) {
    for asset in atelier::assets::ASSETS {
        let is_rule = asset.path.ends_with("spec-writing.md");
        let is_block = asset.path.ends_with("claude-md/CLAUDE.md");
        let content = match is_rule || is_block {
            true => asset.content.replacen("\n\n", "\n\nother\n\n", 1),
            false => asset.content.to_string(),
        };
        home.write(&format!("other/{}", asset.path), &content);
    }
}

fn with_rules() -> Home {
    let home = Home::new();
    home.done(&format!("{SKILLS} --with rules"));
    add_other_root(&home);
    home
}

#[test]
fn a_guard_it_registers_counts_as_chosen() {
    let home = Home::new();
    home.done(SKILLS);
    home.done(GUARD);
    let record = &home.record()["agents"]["claude-code"];
    assert_eq!(record["items"], json!(["guard"]));
    assert_eq!(record["written"]["guard"].as_array().unwrap().len(), 2);
    home.done("plugins update --yes");
    assert_eq!(home.status_of("guard"), "ENFORCED");

    home.write(".claude/settings.json", "{}");
    assert_eq!(home.status_of("guard"), "MISSING");
    home.done(GUARD);
    assert_eq!(home.status_of("guard"), "ENFORCED");
    home.done("plugins uninstall --agent claude-code --yes");
    assert_eq!(home.read(".claude/settings.json"), "{}\n");
}

#[test]
fn a_guard_of_the_user_stays_theirs() {
    let home = Home::new();
    home.done(&format!("{SKILLS} --with guard"));
    let text = home.read(".claude/settings.json");
    let changed = text.replace("git guard write", "git guard write --opaque-exec allow");
    home.write(".claude/settings.json", &changed);
    let record = home.record();
    home.done(GUARD);
    assert_eq!(home.record(), record);
    assert_eq!(home.status_of("guard"), "MODIFIED");
}

#[test]
fn the_command_told_for_an_earlier_guard_works_beside_the_old_plugin() {
    let home = Home::new();
    let guard = |matcher: &str, target: &str| {
        let command = format!("atelier git guard {target}");
        json!({ "matcher": matcher, "hooks": [{ "type": "command", "command": command }] })
    };
    let guards = [guard("Write|Edit", "write"), guard("Bash", "commit")];
    let settings = json!({ "hooks": { "PreToolUse": guards } });
    home.write(".claude/settings.json", &settings.to_string());
    let told = home.run("plugins status").stdout;
    let line = told.lines().find(|line| line.contains("guard=OUTDATED"));
    let (_, command) = line.unwrap().split_once("atelier ").unwrap();
    assert!(!command.starts_with("plugins install"), "{command}");
    home.done(command.trim_end_matches(')'));
    assert_eq!(home.status_of("guard"), "ENFORCED");
}

#[test]
fn other_guards_do_not_touch_the_record() {
    let home = Home::new();
    home.done(SKILLS);
    let record = home.record();
    home.done(&format!("{GUARD} --dry-run"));
    home.done("git setup guard --project-dir . --scope project");
    home.done(&format!("{GUARD} --existing-only"));
    let mut command = home.command(GUARD);
    command.env("CLAUDE_CONFIG_DIR", home.path("work"));
    assert!(command.output().unwrap().status.success());
    assert_eq!(home.record(), record);
}

#[test]
fn other_rules_are_refused_where_they_were_installed() {
    let home = with_rules();
    let (block, rule) = (home.read(".claude/CLAUDE.md"), home.read(RULE));
    for line in [SYNC_BLOCK, SYNC_RULES] {
        let ran = home.run(&format!("{line} --plugin-root other"));
        assert_eq!(ran.code, 2, "{}", ran.stdout);
        assert!(
            ran.stderr.contains("atelier plugins update"),
            "{}",
            ran.stderr
        );
        assert!(!ran.stderr.contains("To write it from"), "{}", ran.stderr);
    }
    assert_eq!(home.read(".claude/CLAUDE.md"), block);
    assert_eq!(home.read(RULE), rule);
    let rules = ".claude/rules/atelier";
    assert_eq!(std::fs::read_dir(home.path(rules)).unwrap().count(), 4);

    // This one is the same in both.
    home.done(&format!(
        "{SYNC_RULES} --name plan-writing.md --plugin-root other"
    ));
}

#[test]
fn the_commands_told_beside_the_old_plugin_work() {
    for (told, is_old_kept) in [("uninstall", true), ("install", false)] {
        let home = with_rules();
        home.write("old", "");
        let settings = json!({ "enabledPlugins": { "atelier@kys-claude-plugin": true } });
        home.write(".claude/settings.json", &settings.to_string());
        let sync = format!("{SYNC_BLOCK} --plugin-root other");
        let ran = home.run(&sync);
        assert_eq!(ran.code, 2, "{}", ran.stdout);
        let command = format!("plugins {told} --agent claude-code");
        let is_told = |line: &str| line.ends_with(&format!("atelier {command}"));
        assert!(ran.stderr.lines().any(is_told), "{told}: {}", ran.stderr);

        home.done(&format!("{command} --yes"));
        assert_eq!(home.path("old").exists(), is_old_kept);
        assert_eq!(home.run(&sync).code, if is_old_kept { 0 } else { 2 });
    }
}

#[test]
fn a_restoration_that_stopped_is_told_how_to_finish() {
    let home = with_rules();
    let mut record = home.record();
    let moved = json!({ "version": "0.68.3", "agent_teams": true });
    record["agents"]["claude-code"]["moved"] = moved;
    home.write(".atelier/install.json", &record.to_string());
    home.write("old", "");
    let settings = json!({ "enabledPlugins": { "atelier@kys-claude-plugin": true } });
    home.write(".claude/settings.json", &settings.to_string());
    let ran = home.run(&format!("{SYNC_BLOCK} --plugin-root other"));
    assert_eq!(ran.code, 2, "{}", ran.stdout);
    let command = "plugins uninstall --agent claude-code --restore-plugin";
    let is_told = |line: &str| line.ends_with(&format!("atelier {command}"));
    assert!(ran.stderr.lines().any(is_told), "{}", ran.stderr);
}

#[test]
fn a_migration_that_stopped_is_told_to_go_on() {
    let home = with_rules();
    let path = ".atelier/install.json";
    let mut record = home.record();
    let moved = json!({ "under_way": true, "version": "0.68.3", "agent_teams": true });
    record["agents"]["claude-code"]["moved"] = moved;
    home.write(path, &record.to_string());
    let ran = home.run(&format!("{SYNC_BLOCK} --plugin-root other"));
    assert_eq!(ran.code, 2, "{}", ran.stdout);
    assert!(!ran.stderr.contains("plugins update"), "{}", ran.stderr);
    let command = "plugins install --agent claude-code";
    let is_told = |line: &str| line.ends_with(&format!("atelier {command}"));
    assert!(ran.stderr.lines().any(is_told), "{}", ran.stderr);
    home.done(&format!("{command} --yes"));
}

#[test]
fn other_files_are_written_as_before() {
    let home = with_rules();
    home.write("mine/CLAUDE.md", &home.read(".claude/CLAUDE.md"));
    home.write("mine/rules/spec-writing.md", "");
    home.done(&format!(
        "{SYNC_BLOCK} --plugin-root other --claude-md mine/CLAUDE.md"
    ));
    home.done(&format!(
        "{SYNC_RULES} --plugin-root other --user-rules-dir mine/rules"
    ));
    assert!(home.read("mine/CLAUDE.md").contains("other"));
    assert!(home.read("mine/rules/spec-writing.md").contains("other"));
    assert_eq!(home.status_of("rules"), "OK");
}

#[test]
fn without_chosen_rules_it_works_as_before() {
    let home = with_rules();
    home.done("plugins install --agent claude-code --without rules --yes");
    home.write(
        ".claude/CLAUDE.md",
        &format!("{}\n", atelier::plugins::core::block::template()),
    );
    home.done(&format!("{SYNC_BLOCK} --plugin-root other"));
    assert!(home.read(".claude/CLAUDE.md").contains("other"));
}

#[test]
fn what_it_brings_back_is_recorded() {
    let home = with_rules();
    let record = home.record();
    home.write(RULE, "mine");
    assert_eq!(home.status_of("rules"), "MODIFIED");
    home.done(SYNC_RULES);
    assert_eq!(home.status_of("rules"), "OK");
    assert_eq!(home.record(), record);
}

#[test]
fn a_record_that_cannot_be_read_only_warns() {
    for record in ["broken", r#"{"schema": 9}"#] {
        let home = with_rules();
        home.write(".atelier/install.json", record);
        let ran = home.done(&format!("{SYNC_BLOCK} --plugin-root other"));
        assert!(ran.stderr.starts_with("Warning: "), "{}", ran.stderr);
        assert!(home.read(".claude/CLAUDE.md").contains("other"));
        let ran = home.done(GUARD);
        assert!(ran.stderr.starts_with("경고: "), "{}", ran.stderr);
        assert!(home.read(".claude/settings.json").contains("guard write"));
        assert_eq!(home.read(".atelier/install.json"), record);
    }
}

#[test]
fn without_plugins_nothing_is_recorded() {
    let home = Home::new();
    home.done(GUARD);
    assert!(!home.path(".atelier").exists());
}
