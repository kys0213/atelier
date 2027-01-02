mod plugins_support;

use atelier::assets;
use atelier::plugins::core::block;
use atelier::plugins::core::item::Item;
use atelier::shared::dialog::Mode;
use atelier::status::core::claude_cli::ListError;
use plugins_support::{
    assert_same, with, without, Act, Computer, EVERYTHING, OLD_PLUGIN, SKILLS_ONLY,
};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt as _};

const LINK: &str = ".claude/skills/atelier";
const AGENT_TEAMS: &str = "CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS";

fn commands_in(settings: &Value) -> Vec<String> {
    let groups = settings["hooks"]["PreToolUse"].as_array();
    let hooks = groups.into_iter().flatten().flat_map(|group| {
        let hooks = group["hooks"].as_array().unwrap();
        hooks.iter().map(|hook| hook["command"].as_str().unwrap())
    });
    hooks.map(str::to_string).collect()
}

fn assert_unchanged(computer: &Computer, act: &Act, told: &str) {
    let before = computer.files();
    let ran = computer.run(act);
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    assert!(ran.text.contains(told), "{}", ran.text);
    assert_same(&computer.files(), &before, "");
}

#[test]
fn the_skills_alone_change_nothing_else_of_claude_code() {
    let computer = Computer::new();
    computer.write(".claude/settings.json", "{\"model\": \"opus\"}");
    let ran = computer.run(&SKILLS_ONLY);
    assert_eq!(ran.code, Some(0), "{}", ran.text);

    let skills = [
        "agent-design-principles",
        "code-style",
        "communicate",
        "git",
        "grill",
        "orchestrator",
        "setup",
        "spec-write",
    ];
    for skill in skills {
        computer.read(&format!("{LINK}/skills/{skill}/SKILL.md"));
    }
    let placed = fs::read_dir(computer.path(&format!("{LINK}/skills"))).unwrap();
    assert_eq!(placed.count(), skills.len());
    for other in ["output-styles", "hooks", "commands", "templates", "rules"] {
        assert!(!computer.has(&format!("{LINK}/{other}")), "{other}");
    }
    assert_eq!(
        computer.read(".claude/settings.json"),
        "{\"model\": \"opus\"}"
    );
    for other in ["CLAUDE.md", "rules"] {
        assert!(!computer.has(&format!(".claude/{other}")), "{other}");
    }
}

#[test]
fn the_folder_has_the_version_of_the_cli_and_scripts_that_run() {
    let computer = Computer::new();
    computer.done(&EVERYTHING);
    let manifest = computer.read(&format!("{LINK}/.claude-plugin/plugin.json"));
    let manifest: Value = serde_json::from_str(&manifest).unwrap();
    assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(manifest["name"], "atelier");
    for script in [
        "scripts/run-atelier.sh",
        "skills/communicate/scripts/render-report.mjs",
    ] {
        let file = computer.path(&format!("{LINK}/{script}"));
        let mode = fs::metadata(file).unwrap().permissions().mode();
        assert_eq!(mode & 0o100, 0o100, "{script}");
    }
}

#[test]
fn every_item_is_put_where_claude_code_reads_it() {
    let computer = Computer::new();
    let ran = computer.run(&EVERYTHING);
    assert_eq!(ran.code, Some(0), "{}", ran.text);

    assert!(computer.has(&format!("{LINK}/output-styles/communicate.md")));
    let hooks: Value =
        serde_json::from_str(&computer.read(&format!("{LINK}/hooks/hooks.json"))).unwrap();
    let stop = hooks["hooks"]["Stop"][0]["hooks"][0]["command"].as_str();
    assert!(stop.unwrap().contains("session push-check"));
    assert_eq!(hooks["modules"], json!(["./register.ts"]));
    assert!(computer.has(&format!("{LINK}/hooks/register.ts")));

    assert_eq!(
        computer.read(".claude/CLAUDE.md"),
        format!("{}\n", block::template())
    );
    let rule = "rules/user/spec-writing.md";
    let original = assets::ASSETS
        .iter()
        .find(|asset| asset.path.ends_with("spec-writing.md"))
        .unwrap_or_else(|| panic!("no {rule}"));
    assert_eq!(
        computer.read(".claude/rules/atelier/spec-writing.md"),
        original.content
    );
    let settings = computer.settings();
    assert_eq!(settings["env"][AGENT_TEAMS], "1");
    let guards = commands_in(&settings);
    assert_eq!(guards.len(), 2);
    assert!(guards[0].contains("git guard write"));
    assert!(guards[1].contains("git guard commit"));
    assert_eq!(computer.status().code, Some(0));
}

#[test]
fn running_it_again_changes_nothing() {
    let computer = Computer::new();
    computer.write(".claude/CLAUDE.md", "# mine\n");
    computer.done(&EVERYTHING);
    let before = computer.files();
    let ran = computer.run(&SKILLS_ONLY);
    assert_eq!(ran.code, Some(0));
    assert!(ran.text.contains("바꿀 것이 없습니다"), "{}", ran.text);
    assert_same(&computer.files(), &before, "");
    assert_eq!(computer.backups_of(".claude/CLAUDE.md"), ["# mine\n"]);
}

#[test]
fn what_the_user_wrote_stays_around_the_block() {
    for (before, after) in [
        ("# mine\n", "# mine\n\n{}\n"),
        ("# mine", "# mine\n\n{}\n"),
        ("# mine\n\n", "# mine\n\n{}\n"),
    ] {
        let computer = Computer::new();
        computer.write(".claude/CLAUDE.md", before);
        computer.done(&with(&[Item::Rules]));
        let expected = after.replace("{}", block::template());
        assert_eq!(computer.read(".claude/CLAUDE.md"), expected);
        assert_eq!(computer.backups_of(".claude/CLAUDE.md"), [before]);
    }
}

#[test]
fn other_settings_keep_their_values_and_their_order() {
    let computer = Computer::new();
    let before = r#"{"z": 1.50, "hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "mine"}]}]}, "a": {"y": 1, "b": 2}}"#;
    computer.write(".claude/settings.json", before);
    computer.done(&with(&[Item::Guard, Item::AgentTeams]));

    let text = computer.read(".claude/settings.json");
    assert!(text.starts_with("{\n  \"z\": 1.50,\n"), "{text}");
    let settings = computer.settings();
    let keys: Vec<_> = settings.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["z", "hooks", "a", "env"]);
    assert_eq!(commands_in(&settings)[0], "mine");
    assert_eq!(computer.backups_of(".claude/settings.json"), [before]);
}

#[test]
fn adding_an_item_keeps_the_others() {
    let computer = Computer::new();
    computer.done(&with(&[Item::Style, Item::Rules]));
    computer.done(&with(&[Item::PushCheck]));
    for (item, status) in [
        ("style", "OK"),
        ("rules", "OK"),
        ("push-check", "OK"),
        ("guard", "NOT_INSTALLED"),
        ("model-check", "NOT_INSTALLED"),
    ] {
        assert_eq!(computer.status_of(item), status, "{item}");
    }
}

#[test]
fn leaving_out_the_guard_removes_only_the_guard() {
    let computer = Computer::new();
    computer.done(&EVERYTHING);
    let ran = computer.run(&without(&[Item::Guard]));
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert_eq!(
        computer.settings(),
        json!({ "env": { (AGENT_TEAMS): "1" } })
    );
    assert_eq!(computer.status_of("guard"), "NOT_INSTALLED");
    for item in ["skills", "style", "rules", "push-check", "agent-teams"] {
        assert_eq!(computer.status_of(item), "OK", "{item}");
    }
}

#[test]
fn leaving_out_what_was_not_chosen_changes_nothing() {
    let computer = Computer::new();
    computer.write(".claude/settings.json", r#"{"env": {"A": "1"}}"#);
    computer.done(&SKILLS_ONLY);
    let before = computer.files();
    let ran = computer.run(&without(&[Item::Guard, Item::AgentTeams, Item::Style]));
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert_same(&computer.files(), &before, "");
}

#[test]
fn a_changed_guard_stays_and_is_told() {
    let computer = Computer::new();
    computer.done(&with(&[Item::Guard]));
    let text = computer.read(".claude/settings.json");
    computer.write(
        ".claude/settings.json",
        &text.replace("git guard commit", "git guard commit --opaque-exec allow"),
    );
    let changed = computer.read(".claude/settings.json");
    assert_eq!(computer.status_of("guard"), "MODIFIED");
    let ran = computer.run(&without(&[Item::Guard]));
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    assert!(ran.text.contains("--opaque-exec") || ran.text.contains("고친 것"));
    assert!(computer
        .read(".claude/settings.json")
        .contains("--opaque-exec allow"));
    assert_ne!(changed, "");
}

#[test]
fn the_rules_and_the_guard_of_an_earlier_version_are_taken_over() {
    let computer = Computer::new();
    computer.done(&with(&[Item::Rules, Item::Guard]));
    for left in [".atelier", ".claude/skills"] {
        fs::remove_dir_all(computer.path(left)).unwrap();
    }
    let ran = computer.run(&SKILLS_ONLY);
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    assert!(
        ran.text.contains("이어받는 것: rules, guard"),
        "{}",
        ran.text
    );
    assert_eq!(computer.status_of("rules"), "OK");
    assert_eq!(computer.status_of("guard"), "ENFORCED");

    computer.done(&Act::Uninstall);
    assert!(!computer.has(".claude/rules/atelier"));
    assert_eq!(computer.settings(), json!({}));
}

#[test]
fn a_part_of_the_rules_or_of_the_guard_is_not_taken_over() {
    let parts: [fn(&Computer); 3] = [
        |computer| computer.write(".claude/CLAUDE.md", "# mine\n"),
        |computer| {
            let rule = computer.path(".claude/rules/atelier/plan-writing.md");
            fs::remove_file(rule).unwrap();
        },
        |computer| computer.write(".claude/rules/atelier/plan-writing.md", "mine"),
    ];
    for take_away in parts {
        let computer = Computer::new();
        computer.done(&with(&[Item::Rules, Item::Guard]));
        for left in [".atelier", ".claude/skills"] {
            fs::remove_dir_all(computer.path(left)).unwrap();
        }
        take_away(&computer);
        let mut settings = computer.settings();
        let guards = settings["hooks"]["PreToolUse"].as_array_mut().unwrap();
        guards.pop();
        computer.write(".claude/settings.json", &settings.to_string());

        let before = computer.files();
        let ran = computer.run(&SKILLS_ONLY);
        assert!(!ran.text.contains("이어받는 것"), "{}", ran.text);
        for left in ["rules/atelier/spec-writing.md", "settings.json 의 guard"] {
            let is_told = |line: &str| line.contains(left) && line.contains("그대로");
            assert!(ran.text.lines().any(is_told), "{left}: {}", ran.text);
        }
        let mut after = computer.files();
        after.retain(|path, _| before.contains_key(path));
        assert_same(&after, &before, "");
    }
}

#[test]
fn a_guard_with_a_default_branch_belongs_to_the_user() {
    for branch in ["trunk", "\\\"$BRANCH\\\""] {
        let computer = Computer::new();
        computer.done(&with(&[Item::Guard]));
        fs::remove_dir_all(computer.path(".atelier")).unwrap();
        let text = computer.read(".claude/settings.json");
        let changed = format!("git guard write --default-branch {branch}");
        let fixed = text.replace("git guard write", &changed);
        computer.write(".claude/settings.json", &fixed);

        let ran = computer.run(&SKILLS_ONLY);
        assert!(!ran.text.contains("이어받는 것"), "{}", ran.text);
        assert_eq!(computer.read(".claude/settings.json"), fixed);
        assert_eq!(computer.status_of("guard"), "MODIFIED");
    }
}

#[test]
fn an_agent_team_setting_of_the_user_stays() {
    for (value, status) in [("1", "OK"), ("0", "MODIFIED")] {
        let computer = Computer::new();
        let before = json!({ "env": { (AGENT_TEAMS): value } });
        computer.write(".claude/settings.json", &before.to_string());
        computer.done(&with(&[Item::AgentTeams]));
        assert_eq!(computer.status_of("agent-teams"), status);
        let ran = computer.run(&Act::Uninstall);
        assert_eq!(ran.code, Some(0), "{}", ran.text);
        assert_eq!(computer.settings(), before);
    }
}

#[test]
fn a_file_that_cannot_be_changed_without_loss_is_refused() {
    let block = block::template();
    let begin = block.lines().next().unwrap();
    for (file, content, told) in [
        ("settings.json", "{ // mine\n}".to_string(), "주석"),
        ("settings.json", "\u{feff}{}".to_string(), "BOM"),
        ("settings.json", "{\"a\": 1, \"a\": 2}".to_string(), "a"),
        ("settings.json", "{\"hooks\": []}".to_string(), "hooks"),
        ("settings.json", "[]".to_string(), "객체"),
        ("settings.json", String::new(), "JSON"),
        ("settings.json", "{\r\n}\r\n".to_string(), "CRLF"),
        ("CLAUDE.md", "mine\r\n".to_string(), "CRLF"),
        ("CLAUDE.md", format!("{begin}\nmine\n"), "표시"),
        ("CLAUDE.md", format!("{block}\n{block}\n"), "둘 이상"),
    ] {
        let computer = Computer::new();
        computer.write(&format!(".claude/{file}"), &content);
        assert_unchanged(&computer, &EVERYTHING, told);
    }
    let computer = Computer::new();
    fs::write(computer.path(".claude/CLAUDE.md"), [0xff, 0xfe]).unwrap();
    assert_unchanged(&computer, &EVERYTHING, "UTF-8");
}

#[test]
fn links_and_permissions_stay() {
    let computer = Computer::new();
    for file in ["settings.json", "CLAUDE.md"] {
        computer.write(&format!("dotfiles/{file}"), "{}\n");
        let real = computer.path(&format!("dotfiles/{file}"));
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&real, computer.path(&format!(".claude/{file}"))).unwrap();
    }
    let ran = computer.run(&EVERYTHING);
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    for file in ["settings.json", "CLAUDE.md"] {
        let link = computer.path(&format!(".claude/{file}"));
        assert!(link.is_symlink());
        let mode = fs::metadata(&link).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(computer.backups_of(&format!("dotfiles/{file}")), ["{}\n"]);
    }
}

#[test]
fn a_read_only_file_stops_it_and_running_it_again_goes_on() {
    let computer = Computer::new();
    computer.write(".claude/settings.json", "{}");
    let file = computer.path(".claude/settings.json");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
    let ran = computer.run(&EVERYTHING);
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    assert_eq!(computer.read(".claude/settings.json"), "{}");

    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(computer.run(&EVERYTHING).code, Some(0));
    assert_eq!(computer.status().code, Some(0));
}

#[test]
fn it_is_refused_where_the_skills_would_not_load() {
    let mut computer = Computer::new();
    computer.claude.installed = vec![OLD_PLUGIN];
    assert_unchanged(&computer, &SKILLS_ONLY, OLD_PLUGIN);
    let told = computer.run(&SKILLS_ONLY).text;
    assert!(!told.contains("claude plugin uninstall"), "{told}");

    let mut computer = Computer::new();
    computer.claude.own_errors = json!(["Hook load failed"]);
    assert_unchanged(&computer, &SKILLS_ONLY, "Hook load failed");

    let mut computer = Computer::new();
    computer.claude.is_old = true;
    assert_unchanged(&computer, &SKILLS_ONLY, "업데이트하세요");

    let mut computer = Computer::new();
    computer.claude.fails = Some(ListError::ClaudeNotFound);
    assert_unchanged(&computer, &SKILLS_ONLY, "`claude`");

    let computer = Computer::new();
    let off = r#"{"enabledPlugins": {"atelier@skills-dir": false}}"#;
    computer.write(".claude/settings.json", off);
    assert_unchanged(&computer, &SKILLS_ONLY, "enabledPlugins");

    let computer = Computer::new();
    computer.write(&format!("{LINK}/SKILL.md"), "mine");
    assert_unchanged(&computer, &SKILLS_ONLY, "atelier가 만들지 않은 것");
}

#[test]
fn it_is_refused_without_the_cli_that_the_hooks_start() {
    let mut computer = Computer::new();
    computer.cli.0 = Err("파일이 없습니다".to_string());
    assert_unchanged(&computer, &SKILLS_ONLY, "~/.local/bin/atelier");
}

#[test]
fn another_settings_folder_is_used_and_remembered() {
    let mut computer = Computer::new();
    computer.use_config_dir("work");
    let ran = computer.run(&EVERYTHING);
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    for file in ["skills/atelier", "CLAUDE.md", "settings.json"] {
        assert!(computer.has(&format!("work/{file}")), "{file}");
        assert!(!computer.has(&format!(".claude/{file}")), "{file}");
    }

    computer.use_config_dir(".claude");
    for act in [SKILLS_ONLY, Act::Update, Act::Uninstall] {
        assert_unchanged(&computer, &act, "CLAUDE_CONFIG_DIR");
    }
    assert_eq!(computer.status_of("skills"), "UNKNOWN");
}

#[test]
fn a_dry_run_shows_the_plan_and_writes_nothing() {
    let computer = Computer::new();
    computer.write(".claude/CLAUDE.md", "# mine\n");
    let before = computer.files();
    for (mode, code) in [(Mode::Show, 0), (Mode::Unasked, 1)] {
        let ran = computer.run_in(mode, &EVERYTHING, "");
        assert_eq!(ran.code, Some(code), "{}", ran.text);
        for file in [LINK, "CLAUDE.md", "settings.json", "spec-writing.md"] {
            assert!(ran.text.contains(file), "{file}: {}", ran.text);
        }
        assert_same(&computer.files(), &before, "");
    }
}

#[test]
fn each_item_is_asked_only_the_first_time() {
    let computer = Computer::new();
    // Every item in turn, and the plan.
    let ran = computer.run_in(Mode::Ask, &SKILLS_ONLY, "y\n\nn\nyes\nn\nn\ny\n");
    assert_eq!(ran.code, Some(0), "{}", ran.text);
    for (item, status) in [
        ("style", "OK"),
        ("rules", "NOT_INSTALLED"),
        ("guard", "NOT_INSTALLED"),
        ("push-check", "OK"),
        ("agent-teams", "NOT_INSTALLED"),
        ("model-check", "NOT_INSTALLED"),
    ] {
        assert_eq!(computer.status_of(item), status, "{item}");
    }
    let ran = computer.run_in(Mode::Ask, &SKILLS_ONLY, "");
    assert!(!ran.text.contains("놓을까요"), "{}", ran.text);
}

#[test]
fn no_answer_or_a_no_changes_nothing() {
    let computer = Computer::new();
    let before = computer.files();
    for answers in ["", "y\n", "n\nn\nn\nn\nn\nn\nn\n", "n\nn\nn\nn\nn\nn\n"] {
        let ran = computer.run_in(Mode::Ask, &SKILLS_ONLY, answers);
        assert_eq!(ran.code, None, "{answers:?}");
        assert_same(&computer.files(), &before, "");
    }
}
