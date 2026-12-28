//! `setup guard` over in-memory settings files.

mod git_mocks;

use atelier::git::commands::guard_setup::{run, GuardSetupDeps, GuardSetupInput};
use atelier::git::commands::hook::create_hook_command;
use atelier::git::commands::user_folders::UserFolders;
use atelier::git::types::{CmdResult, GuardSetupOutput, HookScope};
use git_mocks::{MockFs, MockGit, MockGitHub, MockInstalledCli, MockWarmer, Recorder};
use serde_json::{json, Value};
use std::rc::Rc;

const HOME: &str = "/tmp/guard-setup-home";
const USER_SETTINGS: &str = "/tmp/guard-setup-home/.claude/settings.json";
const PROJECT_DIR: &str = "/tmp/guard-setup-project";
const PROJECT_SETTINGS: &str = "/tmp/guard-setup-project/.claude/settings.json";
const LOCAL_SETTINGS: &str = "/tmp/guard-setup-project/.claude/settings.local.json";
const ARGS: &str = r#"--project-dir "${CLAUDE_PROJECT_DIR:-.}""#;

/// By default: `origin/HEAD` warms up, git detects `main`, `gh` has no answer.
struct Scenario {
    warmer: MockWarmer,
    git: MockGit,
    gh: MockGitHub,
    installed: MockInstalledCli,
    scope: HookScope,
    existing_only: bool,
    dry_run: bool,
}

impl Default for Scenario {
    fn default() -> Self {
        Scenario {
            warmer: MockWarmer::default(),
            git: MockGit::default(),
            gh: MockGitHub::default(),
            installed: MockInstalledCli(Ok(())),
            scope: HookScope::Project,
            existing_only: false,
            dry_run: false,
        }
    }
}

fn try_setup(fs: &MockFs, s: Scenario) -> CmdResult<GuardSetupOutput> {
    let hook = create_hook_command(fs);
    let deps = GuardSetupDeps {
        warmer: &s.warmer,
        git: &s.git,
        gh: &s.gh,
        installed: &s.installed,
        hook: &hook,
    };
    let input = GuardSetupInput {
        project_dir: PROJECT_DIR.to_string(),
        scope: s.scope,
        existing_only: s.existing_only,
        dry_run: s.dry_run,
        user: UserFolders {
            home: Some(HOME.into()),
            claude_config_dir: None,
        },
    };
    run(&deps, &input)
}

fn setup(fs: &MockFs, s: Scenario) -> GuardSetupOutput {
    match try_setup(fs, s) {
        CmdResult::Ok(out) => out,
        CmdResult::Err(e) => panic!("expected success, got error: {e}"),
    }
}

fn update(fs: &MockFs) -> GuardSetupOutput {
    setup(
        fs,
        Scenario {
            existing_only: true,
            ..Default::default()
        },
    )
}

fn user_scope() -> Scenario {
    Scenario {
        scope: HookScope::User,
        ..Default::default()
    }
}

fn without_detection() -> Scenario {
    Scenario {
        git: MockGit {
            detect_default_branch: Box::new(|| Err("no remote".to_string())),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn gh_returning(raw: &'static str) -> MockGitHub {
    MockGitHub {
        default_branch: Box::new(move || Some(raw.to_string())),
        ..Default::default()
    }
}

fn hook(command: &str) -> Value {
    json!({ "type": "command", "command": command })
}

fn group(matcher: &str, hooks: &[Value]) -> Value {
    json!({ "matcher": matcher, "hooks": hooks })
}

fn with_groups(path: &str, groups: &[Value]) -> MockFs {
    let fs = MockFs::new();
    fs.set(
        path,
        &json!({ "hooks": { "PreToolUse": groups } }).to_string(),
    );
    fs
}

fn groups(fs: &MockFs, path: &str) -> Vec<Value> {
    let settings: Value = serde_json::from_str(&fs.get(path).expect("a settings file")).unwrap();
    settings["hooks"]["PreToolUse"].as_array().unwrap().clone()
}

/// The part of a registered command between the program and the failure handling.
fn call(command: &str) -> &str {
    let from = command.find("atelier git guard").expect(command);
    command[from..].split(" || ").next().unwrap()
}

fn calls(commands: &[String]) -> Vec<&str> {
    commands.iter().map(|command| call(command)).collect()
}

// ---- what a setup registers ----

#[test]
fn registers_both_guards_in_a_single_write() {
    for scope in [HookScope::User, HookScope::Project] {
        let fs = MockFs::new();
        let out = setup(
            &fs,
            Scenario {
                scope,
                ..without_detection()
            },
        );
        assert_eq!(fs.write_count(), 1);
        let groups = groups(&fs, &out.settings_path);
        for (group, (matcher, target)) in groups
            .iter()
            .zip([("Write|Edit", "write"), ("Bash", "commit")])
        {
            assert_eq!(group["matcher"], matcher);
            let hook = &group["hooks"][0];
            assert_eq!(hook["onFailure"], "block");
            assert_eq!(hook.get("timeout"), None);
            let command = hook["command"].as_str().unwrap();
            assert_eq!(call(command), format!("atelier git guard {target} {ARGS}"));
        }
        assert_eq!(groups.len(), 2);
        assert_eq!(out.commands.len(), 2);
        assert!(out.changes.iter().all(|change| change.before.is_none()));
        assert!(out.removed.is_empty());
    }
}

#[test]
fn an_atelier_that_does_not_run_registers_nothing() {
    for existing_only in [false, true] {
        for dry_run in [false, true] {
            let fs = with_groups(
                PROJECT_SETTINGS,
                &[group("Bash", &[hook("atelier git guard pr")])],
            );
            let result = try_setup(
                &fs,
                Scenario {
                    installed: MockInstalledCli(Err("파일이 없습니다".to_string())),
                    existing_only,
                    dry_run,
                    ..Default::default()
                },
            );
            let CmdResult::Err(message) = result else {
                panic!("expected an error");
            };
            for part in ["파일이 없습니다", "~/.local/bin/atelier", "설치", "ln -s"] {
                assert!(message.contains(part), "{message}");
            }
            assert_eq!(fs.write_count(), 0);
        }
    }
}

#[test]
fn a_dry_run_reports_the_same_plan_and_writes_nothing() {
    let old = [group(
        "Bash",
        &[hook("atelier git guard commit --opaque-exec ask")],
    )];
    let fs = with_groups(PROJECT_SETTINGS, &old);
    let planned = setup(
        &fs,
        Scenario {
            dry_run: true,
            ..Default::default()
        },
    );
    assert_eq!(fs.write_count(), 0);
    let mut done = setup(&fs, Scenario::default());
    assert_eq!(fs.write_count(), 1);
    assert!(planned.dry_run && !done.dry_run);
    done.dry_run = true;
    assert_eq!(planned, done);
}

#[test]
fn a_rerun_changes_and_writes_nothing() {
    for scope in [HookScope::User, HookScope::Project] {
        let fs = MockFs::new();
        let run = || {
            setup(
                &fs,
                Scenario {
                    scope,
                    ..Default::default()
                },
            )
        };
        let first = run();
        let second = run();
        assert_eq!(fs.write_count(), 1);
        assert_eq!(second.commands, first.commands);
        assert_eq!((second.changes.len(), second.removed.len()), (0, 0));
    }
}

// ---- the default-branch pin ----

#[test]
fn project_scope_pins_the_detected_branch() {
    for (scenario, branch) in [
        (Scenario::default(), "main"),
        (
            Scenario {
                gh: gh_returning("trunk"),
                ..Default::default()
            },
            "trunk",
        ),
    ] {
        let out = setup(&MockFs::new(), scenario);
        assert_eq!(out.settings_path, PROJECT_SETTINGS);
        assert_eq!(out.default_branch.as_deref(), Some(branch));
        for command in calls(&out.commands) {
            assert!(command.ends_with(&format!(" {ARGS} --default-branch {branch}")));
        }
    }
}

#[test]
fn user_scope_never_pins() {
    let out = setup(
        &MockFs::new(),
        Scenario {
            gh: gh_returning("trunk"),
            ..user_scope()
        },
    );
    assert_eq!(out.default_branch, None);
    assert!(out.commands.iter().all(|c| !c.contains("--default-branch")));
}

#[test]
fn a_name_that_is_blank_or_needs_quoting_is_not_pinned() {
    for raw in ["", "  ", "\n", "$(id)", "a;b", "a|b", "a'b", "a`b`"] {
        let out = setup(
            &MockFs::new(),
            Scenario {
                gh: gh_returning(raw),
                ..without_detection()
            },
        );
        assert_eq!(out.default_branch, None, "{raw:?}");
        assert!(out.commands.iter().all(|c| !c.contains("--default-branch")));
    }
}

#[test]
fn a_pin_stays_with_and_without_detection() {
    let expected = " --default-branch old --opaque-exec ask";
    for scenario in [Scenario::default(), without_detection()] {
        let command =
            format!("atelier git guard write {ARGS} --default-branch old --opaque-exec ask");
        let fs = with_groups(PROJECT_SETTINGS, &[group("Write|Edit", &[hook(&command)])]);
        let out = setup(&fs, scenario);
        assert!(
            call(&out.commands[0]).ends_with(expected),
            "{:?}",
            out.commands
        );
        assert_eq!(out.removed, [command]);
    }
}

#[test]
fn user_scope_keeps_a_pin() {
    let command = format!("atelier git guard write {ARGS} --default-branch main");
    for existing_only in [false, true] {
        let fs = with_groups(USER_SETTINGS, &[group("Write|Edit", &[hook(&command)])]);
        let out = setup(
            &fs,
            Scenario {
                existing_only,
                ..user_scope()
            },
        );
        assert!(out.commands[0].contains("--default-branch main"));
    }
}

#[test]
fn warms_up_before_detecting_and_only_when_it_detects() {
    let calls = Rc::new(Recorder::default());
    let recording = |existing_only| {
        let record = |name: &'static str| {
            let calls = Rc::clone(&calls);
            move || calls.push(name)
        };
        let (warm, gh, git) = (record("warm"), record("gh"), record("git"));
        Scenario {
            warmer: MockWarmer {
                warm_origin_head: Box::new(move || {
                    warm();
                    false
                }),
            },
            gh: MockGitHub {
                default_branch: Box::new(move || {
                    gh();
                    None
                }),
                ..Default::default()
            },
            git: MockGit {
                detect_default_branch: Box::new(move || {
                    git();
                    Err("no remote".to_string())
                }),
                ..Default::default()
            },
            existing_only,
            ..Default::default()
        }
    };
    let updated = setup(&MockFs::new(), recording(true));
    assert_eq!(updated.origin_head_warmed, None);
    assert!(calls.snapshot().is_empty());
    let installed = setup(&MockFs::new(), recording(false));
    assert_eq!(installed.origin_head_warmed, Some(false));
    assert_eq!(calls.snapshot(), ["warm", "gh", "git"]);
    assert_eq!(installed.commands.len(), 2);
}

// ---- rewriting what is there ----

#[test]
fn arguments_the_user_added_survive() {
    let args = format!("{ARGS} --opaque-exec ask --protected-branches release,stage");
    for existing_only in [false, true] {
        let fs = with_groups(
            PROJECT_SETTINGS,
            &[
                group(
                    "Write|Edit",
                    &[hook(&format!("atelier git guard write {args}"))],
                ),
                group("Bash", &[hook(&format!("atelier git guard commit {args}"))]),
            ],
        );
        let out = setup(
            &fs,
            Scenario {
                existing_only,
                ..without_detection()
            },
        );
        assert_eq!(
            calls(&out.commands),
            [
                format!("atelier git guard write {args}"),
                format!("atelier git guard commit {args}"),
            ]
        );
    }
}

#[test]
fn matcher_timeout_unknown_fields_and_neighbours_stay_in_place() {
    let fs = MockFs::new();
    let other = json!({ "type": "command", "command": "mine.sh", "timeout": 1 });
    let guard = json!({
        "statusMessage": "checking",
        "type": "command",
        "timeout": 42,
        "command": "atelier git pr-guard",
        "future": { "b": 1, "a": 2 },
    });
    let before = json!({
        "zeta": 1.50,
        "hooks": {
            "Stop": [],
            "PreToolUse": [
                { "note": "keep", "matcher": "Bash|Shell", "hooks": [other, guard, other] },
                { "matcher": "Read", "hooks": [other] },
            ],
            "SessionStart": [],
        },
        "alpha": null,
    });
    fs.set(PROJECT_SETTINGS, &before.to_string());

    let out = update(&fs);

    let mut expected = before.clone();
    let entry = &mut expected["hooks"]["PreToolUse"][0]["hooks"][1];
    entry["command"] = json!(out.commands[0]);
    entry["onFailure"] = json!("block");
    let written = fs.get(PROJECT_SETTINGS).unwrap();
    assert_eq!(written, format!("{expected:#}\n"));
    assert_eq!(calls(&out.commands), ["atelier git guard pr"]);
    assert_eq!(out.removed, ["atelier git pr-guard"]);
    assert_eq!(out.changes.len(), 1);
    assert_eq!(out.changes[0].matcher.as_deref(), Some("Bash|Shell"));
    assert_eq!(out.changes[0].before.as_ref(), Some(&guard));
    assert_eq!(
        out.changes[0].after,
        Some(expected["hooks"]["PreToolUse"][0]["hooks"][1].clone())
    );
}

#[test]
fn an_update_adds_nothing() {
    for content in [
        None,
        Some("{}"),
        Some(r#"{"model":"opus"}"#),
        Some(r#"{"hooks":{}}"#),
    ] {
        let fs = MockFs::new();
        if let Some(content) = content {
            fs.set(PROJECT_SETTINGS, content);
        }
        let out = update(&fs);
        assert_eq!(
            (fs.write_count(), out.commands.len(), out.changes.len()),
            (0, 0, 0)
        );
    }
    let fs = with_groups(
        PROJECT_SETTINGS,
        &[group("Bash", &[hook("atelier git guard commit")])],
    );
    assert_eq!(calls(&update(&fs).commands), ["atelier git guard commit"]);
}

#[test]
fn a_guard_wrapped_in_another_command_is_reported_and_kept() {
    let wrapped = [
        "atelier git guard write || true",
        "timeout 5 atelier git guard commit",
        "cd /x && atelier git pr-guard",
    ];
    let hooks = wrapped.map(hook);
    let fs = with_groups(PROJECT_SETTINGS, &[group("Write|Edit", &hooks)]);
    let out = update(&fs);
    assert_eq!(out.left_as_is, wrapped);
    assert_eq!((fs.write_count(), out.changes.len()), (0, 0));

    let out = setup(&fs, Scenario::default());
    assert_eq!(out.left_as_is, wrapped);
    let kept = &groups(&fs, PROJECT_SETTINGS)[0]["hooks"];
    assert_eq!(kept.as_array().unwrap()[..3], hooks);
    assert_eq!(out.commands.len(), 2);
}

const QUOTED: &str = r#""$HOME/.local/bin/atelier" git guard"#;

#[test]
fn a_guard_in_another_spelling_that_protects_as_much_is_not_registered_twice() {
    for (write, commit) in [
        (
            format!("{QUOTED} write {ARGS}"),
            format!("{QUOTED} commit {ARGS}"),
        ),
        (
            format!("'/home/me/.local/bin/atelier' git guard write {ARGS} --opaque-exec allow"),
            format!("atelier  git guard commit {ARGS} --opaque-exec block"),
        ),
        (
            format!("\"$HOME\"/.local/bin/atelier git guard write {ARGS}"),
            format!("~/.local/bin/atelier git\tguard commit --protected-branches a {ARGS}"),
        ),
    ] {
        let old = [
            json!({ "hooks": [hook(&write)] }),
            group(
                "Bash|Read",
                &[json!({ "type": "command", "command": commit, "timeout": 600 })],
            ),
        ];
        let fs = with_groups(USER_SETTINGS, &old);
        let out = setup(&fs, user_scope());
        assert_eq!(out.left_as_is, [write.as_str(), &commit]);
        assert_eq!((fs.write_count(), out.changes.len()), (0, 0), "{write}");
        assert!(out.commands.is_empty());
    }
}

#[test]
fn a_guard_in_another_spelling_that_protects_less_does_not_replace_the_own_one() {
    let with = |target: &str, extra: Value| {
        let mut hook = hook(&format!("{QUOTED} {target} {ARGS}"));
        hook.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        hook
    };
    let args = |target: &str, args: &str| hook(&format!("{QUOTED} {target} {args}"));
    let pinned = format!("{ARGS} --default-branch trunk");
    let allowing = format!("{ARGS} --opaque-exec allow");
    for (case, target, matcher, old) in [
        ("one tool", "write", "Write", with("write", json!({}))),
        ("another tool", "write", "Read", with("write", json!({}))),
        ("allow", "commit", "Bash", args("commit", &allowing)),
        (
            "if",
            "write",
            "Write|Edit",
            with("write", json!({ "if": "Edit(src/**)" })),
        ),
        (
            "async",
            "write",
            "Write|Edit",
            with("write", json!({ "async": true })),
        ),
        (
            "another folder",
            "write",
            "Write|Edit",
            args("write", "--project-dir /other"),
        ),
        (
            "the current folder",
            "write",
            "Write|Edit",
            args("write", ""),
        ),
        (
            "another branch",
            "write",
            "Write|Edit",
            args("write", &pinned),
        ),
        (
            "a short timeout",
            "write",
            "Write|Edit",
            with("write", json!({ "timeout": 599 })),
        ),
        (
            "no number",
            "write",
            "Write|Edit",
            with("write", json!({ "timeout": "900" })),
        ),
    ] {
        let fs = with_groups(USER_SETTINGS, &[group(matcher, std::slice::from_ref(&old))]);
        let out = setup(&fs, user_scope());
        assert_eq!(out.commands.len(), 2, "{case}");
        let own = format!("atelier git guard {target} {ARGS}");
        assert!(calls(&out.commands).contains(&&*own), "{case}");
        assert_eq!(out.left_as_is, [old["command"].as_str().unwrap()], "{case}");
        let kept = groups(&fs, USER_SETTINGS);
        assert!(kept.iter().any(|group| group["hooks"][0] == old), "{case}");

        let again = setup(&fs, user_scope());
        assert_eq!(again.commands, out.commands, "{case}");
        assert_eq!(again.left_as_is, out.left_as_is, "{case}");
        assert_eq!((fs.write_count(), again.changes.len()), (1, 0), "{case}");
    }
}

#[test]
fn a_guard_whose_result_is_not_passed_on_does_not_count_as_registered() {
    for command in [
        r#""$HOME/.local/bin/atelier"  git guard write || true"#,
        r#""$HOME/.local/bin/atelier" git guard write 2>/dev/null; true"#,
        "/opt/bin/atelier git guard write",
        "'$HOME/.local/bin/atelier' git guard write",
        "atelier git guard write --default-branch $(id)",
        r#"echo "atelier  git guard write""#,
    ] {
        let fs = with_groups(PROJECT_SETTINGS, &[group("Write|Edit", &[hook(command)])]);
        let out = setup(&fs, Scenario::default());
        assert_eq!(out.left_as_is, [command]);
        assert_eq!(out.commands.len(), 2, "{command}");
    }
    let program = json!({ "type": "command", "command": "atelier  git guard write", "args": [] });
    let fs = with_groups(PROJECT_SETTINGS, &[group("Write|Edit", &[program])]);
    assert_eq!(setup(&fs, Scenario::default()).commands.len(), 2);
}

#[test]
fn a_hook_with_args_is_not_rewritten() {
    let program = json!({ "type": "command", "command": "atelier git guard write", "args": [] });
    let groups = [group("Write|Edit", &[program])];
    let fs = with_groups(PROJECT_SETTINGS, &groups);
    let out = update(&fs);
    assert_eq!(out.left_as_is, ["atelier git guard write"]);
    assert_eq!((fs.write_count(), out.commands.len()), (0, 0));
}

#[test]
fn a_command_of_one_scope_found_in_the_other_is_rewritten() {
    let user = setup(&MockFs::new(), user_scope());
    let fs = with_groups(
        PROJECT_SETTINGS,
        &[group("Write|Edit", &[hook(&user.commands[0])])],
    );
    let out = update(&fs);
    assert!(
        out.commands[0].starts_with("if [ -e "),
        "{:?}",
        out.commands
    );
    assert_eq!(out.removed, user.commands[..1]);
}

// ---- more than one registration of a guard ----

/// What setup of 0.68.1 appends when it does not recognise the current form.
fn appended_by_0_68_1() -> [Value; 2] {
    ["write", "commit"].map(|target| {
        hook(&format!(
            "atelier git guard {target} {ARGS} --default-branch main"
        ))
    })
}

#[test]
fn what_an_older_setup_appended_is_dropped() {
    for (existing_only, wide) in [
        (false, "Write|Edit"),
        (true, "Write|Edit"),
        (true, "Edit|NotebookEdit|Write"),
    ] {
        let fs = with_groups(
            PROJECT_SETTINGS,
            &[
                group(
                    wide,
                    &[json!({
                        "type": "command",
                        "timeout": 900,
                        "command": format!("atelier git guard write {ARGS} --default-branch main --opaque-exec ask"),
                    })],
                ),
                group(
                    "Bash",
                    &[hook(&format!(
                        "atelier git guard commit {ARGS} --default-branch main"
                    ))],
                ),
            ],
        );
        let current = update(&fs);
        let mut now = groups(&fs, PROJECT_SETTINGS);
        let [write, commit] = appended_by_0_68_1();
        now[1]["hooks"].as_array_mut().unwrap().push(commit.clone());
        now.push(group("Write|Edit", std::slice::from_ref(&write)));
        let fs = with_groups(PROJECT_SETTINGS, &now);

        let out = setup(
            &fs,
            Scenario {
                existing_only,
                ..Default::default()
            },
        );

        assert_eq!(out.commands, current.commands);
        let dropped: Vec<_> = out.changes.iter().filter(|c| c.after.is_none()).collect();
        assert_eq!(dropped.len(), 2);
        assert_eq!(dropped[0].before.as_ref(), Some(&commit));
        assert_eq!(dropped[1].before.as_ref(), Some(&write));
        assert_eq!(out.removed.len(), 2);
        let left = groups(&fs, PROJECT_SETTINGS);
        assert_eq!(left.len(), 2);
        assert_eq!(left[0]["matcher"], wide);
        assert_eq!(left[0]["hooks"][0]["timeout"], 900);
    }
}

#[test]
fn a_registration_that_covers_more_or_was_changed_is_not_dropped() {
    let own = format!("atelier git guard write {ARGS}");
    let write = |matcher: &str, hook: Value| group(matcher, &[hook]);
    for (case, groups) in [
        (
            "another tool",
            [write("Write", hook(&own)), write("Edit", hook(&own))],
        ),
        (
            "a pattern",
            [
                write("Write.*", hook(&own)),
                write("Write|Edit", hook(&own)),
            ],
        ),
        (
            "another pin",
            [
                write("Write|Edit", hook(&format!("{own} --opaque-exec ask"))),
                write("Write|Edit", hook(&format!("{own} --default-branch trunk"))),
            ],
        ),
        (
            "both changed",
            [
                write("Write|Edit", hook(&format!("{own} --opaque-exec ask"))),
                write("Write|Edit", hook(&format!("{own} --opaque-exec allow"))),
            ],
        ),
        (
            "the other runs only sometimes",
            [
                write(
                    "Write|Edit",
                    json!({ "type": "command", "command": own, "if": "Edit(src/**)" }),
                ),
                write("Write|Edit", hook(&own)),
            ],
        ),
    ] {
        let out = update(&with_groups(PROJECT_SETTINGS, &groups));
        assert_eq!(out.commands.len(), 2, "{case}");
        assert!(out.changes.iter().all(|c| c.after.is_some()), "{case}");
    }
}

#[test]
fn a_registration_is_dropped_only_for_one_that_protects_as_much() {
    let pinned = "--default-branch main";
    for (target, kept, dropped, is_dropped) in [
        ("commit", "--opaque-exec allow", "", false),
        ("commit", "--opaque-exec=allow", "", false),
        ("commit", "--opaque-exec ask", "", false),
        ("commit", "--opaque-exec 'block'", "", false),
        ("commit", "--opaque-exec block", "", true),
        ("commit", "--opaque-exec=block", "", true),
        ("write", "--opaque-exec allow", "", true),
        ("commit", "--protected-branches release", "", true),
        ("commit", "--create-branch-script 'git switch -c'", "", true),
        ("write", pinned, pinned, true),
        ("write", "--default-branch=main", pinned, true),
        ("write", "--default-branch trunk", "", false),
        ("write", "", pinned, false),
        ("write", "--unknown x", "", false),
        (
            "write",
            "--opaque-exec block --opaque-exec block",
            "",
            false,
        ),
        ("write", "--opaque-exec", "", false),
        ("write", "stray", "", false),
    ] {
        let matcher = if target == "write" {
            "Write|Edit"
        } else {
            "Bash"
        };
        let registered =
            |args: &str| hook(format!("atelier git guard {target} {ARGS} {args}").trim_end());
        let hooks = [registered(kept), registered(dropped)];
        for hooks in [hooks.clone(), [hooks[1].clone(), hooks[0].clone()]] {
            let out = update(&with_groups(PROJECT_SETTINGS, &[group(matcher, &hooks)]));
            let left = if is_dropped { 1 } else { 2 };
            assert_eq!(out.commands.len(), left, "{target} {kept:?} {dropped:?}");
        }
    }
}

#[test]
fn a_registration_is_not_dropped_for_one_that_gives_up_earlier() {
    let own = format!("atelier git guard write {ARGS}");
    for (timeout, left) in [
        (json!(9), 2),
        (json!(599), 2),
        (json!(0), 2),
        (json!("900"), 2),
        (json!(null), 2),
        (json!(600), 1),
        (json!(600.5), 1),
        (json!(900), 1),
    ] {
        let changed = json!({ "type": "command", "command": own, "timeout": timeout });
        for hooks in [[changed.clone(), hook(&own)], [hook(&own), changed.clone()]] {
            let fs = with_groups(PROJECT_SETTINGS, &[group("Write|Edit", &hooks)]);
            assert_eq!(update(&fs).commands.len(), left, "{timeout}");
        }
    }
    let pr = "atelier git guard pr";
    let own = json!({ "type": "command", "command": pr, "timeout": 10 });
    for (timeout, left) in [(5, 2), (10, 1), (20, 1)] {
        let hooks = [
            json!({ "type": "command", "command": pr, "timeout": timeout, "statusMessage": "x" }),
            own.clone(),
        ];
        let fs = with_groups(PROJECT_SETTINGS, &[group("Bash", &hooks)]);
        assert_eq!(update(&fs).commands.len(), left, "pr {timeout}");
    }
}

#[test]
fn a_registration_for_another_folder_covers_nothing() {
    for (kept, commands) in [("--project-dir /other", 2), ("", 2), (ARGS, 1)] {
        let hooks = [
            hook(&format!("atelier git guard write {kept} --opaque-exec ask")),
            hook(&format!("atelier git guard write {ARGS}")),
        ];
        let fs = with_groups(PROJECT_SETTINGS, &[group("Write|Edit", &hooks)]);
        assert_eq!(update(&fs).commands.len(), commands, "{kept}");
    }
}

#[test]
fn identical_registrations_leave_one() {
    let own = hook(&format!("atelier git guard write {ARGS}"));
    let fs = with_groups(
        PROJECT_SETTINGS,
        &[
            group("Write|Edit", &[own.clone(), own.clone()]),
            group("Write|Edit", &[own]),
        ],
    );
    let out = update(&fs);
    assert_eq!(out.commands.len(), 1);
    assert_eq!(groups(&fs, PROJECT_SETTINGS).len(), 1);
}

// ---- other settings files ----

#[test]
fn old_registrations_in_other_files_are_listed_and_kept() {
    let old = "atelier git guard write --opaque-exec ask";
    let wrapped = "nice atelier git guard commit";
    let groups = [group("Bash", &[hook(old), hook(wrapped), hook("mine.sh")])];
    let fs = with_groups(LOCAL_SETTINGS, &groups);
    let user = json!({ "hooks": { "PreToolUse": groups } }).to_string();
    fs.set(USER_SETTINGS, &user);

    let out = setup(&fs, Scenario::default());

    let listed: Vec<_> = out
        .elsewhere
        .iter()
        .map(|file| (file.settings_path.clone(), file.commands.clone()))
        .collect();
    let commands = vec![old.to_string(), wrapped.to_string()];
    assert_eq!(
        listed,
        [
            (USER_SETTINGS.to_string(), commands.clone()),
            (LOCAL_SETTINGS.to_string(), commands),
        ]
    );
    assert_eq!(fs.get(USER_SETTINGS), Some(user));
    assert_eq!(fs.write_count(), 1);
}

#[test]
fn a_current_registration_in_the_other_scope_is_not_listed() {
    let fs = MockFs::new();
    setup(&fs, user_scope());
    assert!(setup(&fs, Scenario::default()).elsewhere.is_empty());
}

#[test]
fn another_file_that_cannot_be_read_is_reported() {
    let fs = MockFs::new();
    fs.set(LOCAL_SETTINGS, "{ broken");
    let out = setup(&fs, Scenario::default());
    assert_eq!(out.elsewhere[0].settings_path, LOCAL_SETTINGS);
    assert!(out.elsewhere[0].error.is_some());
    assert_eq!(out.commands.len(), 2);
}

// ---- timeouts Claude Code refuses ----

fn with_timeout(command: &str, timeout: &Value) -> Value {
    json!({ "type": "command", "command": command, "timeout": timeout })
}

fn invalid_timeouts(out: &GuardSetupOutput) -> Value {
    serde_json::to_value(out).unwrap()["invalidTimeouts"].clone()
}

#[test]
fn a_guard_with_a_timeout_that_is_not_above_zero_is_reported_and_kept() {
    let narrowed = format!("atelier git guard write {ARGS}");
    let wrapped = "nice atelier git guard commit";
    for timeout in [json!(0), json!(0.0), json!(-5), json!("900"), json!(null)] {
        for (existing_only, dry_run) in [(false, false), (false, true), (true, false), (true, true)]
        {
            let hooks = [with_timeout(&narrowed, &timeout), hook(&narrowed)];
            let fs = with_groups(
                PROJECT_SETTINGS,
                &[
                    group("Write|Edit", &hooks),
                    group("Bash", &[with_timeout(wrapped, &timeout)]),
                ],
            );
            let scenario = || Scenario {
                existing_only,
                dry_run,
                ..Default::default()
            };
            let out = setup(&fs, scenario());
            let entry = |command: &str| json!({ "settingsPath": PROJECT_SETTINGS, "command": command, "timeout": timeout });
            assert_eq!(
                invalid_timeouts(&out),
                json!([entry(&out.commands[0]), entry(wrapped)]),
                "{timeout} {existing_only} {dry_run}"
            );
            assert_eq!(out.left_as_is, [wrapped]);
            let kept = groups(&fs, PROJECT_SETTINGS);
            assert_eq!(kept[0]["hooks"][0]["timeout"], timeout);
            assert_eq!(kept[1]["hooks"][0], with_timeout(wrapped, &timeout));
            assert_eq!(
                invalid_timeouts(&setup(&fs, scenario())),
                invalid_timeouts(&out)
            );
        }
    }
}

#[test]
fn every_hook_whose_timeout_drops_the_file_is_reported() {
    let of = |events: &[(&str, Value)]| {
        let hooks: serde_json::Map<String, Value> = events
            .iter()
            .map(|(event, hook)| (event.to_string(), json!([{ "hooks": [hook] }])))
            .collect();
        let fs = MockFs::new();
        fs.set(PROJECT_SETTINGS, &json!({ "hooks": hooks }).to_string());
        let out = update(&fs);
        assert!(out.changes.is_empty());
        invalid_timeouts(&out)
    };
    let bad = with_timeout("mine.sh", &json!(0));
    let prompt = json!({ "type": "prompt", "prompt": "ok?", "timeout": -1 });
    let entry = |command: Value, timeout: i32| json!({ "settingsPath": PROJECT_SETTINGS, "command": command, "timeout": timeout });
    assert_eq!(
        of(&[
            ("PermissionRequest", bad.clone()),
            ("PreToolUse", prompt.clone())
        ]),
        json!([entry(Value::Null, -1), entry(json!("mine.sh"), 0)])
    );
    for event in ["PostToolUse", "SessionStart", "Stop", "UserPromptSubmit"] {
        assert_eq!(of(&[(event, bad.clone())]), json!([]), "{event}");
    }
}

#[test]
fn a_timeout_above_zero_is_not_reported() {
    let own = format!("atelier git guard write {ARGS}");
    let hooks = [
        hook(&own),
        with_timeout(&own, &json!(0.5)),
        with_timeout(&own, &json!(9)),
        hook("mine.sh"),
    ];
    let fs = with_groups(PROJECT_SETTINGS, &[group("Write|Edit", &hooks)]);
    assert_eq!(invalid_timeouts(&update(&fs)), json!([]));
}

#[test]
fn a_refused_timeout_in_another_file_is_reported_with_that_file() {
    let fs = MockFs::new();
    setup(&fs, user_scope());
    let mut user: Value = serde_json::from_str(&fs.get(USER_SETTINGS).unwrap()).unwrap();
    let changed = &mut user["hooks"]["PreToolUse"][0]["hooks"][0];
    changed["timeout"] = json!(0);
    let command = changed["command"].clone();
    fs.set(USER_SETTINGS, &user.to_string());
    let wrapped = "nice atelier git guard commit";
    let local = [group("Bash", &[with_timeout(wrapped, &json!(-1))])];
    fs.set(
        LOCAL_SETTINGS,
        &json!({ "hooks": { "PreToolUse": local } }).to_string(),
    );

    let out = setup(&fs, Scenario::default());

    assert_eq!(
        invalid_timeouts(&out),
        json!([
            { "settingsPath": USER_SETTINGS.to_string(), "command": command, "timeout": 0 },
            { "settingsPath": LOCAL_SETTINGS, "command": wrapped, "timeout": -1 },
        ])
    );
    let listed: Vec<_> = out.elsewhere.iter().map(|f| &f.settings_path).collect();
    assert_eq!(listed, [LOCAL_SETTINGS]);
    assert_eq!(fs.get(USER_SETTINGS), Some(user.to_string()));
}
