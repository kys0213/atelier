//! The guards when git runs but refuses to answer, over the real binary.

mod fake_command;

use fake_command::add_command;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TARGETS: [(&str, &str); 3] = [
    ("write", ""),
    ("commit", "touch a.txt"),
    ("pr", "gh pr create --fill"),
];
const OTHER_OWNER: (&str, &str) = ("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1");
const BROKEN: &str = "[broken\n";

/// `repo` is on `feature`, so that only a refusal can block. `gh` always fails.
struct Machine {
    root: PathBuf,
    env: Vec<(String, String)>,
    _folder: tempfile::TempDir,
}

impl Machine {
    fn new() -> Self {
        let folder = tempfile::TempDir::new().unwrap();
        let root = folder.path().canonicalize().unwrap();
        for dir in ["bin", "home", "plain"] {
            std::fs::create_dir(root.join(dir)).unwrap();
        }
        add_command(&root.join("bin/gh"), "exit 1");
        let mut machine = Machine {
            root,
            env: Vec::new(),
            _folder: folder,
        };
        let path = format!(
            "{}:{}",
            machine.at("bin").display(),
            std::env::var("PATH").unwrap()
        );
        machine.set("PATH", &path);
        machine.set("HOME", machine.at("home").to_str().unwrap());
        machine.set("GIT_CONFIG_NOSYSTEM", "1");
        machine.set(
            "GIT_CONFIG_GLOBAL",
            machine.at("home/.gitconfig").to_str().unwrap(),
        );
        machine.repository("repo");
        machine
    }

    fn with(env: (&str, &str)) -> Self {
        let mut machine = Self::new();
        machine.set(env.0, env.1);
        machine
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn set(&mut self, name: &str, value: &str) {
        self.env.push((name.to_string(), value.to_string()));
    }

    fn variables(&self) -> impl Iterator<Item = (&str, &str)> {
        self.env.iter().map(|(name, value)| (&**name, &**value))
    }

    fn sh(&self, script: &str, folder: &Path) {
        let status = Command::new("/bin/sh")
            .args(["-c", script])
            .env_clear()
            .envs(self.variables().filter(|(name, _)| *name != OTHER_OWNER.0))
            .current_dir(folder)
            .status()
            .unwrap();
        assert!(status.success(), "{script}");
    }

    fn repository(&self, name: &str) {
        std::fs::create_dir_all(self.at(name).join("sub")).unwrap();
        self.sh(
            "git init -q && git checkout -q -b feature && \
             git -c user.name=t -c user.email=t@example.com commit -q --allow-empty -m init && \
             git update-ref refs/remotes/origin/main HEAD",
            &self.at(name),
        );
    }

    fn guard(&self, (target, command): (&str, &str), project: &str) -> Output {
        let project = self.at(project);
        let payload = json!({
            "cwd": project,
            "tool_input": { "file_path": project.join("a.txt"), "command": command },
        });
        assert_cmd::Command::new(env!("CARGO_BIN_EXE_atelier"))
            .env_clear()
            .envs(self.variables())
            .current_dir(&project)
            .args(["git", "guard", target, "--project-dir"])
            .arg(&project)
            .write_stdin(payload.to_string())
            .output()
            .unwrap()
    }

    fn assert_blocked(&self, project: &str, parts: &[&str]) {
        for target in TARGETS {
            let output = self.guard(target, project);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(2), "{target:?}: {output:?}");
            for part in parts.iter().chain(&[
                "git 이 저장소를 읽지 못해",
                "~/.claude/settings.json",
                "hooks.PreToolUse",
            ]) {
                assert!(stderr.contains(part), "{target:?}: no {part:?} in {stderr}");
            }
        }
    }

    fn assert_allowed(&self, project: &str) {
        for target in TARGETS {
            let output = self.guard(target, project);
            assert!(output.status.success(), "{target:?} {project}: {output:?}");
        }
    }
}

/// The command the message tells to paste.
fn suggested_command(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .find_map(|line| line.strip_prefix("  git config "))
        .map(|rest| format!("git config {rest}"))
        .unwrap()
}

#[test]
fn a_healthy_repository_is_judged_by_its_branch() {
    let machine = Machine::new();
    machine.assert_allowed("repo");
    machine.assert_allowed("repo/sub");
    machine.sh("git checkout -q -b main", &machine.at("repo"));
    let output = machine.guard(TARGETS[0], "repo/sub");
    assert!(String::from_utf8_lossy(&output.stderr).contains("[Branch Guard]"));
}

#[test]
fn a_repository_of_another_owner_is_blocked() {
    let machine = Machine::with(OTHER_OWNER);
    let root = machine.at("repo");
    let command = format!(
        "git config --global --add safe.directory '{}'",
        root.display()
    );
    for project in ["repo", "repo/sub"] {
        machine.assert_blocked(project, &["dubious ownership", &command]);
    }
}

#[test]
fn the_suggested_command_registers_only_that_folder() {
    let machine = Machine::with(OTHER_OWNER);
    for name in ["it's a \"repo\" $HOME `x`", "other"] {
        machine.repository(name);
    }
    let name = "it's a \"repo\" $HOME `x`";
    let command = suggested_command(&machine.guard(TARGETS[0], &format!("{name}/sub")));

    machine.sh(&command, &machine.at("plain"));

    machine.assert_allowed(name);
    machine.assert_blocked("other", &["dubious ownership"]);
}

#[test]
fn a_folder_name_that_would_register_more_gets_no_command() {
    let machine = Machine::with(OTHER_OWNER);
    for name in ["*", "new\nline", "red\u{1b}[31m"] {
        machine.repository(name);
        let output = machine.guard(TARGETS[0], name);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2));
        assert!(!stderr.contains("--add safe.directory"), "{stderr}");
        assert!(!stderr.contains('\u{1b}') && !stderr.contains("new\nline"));
    }
}

#[test]
fn a_broken_repository_config_is_blocked() {
    let machine = Machine::new();
    std::fs::write(machine.at("repo/.git/config"), BROKEN).unwrap();
    let root = machine.at("repo").display().to_string();
    for project in ["repo", "repo/sub"] {
        machine.assert_blocked(project, &["bad config line 1 in file .git/config", &root]);
    }
}

#[test]
fn a_broken_global_config_is_blocked_only_in_a_repository() {
    let machine = Machine::new();
    let config = machine.at("home/.gitconfig");
    std::fs::write(&config, BROKEN).unwrap();
    machine.assert_blocked("repo/sub", &["bad config line 1", config.to_str().unwrap()]);
    machine.assert_allowed("plain");
}

#[test]
fn a_worktree_whose_repository_is_gone_is_blocked() {
    let machine = Machine::new();
    machine.sh("git worktree add -q ../wt -b wt", &machine.at("repo"));
    machine.assert_allowed("wt");
    std::fs::rename(machine.at("repo"), machine.at("moved")).unwrap();
    machine.assert_blocked("wt", &["git worktree repair"]);
}

#[test]
fn every_wording_for_a_missing_repository_gets_the_repair_command() {
    for wording in [
        "not a git repository: /gone",
        "gitfile does not point to a valid repository: /wt/.git",
    ] {
        let machine = Machine::new();
        add_command(
            &machine.at("bin/git"),
            &format!("echo 'fatal: {wording}' >&2; exit 128"),
        );
        machine.assert_blocked("repo", &[wording, "git worktree repair"]);
    }
}

#[test]
fn a_repository_git_no_longer_recognizes_is_blocked() {
    let machine = Machine::new();
    std::fs::remove_file(machine.at("repo/.git/HEAD")).unwrap();
    machine.assert_blocked("repo/sub", &["not a git repository (or any"]);
    std::fs::create_dir(machine.at("plain/.git")).unwrap();
    machine.assert_blocked("plain", &["not a git repository (or any"]);
}

#[test]
fn a_repository_reached_through_a_link_is_blocked() {
    let machine = Machine::new();
    std::fs::write(machine.at("repo/.git/config"), BROKEN).unwrap();
    std::os::unix::fs::symlink(machine.at("repo/sub"), machine.at("link")).unwrap();
    machine.assert_blocked("link", &["bad config line 1"]);
}

#[test]
fn a_git_dir_variable_that_leads_nowhere_is_blocked() {
    let machine = Machine::with(("GIT_DIR", "/nonexistent"));
    machine.assert_blocked("plain", &["/nonexistent"]);
}

#[test]
fn a_bare_repository_is_blocked_only_when_git_refuses_it() {
    let mut machine = Machine::new();
    machine.sh("git init -q --bare bare.git", &machine.at(""));
    machine.assert_allowed("bare.git");
    machine.set(OTHER_OWNER.0, OTHER_OWNER.1);
    machine.assert_blocked("bare.git", &["dubious ownership"]);
}

#[test]
fn a_folder_outside_any_repository_is_allowed() {
    Machine::new().assert_allowed("plain");
    Machine::with(OTHER_OWNER).assert_allowed("plain");
}

#[test]
fn a_repository_git_was_told_not_to_look_for_is_outside() {
    let mut machine = Machine::new();
    let root = machine.at("repo").display().to_string();
    machine.set("GIT_CEILING_DIRECTORIES", &root);
    machine.set("LC_ALL", "C.UTF-8");
    machine.set("LANGUAGE", "ko");
    machine.assert_allowed("repo/sub");
}

#[test]
fn an_unknown_refusal_is_blocked_whatever_its_language() {
    let machine = Machine::new();
    add_command(
        &machine.at("bin/git"),
        "[ \"$LC_ALL\" = C ] && echo 'fatal: \x1b[31msome new wording' >&2 || echo 'fatal: 번역' >&2\n\
         exit 128",
    );
    machine.assert_blocked("repo/sub", &["some new wording", "git status"]);
    let output = machine.guard(TARGETS[0], "repo");
    assert!(!output.stderr.contains(&0x1b));
    machine.assert_allowed("plain");
}

#[test]
fn a_refusal_after_the_first_answer_is_blocked() {
    for refused in ["symbolic-ref", "show-ref", "branch", "rev-parse --git-dir"] {
        let machine = Machine::new();
        add_command(
            &machine.at("bin/git"),
            &format!(
                "case \"$*\" in\n\
                 '{refused}'*) echo 'fatal: refused later' >&2; exit 128 ;;\n\
                 'rev-parse --is-inside-work-tree') echo true ;;\n\
                 'rev-parse --git-dir') echo .git ;;\n\
                 show-ref*main) exit 0 ;;\n\
                 branch*) echo feature ;;\n\
                 *) exit 1 ;;\n\
                 esac"
            ),
        );
        let output = machine.guard(TARGETS[0], "repo");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{refused}: {output:?}");
        assert!(stderr.contains("refused later"), "{refused}: {stderr}");
    }
}
