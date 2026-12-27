//! The guards when `git` gives no answer, over the real binary.

mod fake_command;

use fake_command::add_command;
use serde_json::json;
use std::path::PathBuf;
use std::process::Output;

struct Machine(tempfile::TempDir);

impl Machine {
    fn new() -> Self {
        let machine = Self(tempfile::TempDir::new().unwrap());
        for dir in ["repo/.git", "folder", "bin", "home"] {
            std::fs::create_dir_all(machine.at(dir)).unwrap();
        }
        machine
    }

    fn with_git(body: &str) -> Self {
        let machine = Self::new();
        add_command(&machine.at("bin/git"), body);
        machine
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.0.path().join(rel)
    }

    fn guard(&self, target: &str, project: &str, path: &str) -> Output {
        let project = self.at(project);
        let payload = json!({
            "cwd": project,
            "tool_input": { "file_path": project.join("a.txt"), "command": COMMANDS[target_index(target)] },
        });
        let mut command = assert_cmd::Command::new(env!("CARGO_BIN_EXE_atelier"));
        command
            .env_clear()
            .env("HOME", self.at("home"))
            .env("PATH", path)
            .args(["git", "guard", target, "--project-dir"])
            .arg(&project)
            .write_stdin(payload.to_string());
        if project.exists() {
            command.current_dir(&project);
        }
        command.output().unwrap()
    }

    fn bin(&self) -> String {
        self.at("bin").display().to_string()
    }
}

const TARGETS: [&str; 3] = ["write", "commit", "pr"];
const COMMANDS: [&str; 3] = ["", "touch a.txt", "gh pr create --fill"];

fn target_index(target: &str) -> usize {
    TARGETS.iter().position(|t| *t == target).unwrap()
}

fn assert_blocked(output: &Output, why: &str, case: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{case}: {output:?}");
    for part in [
        "git 을 실행하지 못해",
        why,
        "Claude 밖의 터미널",
        "~/.claude/settings.json",
        "CLAUDE_CONFIG_DIR",
        ".claude/settings.json",
        "hooks.PreToolUse",
        "atelier git guard",
    ] {
        assert!(stderr.contains(part), "{case}: no {part:?} in {stderr}");
    }
}

#[test]
fn every_guard_blocks_when_git_cannot_be_found() {
    let machine = Machine::new();
    for target in TARGETS {
        for (path, why) in [
            (machine.bin(), "`git` not found"),
            (".:bin".to_string(), "PATH has no absolute entry"),
        ] {
            assert_blocked(&machine.guard(target, "repo", &path), why, target);
        }
    }
}

#[test]
fn every_guard_blocks_when_git_has_no_execute_permission() {
    let machine = Machine::new();
    std::fs::write(machine.at("bin/git"), "#!/bin/sh\nexit 0\n").unwrap();
    for target in TARGETS {
        let output = machine.guard(target, "repo", &machine.bin());
        assert_blocked(&output, "`git` not found", target);
    }
}

#[test]
fn every_guard_blocks_when_git_starts_but_gives_no_answer() {
    for (body, why) in [
        ("kill -9 $$", "신호"),
        (
            "echo 'xcrun: error: no developer tools' >&2; exit 1",
            "xcrun: error",
        ),
        ("exit 126", "126"),
        ("exit 127", "127"),
    ] {
        let machine = Machine::with_git(body);
        for target in TARGETS {
            let output = machine.guard(target, "repo", &machine.bin());
            assert_blocked(&output, why, &format!("{target} {body}"));
        }
    }
}

fn git_without_show_current(version: &str) -> Machine {
    Machine::with_git(&format!(
        "case \"$*\" in\n\
         --version) {version} ;;\n\
         branch*) echo \"error: unknown option 'show-current'\" >&2\n\
         echo 'usage: git branch [<options>]' >&2; exit 129 ;;\n\
         'rev-parse --git-dir') echo .git ;;\n\
         *) exit 0 ;;\n\
         esac"
    ))
}

#[test]
fn a_git_that_is_too_old_is_named_with_the_version_to_reach() {
    for version in ["2.20.4", "1.8.3.1", "2.21.0 (Apple Git-122)"] {
        let machine = git_without_show_current(&format!("echo 'git version {version}'"));
        let output = machine.guard("write", "repo", &machine.bin());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        for part in [version, "2.22 이상으로 올리세요", "hooks.PreToolUse"] {
            assert!(stderr.contains(part), "no {part:?} in {stderr}");
        }
        assert!(!stderr.contains("usage:"), "{stderr}");
    }
}

#[test]
fn a_usage_error_of_another_git_is_not_called_too_old() {
    for version in [
        "echo 'git version 2.22.0'",
        "echo 'git version 3.0.1'",
        "echo what",
        "exit 1",
    ] {
        let machine = git_without_show_current(version);
        let output = machine.guard("write", "repo", &machine.bin());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(stderr.contains("unknown option 'show-current'"), "{stderr}");
        assert!(stderr.contains("2.22 이상이 필요"), "{version}: {stderr}");
        assert!(!stderr.contains("올리세요") && !stderr.contains("usage:"));
    }
}

#[test]
fn a_git_killed_after_the_first_answer_blocks() {
    for killed in ["symbolic-ref", "show-ref", "branch", "rev-parse --git-dir"] {
        let machine = Machine::with_git(&format!(
            "case \"$*\" in\n\
             '{killed}'*) kill -9 $$ ;;\n\
             'rev-parse --is-inside-work-tree') echo true ;;\n\
             'rev-parse --git-dir') echo .git ;;\n\
             show-ref*main) exit 0 ;;\n\
             branch*) echo feature ;;\n\
             *) exit 1 ;;\n\
             esac"
        ));
        let output = machine.guard("write", "repo", &machine.bin());
        assert_blocked(&output, "신호", killed);
    }
}

#[test]
fn a_folder_outside_any_repository_is_allowed_without_git() {
    let machine = Machine::new();
    for target in TARGETS {
        let output = machine.guard(target, "folder", &machine.bin());
        assert!(output.status.success(), "{target}: {output:?}");
    }
}

#[test]
fn a_deleted_project_folder_is_allowed() {
    let machine = Machine::with_git("exit 128");
    let output = machine.guard("write", "repo/deleted", &machine.bin());
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_command_other_than_gh_pr_create_starts_neither_git_nor_gh() {
    let record = "echo \"$0 $*\" >> \"$HOME/started\"; kill -9 $$";
    let machine = Machine::with_git(record);
    add_command(&machine.at("bin/gh"), record);
    for command in ["git status", "gh pr view", "cargo test", ""] {
        let payload = json!({ "tool_input": { "command": command } });
        for args in [["git", "guard", "pr"].as_slice(), &["git", "pr-guard"]] {
            assert_cmd::Command::new(env!("CARGO_BIN_EXE_atelier"))
                .env_clear()
                .env("HOME", machine.at("home"))
                .env("PATH", machine.bin())
                .current_dir(machine.at("repo"))
                .args(args)
                .write_stdin(payload.to_string())
                .assert()
                .code(0);
        }
    }
    assert!(!machine.at("home/started").exists());
}

#[test]
fn the_pr_guard_asks_git_before_gh() {
    let machine = Machine::with_git("kill -9 $$");
    add_command(&machine.at("bin/gh"), "echo ran > \"$HOME/started\"");
    let output = machine.guard("pr", "repo", &machine.bin());
    assert_blocked(&output, "신호", "pr");
    assert!(!machine.at("home/started").exists());
}
