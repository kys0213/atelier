//! Black-box tests of the `atelier git` binary surface.

use assert_cmd::Command;
use predicates::prelude::*;

/// Inherits only `PATH`: `CLAUDE_CONFIG_DIR` and `GIT_*` of the developer would
/// lead out of the test folders. Without a `HOME`, a test cannot reach a real one.
fn atelier() -> Command {
    let mut command = Command::cargo_bin("atelier").expect("locate `atelier` cargo binary");
    command.env_clear().env("PATH", path());
    command
}

fn path() -> std::ffi::OsString {
    std::env::var_os("PATH").unwrap()
}

/// A home folder where the binary under test is the installed atelier.
fn home_with_atelier() -> tempfile::TempDir {
    let home = tempfile::TempDir::new().unwrap();
    let bin = home.path().join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_atelier"), bin.join("atelier")).unwrap();
    home
}

fn setup_guard(home: &std::path::Path, project: &std::path::Path) -> Command {
    let mut command = atelier();
    command
        .env("HOME", home)
        .args(["git", "setup", "guard", "--project-dir"])
        .arg(project);
    command
}

#[test]
fn git_help_exits_zero() {
    atelier()
        .args(["git", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("guard").and(predicate::str::contains("reviews")));
}

#[test]
fn git_no_subcommand_prints_usage_and_exits_zero() {
    atelier()
        .arg("git")
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

#[test]
fn git_version_exits_zero() {
    atelier()
        .args(["git", "--version"])
        .assert()
        .success()
        .stdout(predicate::str::is_match(r"\d+\.\d+\.\d+").unwrap());
}

#[test]
fn git_unknown_command_errors() {
    atelier().args(["git", "unknown-cmd"]).assert().failure();
}

/// Every wrong call and a part of the reason that is shown for it.
const WRONG_GUARD_CALLS: [(&[&str], &str); 14] = [
    (&["guard"], "write|commit|pr"),
    (&["guard", ""], "write|commit|pr"),
    (&["guard", "push"], "push"),
    (&["guard", "push", "--no-such-option"], "--no-such-option"),
    (&["guard", "write", "--no-such-option"], "--no-such-option"),
    (&["guard", "commit", "--opaque-exec", "maybe"], "maybe"),
    (&["guard", "commit", "--opaque-exec"], "--opaque-exec"),
    (&["guard", "write", "--default-branch"], "--default-branch"),
    (&["guard", "pr", "--project-dir"], "--project-dir"),
    (
        &["guard", "pr", "--project-dir", "a", "--project-dir", "b"],
        "--project-dir",
    ),
    (&["guard", "commit", "left-over"], "left-over"),
    (&["pr-guard", "--no-such-option"], "--no-such-option"),
    (&["pr-guard", "--opaque-exec=maybe"], "--opaque-exec"),
    (&["pr-guard", "left-over"], "left-over"),
];

#[test]
fn a_wrong_guard_call_exits_one_and_says_that_nothing_was_checked() {
    let repo = repo_on_branch("main");
    let payload = serde_json::json!({
        "cwd": repo.path(),
        "tool_input": { "command": "git commit -m x", "file_path": repo.path().join("a") },
    });
    for (args, reason) in WRONG_GUARD_CALLS {
        atelier()
            .arg("git")
            .args(args)
            .current_dir(repo.path())
            .write_stdin(payload.to_string())
            .assert()
            .code(1)
            .stdout(predicate::str::is_empty())
            .stderr(predicate::str::contains(reason))
            .stderr(predicate::str::contains("검사하지 않았습니다"))
            .stderr(predicate::str::contains("통과").not());
    }
}

#[test]
fn help_of_the_guards_exits_zero() {
    for args in [
        &["guard", "--help"][..],
        &["guard", "write", "-h"],
        &["pr-guard", "--help"],
    ] {
        atelier()
            .arg("git")
            .args(args)
            .assert()
            .code(0)
            .stdout(predicate::str::contains("Usage"))
            .stderr(predicate::str::is_empty());
    }
}

#[test]
fn wrong_arguments_of_the_other_git_commands_exit_two() {
    for args in [
        &["--no-such-option", "guard"][..],
        &["no-such-command"],
        &["reviews", "guard"],
        &["hook", "list", "--no-such-option"],
        &["setup", "guard", "--no-such-option"],
    ] {
        atelier().arg("git").args(args).assert().code(2);
    }
}

#[test]
fn git_guard_pr_non_matching_command_passes() {
    atelier()
        .args(["git", "guard", "pr"])
        .write_stdin(r#"{"tool_input":{"command":"echo hello"}}"#)
        .assert()
        .code(0);
}

#[test]
fn git_pr_guard_alias_non_matching_command_passes() {
    atelier()
        .args(["git", "pr-guard"])
        .write_stdin(r#"{"tool_input":{"command":"echo hello"}}"#)
        .assert()
        .code(0);
}

#[test]
fn git_hook_list_empty_in_temp_project() {
    let tmp = tempfile::TempDir::new().unwrap();
    atelier()
        .args([
            "git",
            "hook",
            "list",
            "--project-dir",
            tmp.path().to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("{}"));
}

fn repo_on_branch(branch: &str) -> tempfile::TempDir {
    let tmp = tempfile::TempDir::new().unwrap();
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .env_clear()
            .env("PATH", path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(tmp.path())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", branch]);
    git(&["commit", "-q", "--allow-empty", "-m", "init"]);
    tmp
}

fn guard(repo: &std::path::Path, target: &str, tool_input: serde_json::Value) -> Command {
    let repo = repo.to_str().unwrap();
    let mut command = atelier();
    command
        .args(["git", "guard", target, "--project-dir", repo])
        .args(["--default-branch", "main"])
        .write_stdin(serde_json::json!({ "tool_input": tool_input, "cwd": repo }).to_string());
    command
}

fn guard_commit(repo: &std::path::Path, command: &str) -> assert_cmd::assert::Assert {
    guard(repo, "commit", serde_json::json!({ "command": command })).assert()
}

#[test]
fn git_guard_commit_blocks_opaque_exec_on_protected_branch_by_default() {
    let repo = repo_on_branch("main");
    guard_commit(repo.path(), "python3 -c 'print(1)'")
        .code(2)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("확인할 수 없어 차단합니다"))
        .stderr(predicate::str::contains("git switch -c <branch-name>"));
}

#[test]
fn git_guard_commit_passes_opaque_exec_on_work_branch() {
    let repo = repo_on_branch("feature");
    guard_commit(repo.path(), "python3 -c 'print(1)'")
        .success()
        .stdout(predicate::str::is_empty());
}

#[test]
fn git_guard_protects_the_branch_when_path_is_unset() {
    for (branch, code) in [("main", 2), ("feature", 0)] {
        let repo = repo_on_branch(branch);
        for (target, tool_input) in [
            (
                "commit",
                serde_json::json!({ "command": "git commit -m x" }),
            ),
            (
                "write",
                serde_json::json!({ "file_path": repo.path().join("a") }),
            ),
        ] {
            guard(repo.path(), target, tool_input)
                .env_clear()
                .env("HOME", repo.path())
                .assert()
                .code(code);
        }
    }
}

#[test]
fn git_setup_guard_never_exits_two() {
    let project = tempfile::TempDir::new().unwrap();
    let with_atelier = home_with_atelier();
    let without = tempfile::TempDir::new().unwrap();
    for (home, code) in [(&with_atelier, 0), (&without, 1)] {
        setup_guard(home.path(), project.path())
            .args(["--scope", "project"])
            .assert()
            .code(code);
    }
}

#[test]
fn git_setup_guard_dry_run_writes_no_settings() {
    let project = tempfile::TempDir::new().unwrap();
    setup_guard(home_with_atelier().path(), project.path())
        .args(["--scope", "project", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains("${CLAUDE_PROJECT_DIR:-.}"));
    assert!(!project.path().join(".claude").exists());
}

#[test]
fn git_setup_guard_unknown_scope_is_usage_error() {
    let project = tempfile::TempDir::new().unwrap();
    setup_guard(home_with_atelier().path(), project.path())
        .args(["--scope", "global"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("global"));
}

#[test]
fn git_setup_guard_runs_nothing_without_an_absolute_home() {
    let folder = tempfile::TempDir::new().unwrap();
    let planted = folder.path().join("planted");
    let bin = folder.path().join("sub/.local/bin");
    for bin in [&bin, &folder.path().join(".local/bin")] {
        std::fs::create_dir_all(bin).unwrap();
        let program = bin.join("atelier");
        std::fs::write(&program, "#!/bin/sh\necho ran > \"$PLANTED\"\n").unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(&program, mode).unwrap();
    }
    for name in ["git", "gh"] {
        std::fs::copy(bin.join("atelier"), folder.path().join("sub").join(name)).unwrap();
    }
    for home in [None, Some(""), Some("."), Some("sub")] {
        for scope in ["user", "project"] {
            let mut command = setup_guard(folder.path(), folder.path());
            match home {
                Some(home) => command.env("HOME", home),
                None => command.env_remove("HOME"),
            };
            command
                .env("PATH", folder.path().join("sub"))
                .env("PLANTED", &planted)
                .current_dir(folder.path())
                .args(["--scope", scope])
                .assert()
                .code(1)
                .stderr(predicate::str::contains("HOME"));
            assert!(!planted.exists(), "{home:?} {scope}");
        }
    }
    assert!(!folder.path().join(".claude").exists());
}

/// Registers `bash hook.sh` in a settings file made by `prepare`.
fn register_over(prepare: impl Fn(&std::path::Path)) -> (tempfile::TempDir, bool) {
    let project = tempfile::TempDir::new().unwrap();
    std::fs::create_dir(project.path().join(".claude")).unwrap();
    prepare(&project.path().join(".claude/settings.json"));
    let output = atelier()
        .args(["git", "hook", "register", "Stop", "*", "bash hook.sh"])
        .args(["--on-failure", "block", "--project-dir"])
        .arg(project.path())
        .output()
        .unwrap();
    (project, output.status.success())
}

#[test]
fn a_linked_settings_file_stays_a_link_and_keeps_its_mode() {
    use std::os::unix::fs::PermissionsExt as _;
    let dotfiles = tempfile::TempDir::new().unwrap();
    let real = dotfiles.path().join("settings.json");
    std::fs::write(&real, "{\"model\":\"opus\"}").unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();

    let (project, ok) =
        register_over(|settings| std::os::unix::fs::symlink(&real, settings).unwrap());

    assert!(ok);
    let link = project.path().join(".claude/settings.json");
    assert!(link.is_symlink());
    let written = std::fs::read_to_string(&real).unwrap();
    assert!(written.starts_with("{\n  \"model\": \"opus\""), "{written}");
    assert!(written.contains("\"onFailure\": \"block\""), "{written}");
    let mode = std::fs::metadata(&real).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
    assert_eq!(std::fs::read_dir(dotfiles.path()).unwrap().count(), 1);
    assert_eq!(
        std::fs::read_dir(link.parent().unwrap()).unwrap().count(),
        1
    );
}

#[test]
fn a_link_to_a_missing_settings_file_is_kept() {
    let dotfiles = tempfile::TempDir::new().unwrap();
    for target in [
        std::path::Path::new("/nonexistent/settings.json"),
        &dotfiles.path().join("settings.json"),
    ] {
        let (project, ok) =
            register_over(|settings| std::os::unix::fs::symlink(target, settings).unwrap());
        assert!(!ok, "{target:?}");
        let link = project.path().join(".claude/settings.json");
        assert_eq!(std::fs::read_link(&link).unwrap(), target);
        atelier()
            .args(["git", "hook", "list", "--project-dir"])
            .arg(project.path())
            .assert()
            .code(1)
            .stderr(predicate::str::contains(link.to_str().unwrap()));
    }
    assert_eq!(std::fs::read_dir(dotfiles.path()).unwrap().count(), 0);
}

#[test]
fn a_read_only_settings_file_is_kept() {
    use std::os::unix::fs::PermissionsExt as _;
    let (project, ok) = register_over(|settings| {
        std::fs::write(settings, "{}").unwrap();
        std::fs::set_permissions(settings, std::fs::Permissions::from_mode(0o444)).unwrap();
    });
    let settings = project.path().join(".claude/settings.json");
    let is_root = std::fs::OpenOptions::new()
        .write(true)
        .open(&settings)
        .is_ok();
    assert_eq!(ok, is_root);
    let is_kept = std::fs::read_to_string(&settings).unwrap() == "{}";
    assert_eq!(is_kept, !is_root);
}

/// Every `hook register` call that lacks the type or the command, and what is named as missing.
const REGISTER_WITHOUT_TYPE_OR_COMMAND: [(&[&str], &str); 9] = [
    (&[], "종류와 명령이"),
    (&["PreToolUse"], "명령이"),
    (&["PreToolUse", "Bash"], "명령이"),
    (&["Stop", "", ""], "명령이"),
    (&["Stop", "*", " \t\n"], "명령이"),
    (&["", "*", "bash hook.sh"], "종류가"),
    (&["  ", "*", "bash hook.sh"], "종류가"),
    (&["", "", ""], "종류와 명령이"),
    (&[" ", "Bash"], "종류와 명령이"),
];

fn register(project: &std::path::Path, args: &[&str]) -> assert_cmd::assert::Assert {
    atelier()
        .args(["git", "hook", "register"])
        .args(args)
        .arg("--project-dir")
        .arg(project)
        .assert()
}

fn assert_refused(project: &std::path::Path, args: &[&str], missing: &str) {
    register(project, args)
        .code(1)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains(format!(
            "{missing} 없거나 비었습니다"
        )))
        .stderr(predicate::str::contains(
            "atelier git hook register <종류> <matcher> <명령>",
        ));
}

#[test]
fn register_without_a_type_or_a_command_creates_nothing() {
    let project = tempfile::TempDir::new().unwrap();
    for (args, missing) in REGISTER_WITHOUT_TYPE_OR_COMMAND {
        assert_refused(project.path(), args, missing);
        assert!(!project.path().join(".claude").exists(), "{args:?}");
    }
}

#[test]
fn register_without_a_type_or_a_command_keeps_the_settings_file() {
    let project = tempfile::TempDir::new().unwrap();
    std::fs::create_dir(project.path().join(".claude")).unwrap();
    let settings = project.path().join(".claude/settings.json");
    let before = "{\"model\":\"opus\",  \"hooks\":{}}";
    std::fs::write(&settings, before).unwrap();
    for (args, missing) in REGISTER_WITHOUT_TYPE_OR_COMMAND {
        assert_refused(project.path(), args, missing);
        assert_eq!(
            std::fs::read_to_string(&settings).unwrap(),
            before,
            "{args:?}"
        );
    }
}

#[test]
fn register_accepts_an_empty_matcher() {
    let project = tempfile::TempDir::new().unwrap();
    register(project.path(), &["Stop", "", "bash hook.sh"])
        .success()
        .stdout(predicate::str::contains("created"));
    let written = std::fs::read_to_string(project.path().join(".claude/settings.json")).unwrap();
    assert!(written.contains("\"matcher\": \"\""), "{written}");
}

#[test]
fn git_hook_register_then_list_roundtrip() {
    let tmp = tempfile::TempDir::new().unwrap();
    let dir = tmp.path().to_str().unwrap();
    atelier()
        .args([
            "git",
            "hook",
            "register",
            "Stop",
            "*",
            "bash hook.sh",
            "--project-dir",
            dir,
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("created"));

    atelier()
        .args(["git", "hook", "list", "--project-dir", dir])
        .assert()
        .success()
        .stdout(predicate::str::contains("Stop").and(predicate::str::contains("bash hook.sh")));
}
