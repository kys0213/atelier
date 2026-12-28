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

const REGISTER_USAGE: &str = "atelier git hook register <종류> <matcher> <명령>";
const UNREGISTER_USAGE: &str = "atelier git hook unregister <종류> <명령>";
const LIST_USAGE: &str = "atelier git hook list [종류]";

/// Every wrong `git hook` call, what is named as wrong, and the usage shown.
const WRONG_HOOK_CALLS: [(&[&str], &str, &str); 24] = [
    (&["register"], "종류와 명령이", REGISTER_USAGE),
    (&["register", "PreToolUse"], "명령이", REGISTER_USAGE),
    (
        &["register", "PreToolUse", "Bash"],
        "명령이",
        REGISTER_USAGE,
    ),
    (&["register", "Stop", "", ""], "명령이", REGISTER_USAGE),
    (
        &["register", "Stop", "*", " \t\n"],
        "명령이",
        REGISTER_USAGE,
    ),
    (
        &["register", "", "*", "bash hook.sh"],
        "종류가",
        REGISTER_USAGE,
    ),
    (
        &["register", "  ", "*", "bash hook.sh"],
        "종류가",
        REGISTER_USAGE,
    ),
    (&["register", "", "", ""], "종류와 명령이", REGISTER_USAGE),
    (&["register", " ", "Bash"], "종류와 명령이", REGISTER_USAGE),
    (
        &["register", "Stop", "*", "bash hook.sh", "extra"],
        "\"extra\"",
        REGISTER_USAGE,
    ),
    (
        &["register", "Stop", "*", "bash hook.sh", ""],
        "남는 인자",
        REGISTER_USAGE,
    ),
    (&["unregister"], "종류와 명령이", UNREGISTER_USAGE),
    (&["unregister", ""], "종류와 명령이", UNREGISTER_USAGE),
    (&["unregister", "", ""], "종류와 명령이", UNREGISTER_USAGE),
    (&["unregister", "Stop"], "명령이", UNREGISTER_USAGE),
    (&["unregister", "Stop", ""], "명령이", UNREGISTER_USAGE),
    (&["unregister", "Stop", " \t\n"], "명령이", UNREGISTER_USAGE),
    (
        &["unregister", "", "bash hook.sh"],
        "종류가",
        UNREGISTER_USAGE,
    ),
    (
        &["unregister", " ", "bash hook.sh"],
        "종류가",
        UNREGISTER_USAGE,
    ),
    (
        &["unregister", "Stop", "bash hook.sh", "extra"],
        "\"extra\"",
        UNREGISTER_USAGE,
    ),
    (&["list", ""], "종류가", LIST_USAGE),
    (&["list", " \t"], "종류가", LIST_USAGE),
    (&["list", "Stop", "extra"], "\"extra\"", LIST_USAGE),
    (&["list", "Stop", ""], "남는 인자", LIST_USAGE),
];

fn hook(project: &std::path::Path, args: &[&str]) -> assert_cmd::assert::Assert {
    atelier()
        .args(["git", "hook"])
        .args(args)
        .arg("--project-dir")
        .arg(project)
        .assert()
}

fn assert_refused(project: &std::path::Path, args: &[&str], wrong: &str, usage: &str) {
    hook(project, args)
        .code(1)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains(wrong))
        .stderr(predicate::str::contains(usage));
}

#[test]
fn a_wrong_hook_call_creates_nothing() {
    let project = tempfile::TempDir::new().unwrap();
    for (args, wrong, usage) in WRONG_HOOK_CALLS {
        assert_refused(project.path(), args, wrong, usage);
        assert!(!project.path().join(".claude").exists(), "{args:?}");
    }
}

#[test]
fn a_wrong_hook_call_keeps_the_settings_file_even_when_it_has_blank_hooks() {
    let project = tempfile::TempDir::new().unwrap();
    std::fs::create_dir(project.path().join(".claude")).unwrap();
    let settings = project.path().join(".claude/settings.json");
    let blank = r#"{"matcher":"*","hooks":[{"type":"command","command":""},{"type":"command","command":" \t\n"},{"type":"command","command":"bash hook.sh"}]}"#;
    let before = format!(r#"{{"hooks":{{"":[{blank}],  " ":[{blank}],"Stop":[{blank}]}}}}"#);
    std::fs::write(&settings, &before).unwrap();
    for (args, wrong, usage) in WRONG_HOOK_CALLS {
        assert_refused(project.path(), args, wrong, usage);
        let after = std::fs::read_to_string(&settings).unwrap();
        assert_eq!(after, before, "{args:?}");
    }
}

/// Options a `git hook` action does not take or whose value is wrong, and what
/// is named as wrong.
const WRONG_HOOK_OPTIONS: [(&[&str], &str); 11] = [
    (
        &["register", "Stop", "*", "bash hook.sh", "--timeout=0"],
        "--timeout",
    ),
    (
        &["register", "Stop", "*", "bash hook.sh", "--timeout", "0"],
        "--timeout",
    ),
    (
        &["register", "Stop", "*", "bash hook.sh", "--timeout=-5"],
        "--timeout",
    ),
    (
        &["register", "Stop", "*", "bash hook.sh", "--timeout", "-5"],
        "-5",
    ),
    (&["list", "--timeout", "3"], "--timeout"),
    (&["list", "Stop", "--on-failure", "block"], "--on-failure"),
    (
        &["list", "--timeout=3", "--on-failure=block"],
        "--timeout, --on-failure",
    ),
    (
        &["unregister", "Stop", "bash hook.sh", "--timeout", "3"],
        "--timeout",
    ),
    (
        &["unregister", "Stop", "bash hook.sh", "--on-failure=block"],
        "--on-failure",
    ),
    (&["unregister", "Stop", "", "--timeout=3"], "--timeout"),
    (&["list", "Stop", "extra", "--timeout=3"], "--timeout"),
];

#[test]
fn a_wrong_hook_option_exits_two_and_changes_nothing() {
    let project = tempfile::TempDir::new().unwrap();
    let refused = |args: &[&str], wrong: &str| {
        hook(project.path(), args)
            .code(2)
            .stdout(predicate::str::is_empty())
            .stderr(predicate::str::contains(wrong));
    };
    for (args, wrong) in WRONG_HOOK_OPTIONS {
        refused(args, wrong);
        assert!(!project.path().join(".claude").exists(), "{args:?}");
    }

    std::fs::create_dir(project.path().join(".claude")).unwrap();
    let settings = project.path().join(".claude/settings.json");
    let registered = r#"{"hooks":  {"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"bash hook.sh"}]}]}}"#;
    for before in [registered, "{"] {
        std::fs::write(&settings, before).unwrap();
        for (args, wrong) in WRONG_HOOK_OPTIONS {
            refused(args, wrong);
            let after = std::fs::read_to_string(&settings).unwrap();
            assert_eq!(after, before, "{args:?}");
        }
    }
}

#[test]
fn an_option_of_register_is_named_with_the_action_that_got_it() {
    let project = tempfile::TempDir::new().unwrap();
    for (args, usage) in [
        (&["list", "--timeout=3"][..], LIST_USAGE),
        (
            &["unregister", "Stop", "x", "--on-failure=block"],
            UNREGISTER_USAGE,
        ),
    ] {
        hook(project.path(), args)
            .code(2)
            .stderr(predicate::str::contains("atelier git hook register"))
            .stderr(predicate::str::contains(usage));
    }
}

#[test]
fn register_accepts_a_timeout_of_one_second() {
    let project = tempfile::TempDir::new().unwrap();
    hook(
        project.path(),
        &["register", "Stop", "*", "bash hook.sh", "--timeout=1"],
    )
    .success();
    let written = std::fs::read_to_string(project.path().join(".claude/settings.json")).unwrap();
    assert!(written.contains("\"timeout\": 1"), "{written}");
}

#[test]
fn unregister_without_a_type_or_a_command_tells_which_file_to_edit() {
    let project = tempfile::TempDir::new().unwrap();
    let settings = project.path().join(".claude/settings.json");
    for args in [
        &["unregister", "Stop", ""][..],
        &["unregister", "", "bash hook.sh"],
        &["unregister"],
    ] {
        hook(project.path(), args)
            .code(1)
            .stderr(predicate::str::contains(settings.to_str().unwrap()))
            .stderr(predicate::str::contains("편집기"));
    }
    hook(project.path(), &["register", "Stop", "*", ""])
        .code(1)
        .stderr(predicate::str::contains("편집기").not());
}

#[test]
fn hook_without_a_known_action_exits_one() {
    let project = tempfile::TempDir::new().unwrap();
    for args in [&[][..], &["bogus"], &[""], &["bogus", "Stop"]] {
        hook(project.path(), args)
            .code(1)
            .stdout(predicate::str::is_empty())
            .stderr(predicate::str::contains("register|unregister|list"));
        assert!(!project.path().join(".claude").exists(), "{args:?}");
    }
}

#[test]
fn list_of_a_type_without_hooks_is_that_type_with_an_empty_list() {
    let project = tempfile::TempDir::new().unwrap();
    let is_empty = || {
        let listed = hook(project.path(), &["list", "Stop"]).success();
        let listed: serde_json::Value =
            serde_json::from_slice(&listed.get_output().stdout).unwrap();
        assert_eq!(listed, serde_json::json!({ "Stop": [] }));
    };
    is_empty();
    hook(project.path(), &["register", "PreToolUse", "*", "x"]).success();
    is_empty();
}

#[test]
fn a_hook_that_is_not_registered_is_still_not_found() {
    let project = tempfile::TempDir::new().unwrap();
    hook(project.path(), &["unregister", "Stop", "bash hook.sh"])
        .code(1)
        .stdout(predicate::str::is_empty())
        .stderr("Error: No hooks found for type: Stop\n");
    hook(project.path(), &["register", "Stop", "", "bash a.sh"]).success();
    hook(project.path(), &["unregister", "Stop", "bash hook.sh"])
        .code(1)
        .stdout(predicate::str::is_empty())
        .stderr("Error: Hook not found: bash hook.sh\n");
}

#[test]
fn register_accepts_an_empty_matcher() {
    let project = tempfile::TempDir::new().unwrap();
    hook(project.path(), &["register", "Stop", "", "bash hook.sh"])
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
