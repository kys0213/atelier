//! Where `setup guard` writes, and what it leaves alone, over the real binary.

mod fake_command;

use fake_command::add_command;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// `repo` is a clone whose remote has `trunk` as its default branch. `gh` prints
/// what is in `gh-branch` and fails without that file.
struct Machine {
    root: PathBuf,
    env: Vec<(String, String)>,
    _folder: tempfile::TempDir,
}

struct Outcome {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Outcome {
    fn json(&self) -> Value {
        serde_json::from_str(&self.stdout).unwrap_or_else(|_| panic!("no JSON: {}", self.stderr))
    }

    fn assert_refused(&self, parts: &[&str]) {
        assert_eq!(
            (self.code, self.stdout.as_str()),
            (1, ""),
            "{}",
            self.stderr
        );
        for part in parts {
            assert!(self.stderr.contains(part), "no {part:?} in {}", self.stderr);
        }
    }
}

impl Machine {
    fn new() -> Self {
        let folder = tempfile::TempDir::new().unwrap();
        let root = folder.path().canonicalize().unwrap();
        for dir in ["bin", "home/.local/bin", "plain"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let atelier = root.join("home/.local/bin/atelier");
        symlink(env!("CARGO_BIN_EXE_atelier"), atelier).unwrap();
        let gh = format!("cat '{}'", root.join("gh-branch").display());
        add_command(&root.join("bin/gh"), &gh);
        let machine = Machine {
            root,
            env: Vec::new(),
            _folder: folder,
        };
        machine.sh(
            "git init -q -b trunk source && cd source && \
             git -c user.name=t -c user.email=t@example.com commit -q --allow-empty -m init && \
             cd .. && git clone -q source repo && git -C repo remote set-head origin --delete && \
             mkdir -p repo/sub/deep",
            ".",
        );
        machine
    }

    fn with(name: &str, value: impl AsRef<Path>) -> Self {
        let mut machine = Self::new();
        let value = value.as_ref().to_str().unwrap().to_string();
        machine.env.push((name.to_string(), value));
        machine
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    /// Nothing is inherited: a variable of the developer, such as
    /// `CLAUDE_CONFIG_DIR` or `GIT_DIR`, would lead out of the test folder.
    fn isolated(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let path = std::env::var("PATH").unwrap();
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("HOME", self.at("home"))
            .env("PATH", format!("{}:{path}", self.at("bin").display()))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null");
        command
    }

    fn sh(&self, script: &str, folder: &str) {
        let status = self
            .isolated("/bin/sh")
            .args(["-c", script])
            .current_dir(self.at(folder))
            .status()
            .unwrap();
        assert!(status.success(), "{script}");
    }

    fn setup(&self, project: &str, args: &[&str]) -> Outcome {
        let Output {
            status,
            stdout,
            stderr,
        } = self
            .isolated(env!("CARGO_BIN_EXE_atelier"))
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .current_dir(self.at("plain"))
            .args(["git", "setup", "guard", "--project-dir"])
            .arg(self.at(project))
            .args(args)
            .output()
            .unwrap();
        Outcome {
            code: status.code().unwrap(),
            stdout: String::from_utf8(stdout).unwrap(),
            stderr: String::from_utf8(stderr).unwrap(),
        }
    }

    /// Registers `commands` for `Write|Edit` in the settings file at `rel`.
    fn register(&self, rel: &str, commands: &[&str]) {
        let hooks: Vec<Value> = commands
            .iter()
            .map(|command| json!({ "type": "command", "command": command }))
            .collect();
        let settings =
            json!({ "hooks": { "PreToolUse": [{ "matcher": "Write|Edit", "hooks": hooks }] } });
        std::fs::create_dir_all(self.at(rel).parent().unwrap()).unwrap();
        std::fs::write(self.at(rel), settings.to_string()).unwrap();
    }

    fn commands(&self, rel: &str) -> Vec<String> {
        let settings = std::fs::read(self.at(rel)).unwrap();
        let settings: Value = serde_json::from_slice(&settings).unwrap();
        let groups = settings["hooks"]["PreToolUse"].as_array().unwrap();
        groups
            .iter()
            .flat_map(|group| group["hooks"].as_array().unwrap())
            .map(|hook| hook["command"].as_str().unwrap().to_string())
            .collect()
    }

    /// Every file below the test folder with its content, and every link.
    fn snapshot(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn visit(folder: &Path, found: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_symlink() {
                    found.insert(path, b"link".to_vec());
                } else if path.is_dir() {
                    found.insert(path.clone(), b"folder".to_vec());
                    visit(&path, found);
                } else {
                    let content = std::fs::read(&path).unwrap();
                    found.insert(path, content);
                }
            }
        }
        let mut found = BTreeMap::new();
        visit(&self.root, &mut found);
        found
    }
}

const PROJECT: [&str; 2] = ["--scope", "project"];
const USER: [&str; 2] = ["--scope", "user"];

fn and<'a>(scope: [&'a str; 2], more: &[&'a str]) -> Vec<&'a str> {
    [&scope, more].concat()
}

// ---- a folder below the top of a repository ----

#[test]
fn a_project_registration_below_the_top_is_refused_before_anything_changes() {
    let machine = Machine::new();
    machine.sh("git init -q sub/deep/own && mkdir sub/deep/own/in", "repo");
    symlink(machine.at("repo/sub"), machine.at("link-to-sub")).unwrap();
    let before = machine.snapshot();
    for (folder, top) in [
        ("repo/sub", "repo"),
        ("repo/sub/deep", "repo"),
        ("repo/sub/missing", "repo"),
        ("link-to-sub", "repo"),
        ("repo/sub/deep/own/in", "repo/sub/deep/own"),
    ] {
        let top = format!("{}\n", machine.at(top).display());
        for more in [&[][..], &["--dry-run"]] {
            machine.setup(folder, &and(PROJECT, more)).assert_refused(&[
                &top,
                "--scope user",
                "--project-dir",
            ]);
        }
    }
    assert_eq!(machine.snapshot(), before);
}

#[test]
fn the_top_of_any_checkout_and_a_plain_folder_are_registered() {
    let machine = Machine::new();
    machine.sh(
        "git worktree add -q ../worktree && \
         git -c protocol.file.allow=always submodule --quiet add ../source module && \
         ln -s \"$PWD\" ../link-to-top && ln -s \"$PWD/../plain\" sub/link-out",
        "repo",
    );
    for folder in [
        "repo",
        "repo/",
        "repo/sub/..",
        "worktree",
        "repo/module",
        "link-to-top",
        "plain",
        "repo/sub/link-out",
    ] {
        let settings = machine.at(folder).join(".claude/settings.json");
        let _ = std::fs::remove_file(&settings);
        let done = machine.setup(folder, &PROJECT);
        assert_eq!(done.code, 0, "{folder}: {}", done.stderr);
        assert!(settings.is_file(), "{folder}");
        let written = std::fs::read(&settings).unwrap();
        assert_eq!(machine.setup(folder, &PROJECT).json()["changes"], json!([]));
        assert_eq!(std::fs::read(&settings).unwrap(), written, "{folder}");
    }
}

#[test]
fn below_the_top_an_update_and_the_user_scope_still_work() {
    let machine = Machine::new();
    machine.register(
        "repo/sub/.claude/settings.json",
        &["atelier git guard write"],
    );
    let updated = machine.setup("repo/sub", &and(PROJECT, &["--existing-only"]));
    assert_eq!(updated.code, 0, "{}", updated.stderr);
    assert_eq!(updated.json()["changes"].as_array().unwrap().len(), 1);

    let user = machine.setup("repo/sub", &USER);
    assert_eq!(user.code, 0, "{}", user.stderr);
    assert_eq!(machine.commands("home/.claude/settings.json").len(), 2);
}

// ---- CLAUDE_CONFIG_DIR ----

#[test]
fn the_user_scope_follows_an_absolute_config_folder() {
    for ending in ["", "/"] {
        let mut machine = Machine::new();
        let folder = format!("{}{ending}", machine.at("my config").display());
        machine.env.push(("CLAUDE_CONFIG_DIR".into(), folder));
        let settings = machine.at("my config/settings.json");

        let planned = machine.setup("repo", &and(USER, &["--dry-run"]));
        assert_eq!(planned.json()["settingsPath"], settings.to_str().unwrap());
        assert!(!machine.at("my config").exists());

        let done = machine.setup("repo", &USER);
        assert_eq!(done.json()["settingsPath"], settings.to_str().unwrap());
        assert_eq!(machine.commands("my config/settings.json").len(), 2);
        let written = std::fs::read(&settings).unwrap();
        assert_eq!(machine.setup("repo", &USER).json()["changes"], json!([]));
        assert_eq!(std::fs::read(&settings).unwrap(), written);
        assert!(!machine.at("home/.claude").exists());
        assert!(!machine.at("repo/.claude").exists());
    }
}

#[test]
fn an_empty_config_folder_means_the_usual_one() {
    let machine = Machine::with("CLAUDE_CONFIG_DIR", "");
    let done = machine.setup("repo", &USER);
    let settings = machine.at("home/.claude/settings.json");
    assert_eq!(done.json()["settingsPath"], settings.to_str().unwrap());
    assert_eq!(machine.commands("home/.claude/settings.json").len(), 2);
}

#[test]
fn a_relative_config_folder_is_refused_for_the_user_scope_only() {
    for value in ["config", "./config", "~/config"] {
        let machine = Machine::with("CLAUDE_CONFIG_DIR", value);
        let before = machine.snapshot();
        for more in [&[][..], &["--dry-run"], &["--existing-only"]] {
            machine
                .setup("repo", &and(USER, more))
                .assert_refused(&["CLAUDE_CONFIG_DIR", value]);
        }
        assert_eq!(machine.snapshot(), before);

        let project = machine.setup("repo", &PROJECT);
        assert_eq!(project.code, 0, "{}", project.stderr);
        let elsewhere = &project.json()["elsewhere"];
        let error = elsewhere[0]["error"].as_str().unwrap();
        assert!(error.contains("CLAUDE_CONFIG_DIR"), "{elsewhere}");
    }
}

#[test]
fn guards_left_in_the_usual_folder_are_told_and_kept() {
    let machine = Machine::new();
    assert_eq!(machine.setup("repo", &USER).code, 0);
    let left = std::fs::read(machine.at("home/.claude/settings.json")).unwrap();
    let commands = machine.commands("home/.claude/settings.json");

    let mut moved = machine;
    let config = moved.at("config").display().to_string();
    moved.env.push(("CLAUDE_CONFIG_DIR".into(), config));
    for scope in [USER, PROJECT] {
        for more in [&["--dry-run"][..], &["--existing-only"], &[]] {
            let out = moved.setup("repo", &and(scope, more)).json();
            let usual = moved.at("home/.claude/settings.json");
            assert_eq!(
                out["elsewhere"],
                json!([{ "settingsPath": usual, "commands": commands }]),
                "{scope:?} {more:?}"
            );
        }
    }
    let kept = std::fs::read(moved.at("home/.claude/settings.json")).unwrap();
    assert_eq!(kept, left);
}

#[test]
fn the_usual_folder_under_another_name_is_not_another_file() {
    for link in ["config", "home/.claude"] {
        let machine = Machine::with("CLAUDE_CONFIG_DIR", "");
        let real = machine.at(if link == "config" {
            "home/.claude"
        } else {
            "config"
        });
        std::fs::create_dir_all(&real).unwrap();
        symlink(&real, machine.at(link)).unwrap();
        let mut machine = machine;
        machine.env[0].1 = machine.at("config").display().to_string();
        assert_eq!(machine.setup("repo", &USER).code, 0);
        let again = machine.setup("repo", &USER).json();
        assert_eq!(
            (&again["changes"], &again["elsewhere"]),
            (&json!([]), &json!([]))
        );
    }
}
