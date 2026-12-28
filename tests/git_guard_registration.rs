//! The hook commands `setup guard` registers, run by the shells that hooks run
//! in, with the installed atelier missing, broken or working.

mod fake_command;

use fake_command::{add_command, write_executable};
use serde_json::{json, Value};
use std::io::Write as _;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const SHELLS: [&str; 2] = ["dash", "bash"];
const SCOPES: [&str; 2] = ["user", "project"];

/// A home folder with a space in its name, and a repository that holds programs
/// named like the ones the hook could start.
struct Machine(tempfile::TempDir);

impl Machine {
    fn new() -> Self {
        let machine = Self(tempfile::TempDir::new().unwrap());
        std::fs::create_dir_all(machine.at("my home/.local/bin")).unwrap();
        std::fs::create_dir(machine.at("repo")).unwrap();
        machine.git(&["init", "-q", "-b", "main"]);
        for name in ["atelier", "sh", "git", "echo", "["] {
            add_command(
                &machine.at("repo").join(name),
                "echo \"$0 $*\" >> \"$HOME/planted\"",
            );
        }
        symlink(env!("CARGO_BIN_EXE_atelier"), machine.installed()).unwrap();
        machine
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.0.path().join(rel)
    }

    fn installed(&self) -> PathBuf {
        self.at("my home/.local/bin/atelier")
    }

    /// Inherits only `PATH`: `CLAUDE_CONFIG_DIR` and `GIT_*` of the developer
    /// would lead out of the test folder.
    fn isolated(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.at("my home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null");
        command
    }

    fn git(&self, args: &[&str]) {
        let status = self
            .isolated("git")
            .args(args)
            .current_dir(self.at("repo"))
            .status()
            .unwrap();
        assert!(status.success());
    }

    fn empty_commit(&self) -> String {
        let output = self
            .isolated("sh")
            .args([
                "-c",
                "git -c user.name=t -c user.email=t@example.com commit-tree -m x \"$(git hash-object -t tree -w /dev/null)\"",
            ])
            .current_dir(self.at("repo"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        text(&output.stdout).trim().to_string()
    }

    fn atelier(&self, args: &[&str]) -> Output {
        self.isolated(self.installed())
            .args(args)
            .current_dir(self.at("repo"))
            .output()
            .unwrap()
    }

    fn setup(&self, scope: &str) -> Value {
        let output = self.atelier(&[
            "git",
            "setup",
            "guard",
            "--project-dir",
            ".",
            "--scope",
            scope,
        ]);
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    /// The write, commit and pr commands registered for `scope`.
    fn commands(&self, scope: &str) -> Vec<String> {
        let project = self.at(if scope == "user" { "my home" } else { "repo" });
        let registered = self.atelier(&[
            "git",
            "hook",
            "register",
            "PreToolUse",
            "Bash",
            "atelier git pr-guard",
            "--timeout",
            "10",
            "--project-dir",
            project.to_str().unwrap(),
        ]);
        assert!(registered.status.success(), "{registered:?}");
        let commands = self.setup(scope)["commands"].clone();
        let commands: Vec<String> = serde_json::from_value(commands).unwrap();
        assert_eq!(commands.len(), 3);
        ["write", "commit", "pr"]
            .map(|target| {
                let call = format!("atelier git guard {target} ");
                commands.iter().find(|c| c.contains(&call)).unwrap().clone()
            })
            .to_vec()
    }

    fn replace_installed(&self, broken: &Broken) {
        let path = self.installed();
        std::fs::remove_file(&path).unwrap();
        match broken {
            Broken::Missing => {}
            Broken::DanglingLink => symlink("/nonexistent/atelier", &path).unwrap(),
            Broken::NoExecuteBit => std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap(),
            Broken::MissingInterpreter => write_executable(&path, "#!/nonexistent/sh\n"),
            Broken::Body(body) => add_command(&path, body),
        }
    }

    fn fire(&self, shell: &str, command: &str) -> Output {
        let payload = json!({
            "cwd": self.at("repo"),
            "tool_input": { "file_path": self.at("repo/a.txt"), "command": "touch a.txt" },
        });
        let mut child = Command::new(find(shell))
            .args(["-c", command])
            .env_clear()
            .env("HOME", self.at("my home"))
            .env("PATH", format!(".:{}", std::env::var("PATH").unwrap()))
            .env("CLAUDE_PROJECT_DIR", self.at("repo"))
            .current_dir(self.at("repo"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // The hook may end without reading its input.
        let _ = child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.to_string().as_bytes());
        let output = child.wait_with_output().unwrap();
        assert!(!self.at("my home/planted").exists(), "{shell}: {command}");
        output
    }
}

enum Broken {
    Missing,
    DanglingLink,
    NoExecuteBit,
    MissingInterpreter,
    Body(&'static str),
}

const FAILURES: [Broken; 6] = [
    Broken::DanglingLink,
    Broken::NoExecuteBit,
    Broken::MissingInterpreter,
    Broken::Body("exit 101"),
    Broken::Body("exit 1"),
    Broken::Body("kill -9 $$"),
];

fn find(shell: &str) -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join(shell))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("{shell} is needed for this test"))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn assert_blocked_with_a_way_out(output: &Output, scope: &str) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(text(&output.stdout), "");
    let message = text(&output.stderr);
    let file = match scope {
        "user" => "~/.claude/settings.json",
        _ => "이 저장소의 .claude/settings.json",
    };
    for part in [
        "[atelier guard] ~/.local/bin/atelier 를 실행하지 못해 막았습니다",
        "Claude 밖의 터미널",
        "https://github.com/kys0213/atelier",
        "편집기로",
        file,
        "hooks.PreToolUse",
        "atelier git guard 가 든 항목을 지워 guard 를 끄세요",
    ] {
        assert!(message.contains(part), "{scope}: no {part:?} in {message}");
    }
    assert_eq!(message.contains("CLAUDE_CONFIG_DIR"), scope == "user");
}

#[test]
fn an_installed_atelier_that_fails_blocks_in_both_scopes() {
    for scope in SCOPES {
        let machine = Machine::new();
        let commands = machine.commands(scope);
        for failure in FAILURES {
            machine.replace_installed(&failure);
            for shell in SHELLS {
                for command in &commands {
                    assert_blocked_with_a_way_out(&machine.fire(shell, command), scope);
                }
            }
        }
    }
}

#[test]
fn an_argument_that_the_installed_atelier_does_not_know_blocks_in_both_scopes() {
    for scope in SCOPES {
        let machine = Machine::new();
        for command in machine.commands(scope) {
            let changed = command.replacen(" || {", " --no-such-option || {", 1);
            assert_ne!(changed, command);
            for shell in SHELLS {
                let output = machine.fire(shell, &changed);
                assert_blocked_with_a_way_out(&output, scope);
                let message = text(&output.stderr);
                assert!(message.contains("--no-such-option"), "{message}");
                assert!(message.contains("검사하지 않았습니다"), "{message}");
            }
        }
    }
}

#[test]
fn a_missing_atelier_blocks_for_the_user_and_warns_for_the_project() {
    let machine = Machine::new();
    let [user, project] = SCOPES.map(|scope| machine.commands(scope));
    machine.replace_installed(&Broken::Missing);
    for shell in SHELLS {
        for command in &user {
            assert_blocked_with_a_way_out(&machine.fire(shell, command), "user");
        }
        for command in &project {
            let output = machine.fire(shell, command);
            assert!(output.status.success(), "{output:?}");
            assert_eq!(text(&output.stderr), "");
            let warning: Value = serde_json::from_slice(&output.stdout).unwrap();
            let message = warning["systemMessage"].as_str().unwrap();
            assert!(
                message.contains("~/.local/bin/atelier 가 없어서"),
                "{message}"
            );
            assert!(message.contains("https://github.com/kys0213/atelier"));
            assert_eq!(warning.as_object().unwrap().len(), 1);
        }
    }
}

#[test]
fn a_block_of_the_guard_shows_only_its_own_reason() {
    for scope in SCOPES {
        let machine = Machine::new();
        let commands = machine.commands(scope);
        machine.replace_installed(&Broken::Body("echo 'the reason' >&2; exit 2"));
        for shell in SHELLS {
            for command in &commands {
                let output = machine.fire(shell, command);
                assert_eq!(output.status.code(), Some(2));
                assert_eq!(text(&output.stderr), "the reason\n");
            }
        }
    }
}

#[test]
fn an_answer_of_the_guard_reaches_claude_code_unchanged() {
    for scope in SCOPES {
        let machine = Machine::new();
        let commands = machine.commands(scope);
        machine.replace_installed(&Broken::Body("cat >/dev/null; printf '%s|' \"$@\""));
        for shell in SHELLS {
            for (command, target) in commands.iter().zip(["write", "commit", "pr"]) {
                let output = machine.fire(shell, command);
                assert!(output.status.success(), "{output:?}");
                let args = text(&output.stdout);
                assert!(args.starts_with(&format!("git|guard|{target}|")), "{args}");
                let project = format!("--project-dir|{}|", machine.at("repo").display());
                assert_eq!(args.contains(&project), target != "pr", "{args}");
            }
        }
    }
}

#[test]
fn the_real_guard_blocks_the_default_branch_and_allows_another() {
    for scope in SCOPES {
        let machine = Machine::new();
        let commands = machine.commands(scope);
        machine.git(&[
            "update-ref",
            "refs/remotes/origin/main",
            &machine.empty_commit(),
        ]);
        for (branch, code) in [("main", 2), ("feature", 0)] {
            machine.git(&["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")]);
            for shell in SHELLS {
                for command in &commands[..2] {
                    let output = machine.fire(shell, command);
                    assert_eq!(output.status.code(), Some(code), "{output:?}");
                    assert!(!text(&output.stderr).contains("실행하지 못해"));
                }
            }
        }
    }
}

#[test]
fn every_registration_blocks_on_a_timeout() {
    for scope in SCOPES {
        let machine = Machine::new();
        machine.commands(scope);
        let folder = if scope == "user" { "my home" } else { "repo" };
        let settings = std::fs::read(machine.at(folder).join(".claude/settings.json")).unwrap();
        let settings: Value = serde_json::from_slice(&settings).unwrap();
        let groups = settings["hooks"]["PreToolUse"].as_array().unwrap();
        let hooks: Vec<&Value> = groups
            .iter()
            .flat_map(|group| group["hooks"].as_array().unwrap())
            .collect();
        assert_eq!(hooks.len(), 3);
        assert!(hooks.iter().all(|hook| hook["onFailure"] == "block"));
    }
}

#[test]
fn a_registration_can_be_taken_back_with_the_reported_entry() {
    let machine = Machine::new();
    let settings = machine.at("repo/.claude/settings.json");
    std::fs::create_dir(settings.parent().unwrap()).unwrap();
    let old = "atelier git guard commit --opaque-exec ask";
    let before = json!({ "hooks": { "PreToolUse": [
        { "matcher": "Bash", "hooks": [{ "type": "command", "command": old, "timeout": 7 }] }
    ] } });
    std::fs::write(&settings, format!("{before:#}\n")).unwrap();
    let update = [
        "git",
        "setup",
        "guard",
        "--project-dir",
        ".",
        "--scope",
        "project",
        "--existing-only",
    ];
    let output = machine.atelier(&update);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let change = &report["changes"][0];
    assert_eq!(
        change["before"],
        before["hooks"]["PreToolUse"][0]["hooks"][0]
    );

    let new = change["after"]["command"].as_str().unwrap();
    for args in [
        vec!["git", "hook", "unregister", "PreToolUse", new],
        vec![
            "git",
            "hook",
            "register",
            "PreToolUse",
            "Bash",
            old,
            "--timeout",
            "7",
        ],
    ] {
        assert!(machine.atelier(&args).status.success());
    }
    assert_eq!(
        std::fs::read_to_string(&settings).unwrap(),
        format!("{before:#}\n")
    );
}

#[test]
fn a_setup_without_an_installed_atelier_changes_nothing() {
    for broken in [
        Broken::Missing,
        Broken::NoExecuteBit,
        Broken::Body("exit 1"),
    ] {
        let machine = Machine::new();
        machine.replace_installed(&broken);
        for scope in SCOPES {
            let output = machine
                .isolated(env!("CARGO_BIN_EXE_atelier"))
                .args([
                    "git",
                    "setup",
                    "guard",
                    "--project-dir",
                    ".",
                    "--scope",
                    scope,
                ])
                .current_dir(machine.at("repo"))
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            assert!(text(&output.stderr).contains("설치"));
        }
        assert!(!machine.at("my home/.claude").exists());
        assert!(!machine.at("repo/.claude").exists());
    }
}
