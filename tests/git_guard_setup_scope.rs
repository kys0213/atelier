//! Where `setup guard` writes, and what it leaves alone, over the real binary.

mod fake_command;

use fake_command::add_command;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const OWN_ARGS: &str = r#"--project-dir "${CLAUDE_PROJECT_DIR:-.}""#;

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
        let project = self.at(project).display().to_string();
        let command = ["setup", "guard", "--project-dir", &project];
        self.git_command("plain", &[&command, args].concat())
    }

    fn git_command(&self, folder: &str, args: &[&str]) -> Outcome {
        let Output {
            status,
            stdout,
            stderr,
        } = self
            .isolated(env!("CARGO_BIN_EXE_atelier"))
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .current_dir(self.at(folder))
            .arg("git")
            .args(args)
            .output()
            .unwrap();
        Outcome {
            code: status.code().unwrap(),
            stdout: String::from_utf8(stdout).unwrap(),
            stderr: String::from_utf8(stderr).unwrap(),
        }
    }

    fn forge_says(&self, branch: &str) {
        std::fs::write(self.at("gh-branch"), format!("{branch}\n")).unwrap();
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
                "--existing-only",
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

// ---- --default-branch ----

fn pinned(branch: &str) -> String {
    format!("atelier git guard write {OWN_ARGS} --default-branch {branch}")
}

#[test]
fn a_registered_default_branch_is_never_changed_and_a_stale_one_is_told() {
    let machine = Machine::new();
    machine.forge_says("trunk");
    for (scope, file) in [
        (PROJECT, "repo/.claude/settings.json"),
        (USER, "home/.claude/settings.json"),
    ] {
        for more in [&["--dry-run"][..], &["--existing-only"], &[]] {
            machine.register(file, &[&pinned("old")]);
            let out = machine.setup("repo", &and(scope, more));
            assert_eq!(out.code, 0, "{}", out.stderr);
            let report = out.json();
            let kept = report["commands"][0].as_str().unwrap();
            assert!(kept.contains("--default-branch old"), "{kept}");
            let place = machine.at(file).display().to_string();
            for part in [
                "경고",
                "old",
                "trunk",
                "보호하지 않습니다",
                "편집기",
                &place,
            ] {
                assert!(
                    out.stderr.contains(part),
                    "{scope:?} {more:?}: no {part} in {}",
                    out.stderr
                );
            }
            assert_eq!(
                report["defaultBranch"].is_null(),
                scope == USER || more == ["--existing-only"]
            );
            assert!(machine.commands(file)[0].contains("--default-branch old"));
        }
        std::fs::remove_file(machine.at(file)).unwrap();
    }
}

#[test]
fn only_a_new_project_registration_gets_the_detected_branch() {
    let machine = Machine::new();
    machine.forge_says("trunk");
    let project = "repo/.claude/settings.json";
    machine.register(project, &[&pinned("old")]);
    assert_eq!(machine.setup("repo", &PROJECT).code, 0);
    let [write, commit] = &machine.commands(project)[..] else {
        panic!("two guards");
    };
    assert!(write.contains("--default-branch old"), "{write}");
    assert!(commit.contains("--default-branch trunk"), "{commit}");
    let again = machine.setup("repo", &PROJECT);
    assert_eq!(again.json()["changes"], json!([]));

    let unpinned = format!("atelier git guard write {OWN_ARGS}");
    machine.register(project, &[&unpinned]);
    assert_eq!(machine.setup("repo", &PROJECT).code, 0);
    assert!(!machine.commands(project)[0].contains("--default-branch"));

    assert_eq!(machine.setup("repo", &USER).code, 0);
    let user = machine.commands("home/.claude/settings.json");
    assert!(user
        .iter()
        .all(|command| !command.contains("--default-branch")));
}

fn warnings(out: &Outcome) -> Vec<&str> {
    let lines = out.stderr.lines();
    lines.filter(|line| line.starts_with("경고")).collect()
}

#[test]
fn a_guard_without_a_fixed_branch_for_other_repositories_gives_no_warning() {
    let write = |args: &str| format!("atelier git guard write {args}");
    for command in [
        write(&format!("{OWN_ARGS} --opaque-exec ask")),
        pinned("''"),
        pinned("\"$BRANCH\""),
        write("--project-dir /other --default-branch old"),
        format!("atelier git guard pr {OWN_ARGS} --default-branch old"),
    ] {
        let machine = Machine::new();
        machine.forge_says("trunk");
        for (scope, file) in [
            (PROJECT, "repo/.claude/settings.json"),
            (USER, "home/.claude/settings.json"),
        ] {
            machine.register(file, &[&command]);
            for more in [&["--existing-only"][..], &[]] {
                let out = machine.setup("repo", &and(scope, more));
                assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{command}");
            }
        }
    }
}

#[test]
fn a_fixed_branch_that_fits_this_repository_is_told_in_the_user_scope_only() {
    for (forge, command, fixed) in [
        ("trunk", pinned("trunk"), "`trunk`"),
        ("trunk", pinned("'trunk'"), "`trunk`"),
        ("develop", pinned("old"), "`old`"),
        (
            "trunk",
            format!("{} --protected-branches=stage,trunk", pinned("old")),
            "`old`",
        ),
    ] {
        let machine = Machine::new();
        machine.forge_says(forge);
        let project = "repo/.claude/settings.json";
        let user = "home/.claude/settings.json";
        for more in [&["--dry-run"][..], &["--existing-only"], &[]] {
            machine.register(project, &[&command]);
            let out = machine.setup("repo", &and(PROJECT, more));
            assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{command}");
            std::fs::remove_file(machine.at(project)).unwrap();

            machine.register(user, &[&command, &command.replace("write", "commit")]);
            let out = machine.setup("repo", &and(USER, more));
            assert_eq!(out.code, 0, "{}", out.stderr);
            let [told] = warnings(&out)[..] else {
                panic!("one warning: {}", out.stderr);
            };
            let place = machine.at(user).display().to_string();
            for part in [fixed, "다른 저장소", "보호하지 않습니다", "지우면", &place]
            {
                assert!(told.contains(part), "no {part:?} in {told}");
            }
            assert!(machine.commands(user)[0].contains("--default-branch"));
        }
    }
}

#[test]
fn a_fixed_branch_of_the_user_is_told_when_no_branch_is_detected() {
    let machine = Machine::new();
    for project in ["plain", "repo"] {
        let settings = format!("{project}/.claude/settings.json");
        machine.register(&settings, &[&pinned("old")]);
        machine.register("home/.claude/settings.json", &[&pinned("old")]);
        let of_project = machine.setup(project, &and(PROJECT, &["--existing-only"]));
        assert_eq!((of_project.code, of_project.stderr.as_str()), (0, ""));
        let of_user = machine.setup(project, &and(USER, &["--existing-only"]));
        assert_eq!((of_user.code, warnings(&of_user).len()), (0, 1));
        assert!(of_user.stderr.contains("`old`"), "{}", of_user.stderr);
    }
}

#[test]
fn a_fixed_branch_is_told_once_with_both_names_when_one_guard_misses_the_default() {
    let machine = Machine::new();
    machine.forge_says("trunk");
    let covered = format!("{} --protected-branches trunk", pinned("old"));
    let missing = pinned("old").replace("write", "commit");
    for commands in [[&covered, &missing], [&missing, &covered]] {
        let commands = commands.map(String::as_str);
        machine.register("home/.claude/settings.json", &commands);
        let out = machine.setup("repo", &and(USER, &["--existing-only"]));
        let [told] = warnings(&out)[..] else {
            panic!("one warning: {}", out.stderr);
        };
        assert!(told.contains("`old`") && told.contains("`trunk`"), "{told}");
    }
}

#[test]
fn a_stale_branch_in_a_guard_spelled_by_the_user_is_told_too() {
    let machine = Machine::new();
    machine.forge_says("trunk");
    let command =
        format!("/opt/.local/bin/atelier git guard write {OWN_ARGS} --default-branch=oldest");
    machine.register(
        "repo/.claude/settings.json",
        &[&command, &pinned("old"), &pinned("older")],
    );
    let out = machine.setup("repo", &and(PROJECT, &["--existing-only"]));
    assert_eq!(out.json()["leftAsIs"], json!([command]));
    assert_eq!(
        out.stderr
            .lines()
            .filter(|line| line.starts_with("경고"))
            .count(),
        3
    );
    for part in ["`oldest`", "`old`", "`older`"] {
        assert!(out.stderr.contains(part), "{}", out.stderr);
    }
}

#[test]
fn looking_for_a_stale_branch_changes_nothing_in_the_repository() {
    for forge in [Some("trunk"), None] {
        let machine = Machine::new();
        machine.sh(
            "git update-ref refs/remotes/origin/main refs/remotes/origin/trunk",
            "repo",
        );
        if let Some(branch) = forge {
            machine.forge_says(branch);
        }
        machine.register("home/.claude/settings.json", &[&pinned("old")]);
        assert_eq!(
            machine.setup("repo", &and(USER, &["--existing-only"])).code,
            0
        );
        let before = machine.snapshot();
        for more in [&["--existing-only"][..], &["--existing-only", "--dry-run"]] {
            let out = machine.setup("repo", &and(USER, more));
            assert!(
                out.stderr.contains(forge.unwrap_or("main")),
                "{}",
                out.stderr
            );
            assert_eq!(out.json()["originHeadWarmed"], Value::Null);
        }
        assert_eq!(machine.snapshot(), before);
    }
}

// ---- settings Claude Code refuses ----

const REFUSED: &str = r#"{"hooks":{
  "PreToolUse":[{"hooks":[{"type":"command","command":"mine.sh","timeout":0}]}],
  "PermissionRequest":[{"hooks":[{"type":"http","url":"http://127.0.0.1:9/","timeout":-5}]}]
}}"#;

#[test]
fn a_file_dropped_for_its_timeouts_is_told_in_one_line() {
    let machine = Machine::new();
    let files = ["repo/.claude/settings.json", "home/.claude/settings.json"];
    for file in files {
        std::fs::create_dir_all(machine.at(file).parent().unwrap()).unwrap();
        std::fs::write(machine.at(file), REFUSED).unwrap();
    }
    for more in [&[][..], &["--existing-only"], &["--dry-run"]] {
        let out = machine.setup("repo", &and(PROJECT, more));
        assert_eq!(out.code, 0, "{}", out.stderr);
        assert_eq!(out.json()["invalidTimeouts"].as_array().unwrap().len(), 4);
        for file in files {
            let path = machine.at(file).display().to_string();
            let told: Vec<&str> = out
                .stderr
                .lines()
                .filter(|line| line.starts_with("경고") && line.contains(&path))
                .collect();
            assert_eq!(told.len(), 1, "{}", out.stderr);
            for part in ["PreToolUse: 0", "PermissionRequest: -5"] {
                assert!(told[0].contains(part), "{}", told[0]);
            }
        }
    }
}

#[test]
fn settings_with_a_repeated_key_are_not_rewritten() {
    let old = r#"[{"hooks":[{"type":"command","command":"atelier git guard write"}]}]"#;
    for (rel, content) in [
        (
            "repo/.claude/settings.json",
            format!(r#"{{"hooks":{{"Stop":[]}},"hooks":{{"PreToolUse":{old}}}}}"#),
        ),
        (
            "repo/.claude/settings.json",
            format!(r#"{{"env":{{"A":"1","A":"2"}},"hooks":{{"PreToolUse":{old}}}}}"#),
        ),
        (
            "home/.claude/settings.json",
            r#"{"hooks":{},"hooks":{}}"#.to_string(),
        ),
    ] {
        let machine = Machine::new();
        std::fs::create_dir_all(machine.at(rel).parent().unwrap()).unwrap();
        std::fs::write(machine.at(rel), &content).unwrap();
        let scope = if rel.starts_with("home") {
            USER
        } else {
            PROJECT
        };
        for more in [&[][..], &["--dry-run"]] {
            let out = machine.setup("repo", &and(scope, more));
            let path = machine.at(rel).display().to_string();
            out.assert_refused(&[
                &path,
                "at line 1 column",
                "객체와 목록이면 합치고, 아니면 하나만 남기세요",
            ]);
            assert!(!out.stderr.contains("하나만"), "{}", out.stderr);
            assert_eq!(std::fs::read_to_string(machine.at(rel)).unwrap(), content);
        }
    }
}

#[test]
fn a_repeated_key_does_not_stop_a_run_that_writes_nothing() {
    let machine = Machine::new();
    let rel = "repo/.claude/settings.json";
    let content = r#"{"env":{"A":"1","A":"2"},"hooks":{"Stop":[]}}"#;
    std::fs::create_dir_all(machine.at(rel).parent().unwrap()).unwrap();
    std::fs::write(machine.at(rel), content).unwrap();
    let out = machine.setup("repo", &and(PROJECT, &["--existing-only"]));
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(machine.setup("repo", &USER).code, 0);
    assert_eq!(std::fs::read_to_string(machine.at(rel)).unwrap(), content);
}

#[test]
fn a_file_claude_code_does_not_read_is_not_told_for_its_timeouts() {
    let mut machine = Machine::new();
    let usual = machine.at("home/.claude/settings.json");
    std::fs::create_dir_all(usual.parent().unwrap()).unwrap();
    let refused = REFUSED.replace("mine.sh", "atelier git guard write");
    std::fs::write(&usual, refused).unwrap();
    let config = machine.at("config").display().to_string();
    machine.env.push(("CLAUDE_CONFIG_DIR".into(), config));
    for scope in [USER, PROJECT] {
        let out = machine.setup("repo", &scope);
        assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{scope:?}");
        let report = out.json();
        assert_eq!(report["invalidTimeouts"], json!([]));
        assert_eq!(report["elsewhere"][0]["settingsPath"], json!(usual));
    }
}

#[test]
fn a_registration_that_is_dropped_gives_no_warning() {
    let machine = Machine::new();
    machine.forge_says("trunk");
    let kept = format!("{} --protected-branches trunk,develop", pinned("old"));
    machine.register("repo/.claude/settings.json", &[&kept, &pinned("old")]);
    let out = machine.setup("repo", &and(PROJECT, &["--existing-only"]));
    assert_eq!(out.json()["removed"].as_array().unwrap().len(), 2);
    assert_eq!(out.json()["commands"].as_array().unwrap().len(), 1);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
}

// ---- the hook command and CLAUDE_CONFIG_DIR ----

const HOOK_CALLS: [&[&str]; 5] = [
    &["hook", "list"],
    &["hook", "register", "Stop", "*", "mine.sh"],
    &["hook", "list", "Stop"],
    &["hook", "unregister", "Stop", "mine.sh"],
    &["hook", "unregister", "Stop", "mine.sh"],
];

/// What `HOOK_CALLS` give from `folder`, for `project` when there is one, with this
/// `CLAUDE_CONFIG_DIR`. `prepare` runs in the test folder first.
fn hook_calls(
    folder: &str,
    project: Option<&str>,
    config: Option<&str>,
    prepare: &str,
) -> (Machine, Vec<Outcome>) {
    let mut machine = Machine::new();
    machine.sh(prepare, ".");
    if let Some(config) = config {
        let config = config.replace("ROOT", machine.root.to_str().unwrap());
        machine.env.push(("CLAUDE_CONFIG_DIR".into(), config));
    }
    let project = project.map(|project| machine.at(project).display().to_string());
    let called = HOOK_CALLS.map(|call| {
        let mut args = call.to_vec();
        if let Some(project) = &project {
            args.extend(["--project-dir", project]);
        }
        machine.git_command(folder, &args)
    });
    (machine, called.into())
}

#[test]
fn the_hook_command_tells_when_claude_code_reads_another_file() {
    let (_, usual) = hook_calls("home", None, None, "ln -s home link");
    for (folder, project) in [
        ("home", None),
        ("link", None),
        ("plain", Some("home")),
        ("plain", Some("link")),
    ] {
        for (config, read) in [
            ("ROOT/config", Some("config/settings.json")),
            ("near", None),
        ] {
            let (machine, called) = hook_calls(folder, project, Some(config), "ln -s home link");
            let handled = machine.at("home/.claude/settings.json");
            let place = |path: &Path| path.display().to_string();
            for (with, without) in called.iter().zip(&usual) {
                assert_eq!((with.code, &with.stdout), (without.code, &without.stdout));
                let [told] = warnings(with)[..] else {
                    panic!("one warning: {}", with.stderr);
                };
                let named = match read {
                    Some(read) => place(&machine.at(read)),
                    None => "절대 경로".to_string(),
                };
                for part in [&place(&handled), &named, "CLAUDE_CONFIG_DIR", "편집기"] {
                    assert!(told.contains(part), "no {part:?} in {told}");
                }
                assert!(!told.contains("near/"), "{told}");
            }
        }
    }
}

#[test]
fn the_hook_command_tells_nothing_when_its_file_is_the_one_in_use() {
    for (folder, config, prepare) in [
        ("home", None, "true"),
        ("home", Some(""), "true"),
        ("home", Some("ROOT/home/.claude"), "true"),
        (
            "home",
            Some("ROOT/config"),
            "mkdir home/.claude && ln -s home/.claude config",
        ),
        (
            "home",
            Some("ROOT/config"),
            "mkdir config && ln -s ../config home/.claude",
        ),
        (
            "home",
            Some("ROOT/config"),
            "mkdir home/.claude config && echo '{}' >config/settings.json && \
             ln -s ../../config/settings.json home/.claude/settings.json",
        ),
        ("repo", Some("ROOT/config"), "true"),
        ("repo", Some("near"), "true"),
    ] {
        let (_, called) = hook_calls(folder, None, config, prepare);
        for outcome in called {
            assert!(
                warnings(&outcome).is_empty(),
                "{config:?} {}",
                outcome.stderr
            );
        }
    }
}
