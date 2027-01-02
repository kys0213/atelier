//! Black-box tests of the `atelier plugins` binary surface.

mod plugins_home;

use plugins_home::{Home, Ran};
use std::fs;
use std::process::Stdio;

const INSTALL: &str = "plugins install --agent claude-code";

#[test]
fn wrong_arguments_end_with_2_and_change_nothing() {
    let home = Home::new();
    for line in [
        "plugins install --yes",
        "plugins uninstall --yes",
        "plugins install --agent codex --yes",
        "plugins install --agent claude-code --with none --yes",
        "plugins install --agent claude-code --with style,nothing --yes",
        "plugins install --agent claude-code --with style --without style --yes",
        "plugins status --yes",
        "plugins update --with style",
    ] {
        assert_eq!(home.run(line).code, 2, "{line}");
    }
    for flag in ["--with", "--without"] {
        let mut command = home.command(INSTALL);
        let output = command.args([flag, "", "--yes"]).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{flag}");
    }
    assert!(!home.path(".claude").exists() && !home.path(".atelier").exists());
}

#[test]
fn a_home_or_a_settings_folder_that_is_not_absolute_ends_with_2() {
    let home = Home::new();
    for name in ["HOME", "CLAUDE_CONFIG_DIR"] {
        let mut command = home.command("plugins status");
        let output = command.env(name, "relative").output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{name}");
    }
}

#[test]
fn it_is_installed_shown_updated_and_removed() {
    let home = Home::new();
    let all = "style,rules,guard,push-check,agent-teams,model-check";
    home.done(&format!("{INSTALL} --with {all} --yes"));
    let version = env!("CARGO_PKG_VERSION");
    let status = home.done("plugins status").stdout;
    for line in [
        format!("claude-code/skills=OK ({version})"),
        "claude-code/rules=OK".to_string(),
        "claude-code/agent-teams=OK".to_string(),
    ] {
        assert!(status.lines().any(|told| told == line), "{status}");
    }
    assert!(status.contains("claude-code/guard=ENFORCED"), "{status}");
    let whole = home.done("status").stdout;
    assert!(
        whole.contains(&format!("claude-code/skills=OK ({version})")),
        "{whole}"
    );
    assert!(whole.contains("할 일 없음"), "{whole}");

    home.done("plugins update --yes");
    home.done("plugins uninstall --agent claude-code --yes");
    assert!(!home.path(".claude/skills/atelier").exists());
    assert_eq!(home.read(".claude/settings.json"), "{}\n");
    let whole = home.done("status").stdout;
    assert!(whole.contains("놓지 않았습니다"), "{whole}");
}

#[test]
fn the_old_plugin_is_replaced_and_comes_back() {
    let home = Home::new();
    home.write("old", "");
    let ran = home.done(&format!("{INSTALL} --yes"));
    assert!(ran.stderr.contains("told by claude"), "{}", ran.stderr);
    assert!(!home.path("old").exists());
    assert_eq!(home.status_of("skills"), "OK");
    assert_eq!(home.status_of("style"), "OK");

    let back = "plugins uninstall --agent claude-code --restore-plugin --yes";
    home.done(back);
    assert!(home.path("old").exists());
    assert!(!home.path(".claude/skills/atelier").exists());
    assert_eq!(home.run(back).code, 1);
}

#[test]
fn the_help_tells_what_the_status_cannot_know() {
    let help = Home::new().done("plugins status --help").stdout;
    let help = help.split_whitespace().collect::<Vec<_>>().join(" ");
    for limit in ["managed settings", "another wrong value in the same file"] {
        assert!(help.contains(limit), "{help}");
    }
}

#[test]
fn nothing_changes_without_a_confirmation() {
    let home = Home::new();
    let ran = home.run(INSTALL);
    assert_eq!(ran.code, 1, "{}", ran.stdout);
    assert!(ran.stdout.contains("--yes"));
    home.done(&format!("{INSTALL} --yes --dry-run"));
    assert!(!home.path(".claude/skills").exists());
    assert!(!home.path(".atelier").exists());
}

#[test]
fn two_at_the_same_time_take_turns() {
    let home = Home::new();
    let started: Vec<_> = ["style", "rules", "guard", "push-check"]
        .map(|item| {
            let mut command = home.command(&format!("{INSTALL} --with {item} --yes"));
            command.stdout(Stdio::piped()).stderr(Stdio::piped());
            command.spawn().unwrap()
        })
        .into();
    for child in started {
        let ran = Ran::from(child.wait_with_output().unwrap());
        assert_eq!(ran.code, 0, "{}{}", ran.stdout, ran.stderr);
    }
    let items = &home.record()["agents"]["claude-code"]["items"];
    assert_eq!(items.as_array().unwrap().len(), 4, "{items}");
    home.done("plugins status");
}

/// Set `PLUGIN_TEST_CLAUDE` to the path of `claude` to run it.
#[test]
fn a_real_claude_code_accepts_and_loads_what_is_installed() {
    let Some(claude) = std::env::var_os("PLUGIN_TEST_CLAUDE") else {
        eprintln!("skipped: PLUGIN_TEST_CLAUDE is not set");
        return;
    };
    let home = Home::new();
    let fake = home.path(".local/bin/claude");
    fs::remove_file(&fake).unwrap();
    std::os::unix::fs::symlink(&claude, &fake).unwrap();
    // `claude` may be a script that looks for its interpreter.
    let home = home.with_path(std::env::var_os("PATH").unwrap());
    let items = ["style", "push-check", "model-check"];
    for count in 0..=items.len() {
        let chosen = items[..count].join(",");
        let with = match chosen.is_empty() {
            true => String::new(),
            false => format!(" --with {chosen}"),
        };
        home.done(&format!("{INSTALL}{with} --yes"));
        assert_eq!(home.status_of("skills"), "OK");

        let folder = fs::canonicalize(home.path(".claude/skills/atelier")).unwrap();
        let output = std::process::Command::new(&claude)
            .args(["plugin", "validate"])
            .arg(folder)
            .env("HOME", home.path(""))
            .env_remove("CLAUDE_CONFIG_DIR")
            .current_dir(home.path(""))
            .output()
            .unwrap();
        let told = Ran::from(output);
        assert_eq!(told.code, 0, "{chosen}: {}{}", told.stdout, told.stderr);
    }
}
