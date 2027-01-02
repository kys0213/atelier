//! The guards with the input of a Codex hook, over the real binary.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

/// Repositories named after the branch they are on.
struct Machine {
    root: PathBuf,
    _folder: TempDir,
}

impl Machine {
    fn new() -> Self {
        let folder = TempDir::new().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let machine = Machine {
            root,
            _folder: folder,
        };
        for name in ["home", "plain"] {
            std::fs::create_dir(machine.at(name)).unwrap();
        }
        for branch in ["main", "work"] {
            std::fs::create_dir_all(machine.at(branch).join("sub")).unwrap();
            let script = format!(
                "git init -q && git checkout -q -b {branch} && \
                 git -c user.name=t -c user.email=t@example.com commit -q --allow-empty -m init && \
                 git update-ref refs/remotes/origin/main HEAD"
            );
            let mut shell = machine.command("/bin/sh", branch);
            assert!(shell.args(["-c", &script]).status().unwrap().success());
        }
        machine
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn command(&self, program: &str, folder: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.at("home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.at("home/.gitconfig"))
            .current_dir(self.at(folder));
        command
    }

    /// The hook starts in the folder of the session.
    fn guard(&self, session: &str, arguments: &[&str], input: &str) -> Output {
        let command = self.command(env!("CARGO_BIN_EXE_atelier"), session);
        assert_cmd::Command::from_std(command)
            .args(["git", "guard"])
            .args(arguments)
            .args(["--project-dir", "."])
            .write_stdin(input)
            .output()
            .unwrap()
    }

    fn write(&self, session: &str, cwd: &str, patch: &str) -> Output {
        let input = self.input(cwd, patch);
        self.guard(session, &WRITE, &input.to_string())
    }

    fn run(&self, session: &str, cwd: &str, command: &str) -> Output {
        let input = self.input(cwd, command);
        self.guard(session, &COMMIT, &input.to_string())
    }

    fn input(&self, cwd: &str, command: &str) -> Value {
        json!({
            "cwd": self.at(cwd),
            "hook_event_name": "PreToolUse",
            "tool_input": { "command": command },
        })
    }
}

const WRITE: [&str; 3] = ["write", "--input", "codex"];
const COMMIT: [&str; 3] = ["commit", "--input", "codex"];

fn patch(lines: &str) -> String {
    format!("*** Begin Patch\n{lines}\n*** End Patch\n")
}

#[track_caller]
fn assert_allowed(output: &Output) {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
}

/// Gives back what Codex shows.
#[track_caller]
fn blocked(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let reason = String::from_utf8(output.stderr.clone()).unwrap();
    assert!(!reason.trim().is_empty());
    reason
}

#[test]
fn a_patch_is_judged_by_the_branch() {
    let machine = Machine::new();
    for lines in [
        "*** Add File: a.txt\n+hi",
        "*** Update File: a.txt\n@@\n-a\n+b",
        "*** Delete File: a.txt",
        "  *** Add File: a.txt  \n+hi",
        "*** Environment ID: local\n*** Add File: a.txt\n+hi",
    ] {
        assert_allowed(&machine.write("work", "work", &patch(lines)));
        let reason = blocked(&machine.write("main", "main", &patch(lines)));
        assert!(reason.contains("[Branch Guard]"), "{reason}");
        assert!(reason.contains("a.txt"), "{reason}");
    }
}

#[test]
fn every_file_of_a_patch_counts() {
    let machine = Machine::new();
    let other = machine.at("main/b.txt");
    let other = other.display();
    for lines in [
        format!("*** Add File: a.txt\n+hi\n*** Add File: {other}\n+hi"),
        "*** Add File: a.txt\n+hi\n*** Delete File: ../main/b.txt".to_string(),
        "*** Update File: a.txt\n*** Move to: ../main/b.txt\n@@\n-a\n+b".to_string(),
        "*** Update File: ../main/b.txt\n*** Move to: a.txt\n@@\n-a\n+b".to_string(),
    ] {
        let reason = blocked(&machine.write("work", "work", &patch(&lines)));
        assert!(reason.contains("main/b.txt"), "{lines}: {reason}");
    }
}

#[test]
fn what_a_patch_writes_is_not_a_file() {
    let machine = Machine::new();
    let lines = "*** Update File: notes.md\n@@\n+*** Add File: ../main/b.txt\n-*** Delete File: ../main/c.txt";
    assert_allowed(&machine.write("work", "work", &patch(lines)));
}

#[test]
fn a_relative_path_starts_from_the_folder_of_the_call() {
    let machine = Machine::new();
    let lines = patch("*** Add File: a.txt\n+hi");
    blocked(&machine.write("work", "main/sub", &lines));
    assert_allowed(&machine.write("main", "work/sub", &lines));
    assert_allowed(&machine.write("main", "plain", &lines));
}

#[test]
fn a_patch_cannot_change_the_hooks_of_git() {
    let machine = Machine::new();
    let lines = "*** Add File: a.txt\n+hi\n*** Add File: .git/hooks/pre-commit\n+exit 0";
    let reason = blocked(&machine.write("work", "work", &patch(lines)));
    assert!(reason.contains("[Hook Guard]"), "{reason}");
}

#[test]
fn a_command_is_judged_by_the_folder_it_runs_in() {
    let machine = Machine::new();
    for command in ["git commit -m x", "touch a.txt", "python3 s.py"] {
        assert_allowed(&machine.run("work", "work", command));
        blocked(&machine.run("main", "main", command));
        blocked(&machine.run("work", "main", command));
    }
    assert_allowed(&machine.run("main", "main", "git status"));
    assert_allowed(&machine.run("main", "main", ""));
    blocked(&machine.run("work", "work", "git commit --no-verify -m x"));
}

#[test]
fn an_input_that_cannot_be_read_is_blocked() {
    let machine = Machine::new();
    let good = patch("*** Add File: a.txt\n+hi");
    let without = |change: fn(&mut Value)| {
        let mut input = machine.input("work", &good);
        change(&mut input);
        input.to_string()
    };
    let for_both = [
        String::new(),
        "not json".to_string(),
        "[]".to_string(),
        without(|input| input["cwd"] = Value::Null),
        without(|input| input["cwd"] = json!("work")),
        without(|input| input["tool_input"] = json!({ "file_path": "a.txt" })),
        without(|input| input["tool_input"]["command"] = json!(["a"])),
        without(|input| input["tool_target_is_remote"] = json!("yes")),
    ];
    for input in &for_both {
        for arguments in [WRITE, COMMIT] {
            let reason = blocked(&machine.guard("work", &arguments, input));
            assert!(reason.contains("--without guard"), "{input}: {reason}");
        }
    }
    for lines in [
        "",
        "*** Copy File: a.txt",
        "*** Add File: a.txt\n+hi\n*** Link to: b.txt",
    ] {
        blocked(&machine.write("work", "work", &patch(lines)));
    }
    blocked(&machine.write("work", "work", ""));
}

#[test]
fn a_change_on_another_computer_is_blocked() {
    let machine = Machine::new();
    let on = |is_remote: bool, command: &str| {
        let mut input = machine.input("work", command);
        input["tool_target_is_remote"] = json!(is_remote);
        input.to_string()
    };
    let lines = patch("*** Add File: a.txt\n+hi");
    assert_allowed(&machine.guard("work", &WRITE, &on(false, &lines)));
    let reason = blocked(&machine.guard("work", &WRITE, &on(true, &lines)));
    assert!(reason.contains("원격"), "{reason}");

    assert_allowed(&machine.guard("work", &COMMIT, &on(true, "git status")));
    for command in ["git commit -m x", "python3 s.py"] {
        assert_allowed(&machine.guard("work", &COMMIT, &on(false, command)));
        let reason = blocked(&machine.guard("work", &COMMIT, &on(true, command)));
        assert!(reason.contains("원격"), "{reason}");
    }
}

#[test]
fn a_repository_git_refuses_is_told_for_codex() {
    let machine = Machine::new();
    std::fs::write(machine.at("work/.git/config"), "[broken\n").unwrap();
    for output in [
        machine.write("work", "work", &patch("*** Add File: a.txt\n+hi")),
        machine.run("work", "work", "touch a.txt"),
    ] {
        let reason = blocked(&output);
        assert!(reason.contains("atelier plugins install --agent codex --without guard"));
        assert!(!reason.contains("Claude"), "{reason}");
        assert!(!reason.contains(".claude"), "{reason}");
    }
}

#[test]
fn wrong_arguments_are_not_a_decision() {
    let machine = Machine::new();
    let input = machine.input("main", &patch("*** Add File: a.txt\n+hi"));
    for arguments in [
        &["write", "--input", "other"][..],
        &["write", "--input"],
        &["pr", "--input", "codex"],
        &["commit", "--input", "codex", "--opaque-exec", "ask"],
    ] {
        let output = machine.guard("main", arguments, &input.to_string());
        assert_eq!(output.status.code(), Some(1), "{arguments:?}: {output:?}");
    }
}

#[test]
fn the_input_of_claude_code_is_read_as_before() {
    let machine = Machine::new();
    let lines = patch("*** Add File: a.txt\n+hi");
    let input = machine.input("work", &lines).to_string();
    assert_allowed(&machine.guard("work", &["write"], &input));
    assert_allowed(&machine.guard("work", &["write"], "not json"));
    assert_allowed(&machine.guard("main", &["commit"], "not json"));
    let file = json!({ "tool_input": { "file_path": Path::new("a.txt") } });
    blocked(&machine.guard("main", &["write"], &file.to_string()));
}
