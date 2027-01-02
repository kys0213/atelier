mod plugins_support;

use atelier::plugins::core::block;
use atelier::plugins::core::item::Item;
use plugins_support::{assert_same, with, Act, Computer, EVERYTHING, OLD_PLUGIN, SKILLS_ONLY};
use sha2::{Digest, Sha256};
use std::fs;

const LINK: &str = ".claude/skills/atelier";
const RULE: &str = ".claude/rules/atelier/spec-writing.md";
const CLAUDE_MD: &str = ".claude/CLAUDE.md";

/// Makes the files look like what another version wrote: the record knows them,
/// and this binary does not.
fn as_from_another_version(computer: &Computer) {
    let old_rule = "another rule\n";
    let (begin, rest) = block::template().split_once('\n').unwrap();
    let end = rest.lines().last().unwrap();
    let old_block = format!("{begin}\nanother block\n{end}");
    let digest = |text: &str| format!("{:x}", Sha256::digest(text));
    let record = computer.read(".atelier/install.json");
    let record = record
        .replace(&digest(block::template()), &digest(&old_block))
        .replace(&digest(&computer.read(RULE)), &digest(old_rule));
    computer.write(".atelier/install.json", &record);
    computer.write(RULE, old_rule);
    computer.write(CLAUDE_MD, &format!("# mine\n\n{old_block}\n\nmore\n"));
}

/// Puts a folder of another version in place of the one in use.
fn with_old_folder(computer: &Computer) -> String {
    let used = fs::canonicalize(computer.path(LINK)).unwrap();
    let current = used.file_name().unwrap().to_str().unwrap();
    let old = current.replace(env!("CARGO_PKG_VERSION"), "1.0.9");
    let own = used.parent().unwrap();
    fs::rename(&used, own.join(&old)).unwrap();
    fs::remove_file(own.join("current")).unwrap();
    std::os::unix::fs::symlink(&old, own.join("current")).unwrap();
    old
}

fn folders(computer: &Computer) -> Vec<String> {
    let own = computer.path(".atelier/agents/claude-code");
    let entries = fs::read_dir(own).unwrap().map(|entry| entry.unwrap());
    let folders = entries.filter(|entry| entry.file_type().unwrap().is_dir());
    let mut names: Vec<_> = folders
        .map(|entry| entry.file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn what_nobody_changed_is_brought_up_to_date() {
    let computer = Computer::new();
    computer.done(&EVERYTHING);
    as_from_another_version(&computer);
    assert_eq!(computer.status_of("rules"), "OUTDATED");

    let ran = computer.run(&Act::Update);
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert_eq!(
        computer.read(CLAUDE_MD),
        format!("# mine\n\n{}\n\nmore\n", block::template())
    );
    assert_eq!(computer.status_of("rules"), "OK");
    assert_eq!(computer.backups_of(RULE), ["another rule\n"]);
}

#[test]
fn another_folder_is_used_and_the_one_before_it_stays() {
    let computer = Computer::new();
    computer.done(&SKILLS_ONLY);
    let old = with_old_folder(&computer);
    assert_eq!(computer.status_of("skills"), "OUTDATED");

    let ran = computer.run(&Act::Update);
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert_eq!(computer.status_of("skills"), "OK");
    // A session that runs still reads the files there.
    assert!(folders(&computer).contains(&old));

    computer.done(&with(&[Item::Style]));
    assert_eq!(folders(&computer).len(), 2);
    assert!(!folders(&computer).contains(&old));
}

#[test]
fn what_the_user_changed_stays() {
    let computer = Computer::new();
    computer.done(&EVERYTHING);
    let changed = computer.read(CLAUDE_MD).replacen("\n#", "\nmine\n#", 1);
    computer.write(CLAUDE_MD, &changed);
    computer.write(RULE, "mine\n");
    let before = computer.files();

    let ran = computer.run(&Act::Update);
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert_same(&computer.files(), &before, "");
    assert_eq!(computer.status_of("rules"), "MODIFIED");
    let told = computer.status().text;
    assert!(told.contains("spec-writing.md") && told.contains("CLAUDE.md"));
}

#[test]
fn what_the_user_removed_is_not_put_back() {
    let computer = Computer::new();
    computer.done(&EVERYTHING);
    fs::remove_file(computer.path(RULE)).unwrap();
    let ran = computer.run(&Act::Update);
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert!(!computer.has(RULE));
    assert_eq!(computer.status_of("rules"), "MODIFIED");

    computer.write(CLAUDE_MD, "# mine\n");
    computer.write(".claude/settings.json", "{}");
    let before = computer.files();
    let ran = computer.run(&Act::Update);
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    assert_same(&computer.files(), &before, "");
    for item in ["rules", "guard", "agent-teams"] {
        assert_eq!(computer.status_of(item), "MISSING", "{item}");
    }

    let ran = computer.run(&SKILLS_ONLY);
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert_eq!(computer.status().code, Some(0));
}

#[test]
fn what_the_user_had_before_and_removed_is_not_put_back() {
    let computer = Computer::new();
    let (begin, rest) = block::template().split_once('\n').unwrap();
    computer.write(CLAUDE_MD, &format!("{begin}\nmine\n{rest}\n"));
    computer.write(RULE, "mine\n");
    let guard = "\\\"$HOME\\\"/.local/bin/atelier git guard write --opaque-exec allow";
    let settings = format!(
        r#"{{"env": {{"CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS": "1"}}, "hooks": {{"PreToolUse": [{{"matcher": "Write|Edit", "hooks": [{{"type": "command", "command": "{guard}"}}]}}]}}}}"#
    );
    computer.write(".claude/settings.json", &settings);
    let ran = computer.run(&EVERYTHING);
    assert_eq!(ran.code, Some(1), "{}", ran.text);

    computer.write(CLAUDE_MD, "# mine\n");
    fs::remove_file(computer.path(RULE)).unwrap();
    computer.write(".claude/settings.json", "{}");
    for _ in 0..2 {
        let ran = computer.run(&Act::Update);
        assert_eq!(ran.code, Some(1), "{}", ran.text);
        assert_eq!(computer.read(CLAUDE_MD), "# mine\n");
        assert!(!computer.has(RULE));
        assert_eq!(computer.read(".claude/settings.json"), "{}");
    }

    computer.done(&SKILLS_ONLY);
    assert_eq!(computer.status().code, Some(0));
    computer.done(&Act::Uninstall);
    assert_eq!(computer.read(CLAUDE_MD), "# mine\n");
}

#[test]
fn a_rule_that_this_version_adds_is_put_there() {
    let computer = Computer::new();
    computer.done(&with(&[Item::Rules]));
    let record = computer.read(".atelier/install.json");
    let mut record: serde_json::Value = serde_json::from_str(&record).unwrap();
    let written = &mut record["agents"]["claude-code"]["written"]["rules"];
    written.as_object_mut().unwrap().remove("spec-writing.md");
    computer.write(".atelier/install.json", &record.to_string());
    fs::remove_file(computer.path(RULE)).unwrap();

    computer.done(&Act::Update);
    assert!(computer.has(RULE));
}

#[test]
fn a_removed_link_is_put_back_only_by_an_install() {
    let computer = Computer::new();
    computer.done(&SKILLS_ONLY);
    fs::remove_file(computer.path(LINK)).unwrap();
    assert_eq!(computer.status_of("skills"), "MISSING");
    let ran = computer.run(&Act::Update);
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    assert!(!computer.has(LINK));
    assert_eq!(computer.run(&SKILLS_ONLY).code, Some(0));
    assert_eq!(computer.status_of("skills"), "OK");
}

#[test]
fn changed_skills_stay_until_the_link_is_removed() {
    let computer = Computer::new();
    computer.done(&SKILLS_ONLY);
    let skill = format!("{LINK}/skills/git/SKILL.md");
    computer.write(&skill, "mine");
    assert_eq!(computer.status_of("skills"), "MODIFIED");
    assert_eq!(computer.run(&Act::Update).code, Some(0));

    let ran = computer.run(&with(&[Item::Style]));
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    assert_eq!(computer.read(&skill), "mine");

    let changed = fs::canonicalize(computer.path(LINK)).unwrap();
    fs::remove_file(computer.path(LINK)).unwrap();
    let ran = computer.run(&with(&[Item::Style]));
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert_eq!(computer.status_of("style"), "OK");
    let kept = fs::read_to_string(changed.join("skills/git/SKILL.md"));
    assert_eq!(kept.unwrap(), "mine");
}

#[test]
fn without_a_record_it_does_not_guess_what_was_chosen() {
    let computer = Computer::new();
    let ran = computer.run(&Act::Update);
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert!(!ran.text.contains("plugins install"), "{}", ran.text);

    computer.done(&EVERYTHING);
    fs::remove_file(computer.path(".atelier/install.json")).unwrap();
    let before = computer.files();
    let ran = computer.run(&Act::Update);
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    assert_same(&computer.files(), &before, "");
}

#[test]
fn the_rules_belong_to_the_old_plugin_when_it_is_back() {
    let mut computer = Computer::new();
    computer.done(&EVERYTHING);
    as_from_another_version(&computer);
    computer.claude.installed = vec![OLD_PLUGIN];
    assert_eq!(computer.status_of("skills"), "SHADOWED");
    let before = computer.files();
    let ran = computer.run(&Act::Update);
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    assert_same(&computer.files(), &before, "");
}

#[test]
fn a_record_of_another_form_stops_every_command() {
    for record in [
        r#"{"schema": 2}"#,
        r#"{"schema": 1, "agents": []}"#,
        r#"{"schema": 1, "agents": {"claude-code": {"items": 1}}}"#,
        "broken",
    ] {
        let computer = Computer::new();
        computer.write(".atelier/install.json", record);
        let before = computer.files();
        for act in [SKILLS_ONLY, Act::Update, Act::Uninstall] {
            let ran = computer.run(&act);
            assert_eq!(ran.code, Some(1), "{record}: {}", ran.text);
            assert_same(&computer.files(), &before, "");
        }
        assert_eq!(computer.status_of("guard"), "UNKNOWN");
        assert_eq!(computer.status().code, Some(1));
    }
}

#[test]
fn fields_of_a_newer_version_stay_in_the_record() {
    let computer = Computer::new();
    computer.write(
        ".atelier/install.json",
        r#"{"schema": 1, "jobs": {"a": 1}, "agents": {"codex": {"b": 2}}}"#,
    );
    computer.done(&SKILLS_ONLY);
    let text = computer.read(".atelier/install.json");
    let text = text.replacen("\"items\": []", "\"items\": [\"later\"], \"c\": 3", 1);
    computer.write(".atelier/install.json", &text);

    computer.done(&with(&[Item::Style]));
    let read = || -> serde_json::Value {
        serde_json::from_str(&computer.read(".atelier/install.json")).unwrap()
    };
    let agents = &read()["agents"];
    assert_eq!(agents["claude-code"]["c"], 3);
    assert_eq!(
        agents["claude-code"]["items"],
        serde_json::json!(["later", "style"])
    );
    computer.done(&Act::Uninstall);
    assert_eq!(read()["agents"], serde_json::json!({ "codex": { "b": 2 } }));
    assert_eq!(read()["jobs"]["a"], 1);
}

#[test]
fn the_originals_of_this_version_are_known_to_later_ones() {
    use atelier::plugins::core::released::{is_released, BLOCK};
    assert!(is_released(BLOCK, block::template()), "CLAUDE.md");
    for name in atelier::drift::core::types::POLICY_RULES {
        let path = atelier::drift::core::types::template_policy_rule_rel(name);
        let original = atelier::assets::content(&path).unwrap();
        assert!(is_released(name, original), "{name}");
    }
}
