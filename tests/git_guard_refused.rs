//! The guards when git runs but refuses to answer, over the real binary.

mod fake_command;

use fake_command::add_command;
use serde_json::json;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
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

    /// `false` when the mode keeps nothing from this user, which is root.
    fn close(&self, rel: &str, mode: u32) -> bool {
        std::fs::set_permissions(self.at(rel), Permissions::from_mode(mode)).unwrap();
        let id = Command::new("/usr/bin/id").arg("-u").output().unwrap();
        id.stdout != b"0\n"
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

    fn message(&self, project: &str) -> String {
        let output = self.guard(TARGETS[0], project);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    }

    fn assert_allowed(&self, project: &str) {
        for target in TARGETS {
            let output = self.guard(target, project);
            assert!(output.status.success(), "{target:?} {project}: {output:?}");
        }
    }
}

/// The command the message tells to paste.
fn suggested_command(message: &str) -> &str {
    message
        .lines()
        .find_map(|line| line.strip_prefix("  "))
        .unwrap_or_else(|| panic!("no command in {message}"))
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
    let message = machine.message(&format!("{name}/sub"));

    machine.sh(suggested_command(&message), &machine.at("plain"));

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
fn a_damaged_repository_is_backed_up_before_anything_else() {
    let machine = Machine::new();
    std::fs::remove_file(machine.at("repo/.git/HEAD")).unwrap();
    let message = machine.message("repo/sub");
    let at = |part: &str| message.find(part).unwrap_or_else(|| panic!("{message}"));
    assert!(at("손상") < at("push 하지 않은") && at("push 하지 않은") < at("복사"));
    assert!(at("복사") < at("다시 받으세요"), "{message}");
    assert!(!message.contains("지우고") && !message.contains("`.git` 을 지우"));
    assert!(!message.contains("chmod") && !message.contains("chown"));

    std::fs::rename(machine.at("repo/.git"), machine.at("repo/.git.bak")).unwrap();
    machine.assert_allowed("repo/sub");
}

/// Closes `part`, and expects `command` in the message to open it again.
fn assert_opened_by(project: &str, part: &str, mode: u32, command: &str) {
    assert_opened_after("true", project, part, mode, command);
}

fn assert_opened_after(setup: &str, project: &str, part: &str, mode: u32, command: &str) {
    let machine = Machine::new();
    machine.sh("git pack-refs", &machine.at("repo"));
    machine.sh(setup, &machine.at("repo"));
    machine.sh("git worktree add -q ../wt -b wt", &machine.at("repo"));
    if !machine.close(part, mode) {
        eprintln!("skipped: root reads {part} whatever its mode");
        return;
    }
    let closed = machine.at(part).display().to_string();
    let message = machine.message(project);
    for part in [&closed, "권한", "지우거나 다시 받지 마세요"] {
        assert!(message.contains(part), "no {part:?} in {message}");
    }
    assert!(!message.contains("손상"), "{message}");
    let command = command.replace('@', machine.root.to_str().unwrap());
    assert_eq!(suggested_command(&message), command, "{part}");

    machine.sh(&command, &machine.at("plain"));

    machine.assert_allowed(project);
}

#[test]
fn a_git_folder_without_permission_is_opened_by_the_suggested_command() {
    for (part, mode) in [
        ("repo/.git", 0o000),
        ("repo/.git", 0o600),
        ("repo/.git/HEAD", 0o000),
        ("repo/.git/config", 0o200),
        ("repo/.git/objects", 0o000),
        ("repo/.git/refs", 0o600),
        ("repo/.git/packed-refs", 0o000),
    ] {
        assert_opened_by("repo/sub", part, mode, "chmod -R u+rwX '@/repo/.git'");
    }
}

/// Expects advice that names `path` and holds nothing to paste.
fn assert_no_command(message: &str, path: &Path, case: &str) {
    for part in [path.to_str().unwrap(), "원래 저장소가 맞는지 먼저 확인"] {
        assert!(message.contains(part), "{case}: no {part:?} in {message}");
    }
    for command in ["\n  ", "chmod", "chown", "rm '"] {
        assert!(
            !message.contains(command),
            "{case}: {command:?} in {message}"
        );
    }
}

#[test]
fn a_worktree_names_the_closed_part_of_its_repository() {
    assert_opened_by("wt", "wt/.git", 0o000, "chmod -R u+rwX '@/wt/.git'");
    for part in [
        "repo/.git",
        "repo/.git/worktrees",
        "repo/.git/worktrees/wt",
        "repo/.git/refs",
        "repo",
    ] {
        let machine = Machine::new();
        machine.sh("git worktree add -q ../wt -b wt", &machine.at("repo"));
        if machine.close(part, 0) {
            let message = machine.message("wt");
            machine.close(part, 0o700);
            assert_no_command(&message, &machine.at(part), part);
            assert!(message.contains("권한") && message.contains("지우거나 다시 받지 마세요"));
            machine.assert_allowed("wt");
        }
    }
}

#[test]
fn a_closed_folder_the_repository_points_to_gets_no_command() {
    for (case, setup, closed) in [
        (
            "a .git file",
            "rm -r .git; echo 'gitdir: ../outside' > .git",
            "outside",
        ),
        (
            "a .git file that names a folder in a closed one",
            "rm -r .git; echo \"gitdir: $PWD/../outside/refs\" > .git",
            "outside",
        ),
        (
            "a .git link",
            "rm -r .git; ln -s ../outside .git",
            "outside",
        ),
        (
            "a .git link into a closed folder",
            "rm -r .git; ln -s ../outside/refs .git",
            "outside",
        ),
        (
            "a commondir file",
            "mv .git own; echo 'gitdir: own' > .git; echo ../../outside > own/commondir",
            "outside",
        ),
        (
            "a link in the git folder",
            "rm -r .git/objects; ln -s ../../outside/objects .git/objects",
            "outside/objects",
        ),
        (
            "a link back from outside",
            "rm -r .git ../outside/objects; echo 'gitdir: ../outside' > .git; \
             mkdir objects; ln -s ../repo/objects ../outside/objects",
            "repo/objects",
        ),
    ] {
        let machine = Machine::new();
        machine.sh("cp -R repo/.git outside", &machine.at(""));
        machine.sh(setup, &machine.at("repo"));
        if machine.close(closed, 0) {
            let message = machine.message("repo/sub");
            machine.close(closed, 0o700);
            assert_no_command(&message, &machine.at("outside"), case);
        }
    }
}

#[test]
fn a_repository_that_is_its_own_git_folder_gets_a_command_only_when_bare() {
    for (case, setup) in [
        ("a .git file", "echo 'gitdir: .' > .git"),
        ("a .git file with a name", "echo 'gitdir: ../repo' > .git"),
        ("a .git link", "ln -s . .git"),
        ("bare", "git config core.bare true"),
    ] {
        let machine = Machine::new();
        let setup = format!("mv .git own; mv own/* .; {setup}");
        let setup = setup.replace("git config", "git config -f config");
        machine.sh(&setup, &machine.at("repo"));
        if machine.close("repo/HEAD", 0) {
            let message = machine.message("repo");
            machine.close("repo/HEAD", 0o600);
            if case == "bare" {
                let command = format!("chmod -R u+rwX '{}'", machine.at("repo").display());
                assert_eq!(suggested_command(&message), command);
            } else {
                assert_no_command(&message, &machine.at("repo"), case);
            }
        }
    }
}

#[test]
fn a_closed_folder_with_an_unprintable_name_gets_no_command() {
    let machine = Machine::new();
    machine.repository("new\nline");
    if machine.close("new\nline/.git", 0) {
        let message = machine.message("new\nline");
        assert!(message.contains("권한") && !message.contains("\n  "));
        machine.close("new\nline/.git", 0o700);
    }
}

const ORIGIN: &str = "repo/.git/refs/remotes/origin";

#[test]
fn a_broken_file_about_the_default_branch_is_the_only_one_to_remove() {
    let machine = Machine::new();
    machine.sh("git worktree add -q ../wt -b wt", &machine.at("repo"));
    let on_main = "ref: refs/remotes/origin/main\n";
    for (head, main, broken) in [
        ("garbage\n", None, "HEAD"),
        ("", None, "HEAD"),
        ("ref: refs/remotes/origin/../../../config\n", None, "HEAD"),
        (on_main, Some("garbage\n"), "main"),
    ] {
        let write = || {
            std::fs::write(machine.at(ORIGIN).join("HEAD"), head).unwrap();
            if let Some(main) = main {
                std::fs::write(machine.at(ORIGIN).join("main"), main).unwrap();
            }
        };
        write();
        let broken = machine.at(ORIGIN).join(broken);
        assert_no_command(&machine.message("wt"), &broken, "wt");

        let command = format!("rm '{}'", broken.display());
        let message = machine.message("repo/sub");
        assert_eq!(suggested_command(&message), command, "{message}");
        assert!(message.contains("git remote set-head origin --auto"));
        std::fs::remove_file(&broken).unwrap();
        machine.assert_allowed("repo/sub");
        machine.assert_allowed("wt");
    }
}

#[test]
fn a_broken_file_in_another_place_is_not_removed() {
    let through_link = "echo 'ref: refs/remotes/origin/x/notes' > .git/refs/remotes/origin/HEAD";
    for (case, setup, file) in [
        (
            "a linked folder",
            format!("ln -s ../../../../../plain .git/refs/remotes/origin/x; {through_link}"),
            "plain/notes",
        ),
        (
            "a linked folder of the repository",
            format!(
                "echo mine > sub/notes; ln -s ../../../../sub .git/refs/remotes/origin/x; \
                 {through_link}"
            ),
            "repo/sub/notes",
        ),
        (
            "a linked folder for all of origin",
            "rm -r .git/refs/remotes/origin; ln -s ../../../sub .git/refs/remotes/origin; \
             echo mine > sub/HEAD"
                .to_string(),
            "repo/sub/HEAD",
        ),
        (
            "the repository as its own git folder",
            "mv .git own; mv own/* .; echo 'gitdir: .' > .git; echo mine > refs/remotes/origin/HEAD"
                .to_string(),
            "repo/refs/remotes/origin/HEAD",
        ),
        (
            "a commondir file",
            "cp -R .git ../outside; \
             echo garbage > ../outside/refs/remotes/origin/HEAD; \
             mv .git own; echo 'gitdir: own' > .git; echo ../../outside > own/commondir"
                .to_string(),
            "outside/refs/remotes/origin/HEAD",
        ),
    ] {
        let machine = Machine::new();
        std::fs::write(machine.at("plain/notes"), "mine\n").unwrap();
        machine.sh(&setup, &machine.at("repo"));
        assert_no_command(&machine.message("repo/sub"), &machine.at(file), case);
    }
}

#[test]
fn a_closed_file_about_the_default_branch_is_opened_and_not_removed() {
    for part in ["", "/HEAD", "/main"] {
        let part = format!("{ORIGIN}{part}");
        let set_head = "git symbolic-ref refs/remotes/origin/HEAD refs/remotes/origin/main";
        assert_opened_after(
            set_head,
            "repo/sub",
            &part,
            0o000,
            "chmod -R u+rwX '@/repo/.git'",
        );
    }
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
    machine.assert_blocked("plain", &["GIT_DIR=/nonexistent", "unset GIT_DIR"]);
    assert!(!machine.message("repo").contains("worktree repair"));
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
