//! `ade plugin install` as the binary, with a fake `orca` and a fake `gh`.

mod ade_binary;
mod ade_support;
mod check_home;
mod fake_command;
mod orca_inside;

use ade_binary::{assert_ends, in_terminal, Ade};
use atelier::ade::core::texts::texts;
use atelier::config::core::key::Job;
use atelier::shared::store::{AtelierHome, LOCK_WAIT};
use check_home::{issue, Outcome, APP, OTHER};
use fake_command::add_command;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

const INSTALL: [&str; 3] = ["plugin", "install", "--orca"];

fn install(ade: &Ade, args: &[&str]) -> Outcome {
    ade.run(&mut ade.command(&[&INSTALL, args].concat()))
}

#[test]
fn answer_as_orca() {
    ade_binary::answer();
}

#[test]
fn an_install_registers_and_a_second_one_changes_nothing() {
    let ade = Ade::new();
    let mut command = ade.command(&[&INSTALL[..], &["--repo", APP, "--yes"]].concat());
    command
        .env("ORCA_ENVIRONMENT", "local")
        .env("ORCA_PANE", "x");
    let first = ade.run(&mut command);
    assert_ends(&first, 0, &["atelier/intake: 켜짐", "atelier/health: 켜짐"]);
    assert_eq!(first.stderr, "");
    let automations = ade.automations();
    for (automation, job) in automations.iter().zip(Job::ALL) {
        assert_eq!(automation["precheck"]["command"], texts(job).precheck);
        assert_eq!(automation["prompt"], texts(job).prompt);
        assert_eq!(automation["enabled"], true);
    }
    assert_eq!(automations.len(), 2);
    let env = fs::read_to_string(ade.at("bin/orca.env")).unwrap();
    assert!(!env.contains("ORCA_"), "{env}");

    let config = fs::read(ade.at(".atelier/config.json")).unwrap();
    let config: Value = serde_json::from_slice(&config).unwrap();
    let path = |name: &str| ade.at("bin").join(name).to_str().unwrap().to_string();
    assert_eq!(
        config["paths"],
        json!({"gh": path("gh"), "orca": path("orca")})
    );
    assert_eq!(config["account"], "octocat");
    for file in ["config.json", "install.json", "ade-install.lock"] {
        let mode = fs::metadata(ade.at(".atelier").join(file))
            .unwrap()
            .permissions();
        assert_eq!(mode.mode() & 0o777, 0o600, "{file}");
    }

    let before = ade.0.snapshot();
    for args in [&["--yes"][..], &[]] {
        assert_ends(&install(&ade, args), 0, &["바꿀 것이 없습니다"]);
    }
    assert_eq!(ade.automations(), automations);
    let kept = |name: &str| ade.0.snapshot()[&ade.at(name)] == before[&ade.at(name)];
    assert!(kept(".atelier/config.json") && kept(".atelier/install.json"));
}

#[test]
fn a_run_that_only_shows_the_plan_leaves_no_trace() {
    let ade = Ade::new();
    fs::write(ade.at("bin/orca.bots"), "").unwrap();
    for (args, code) in [
        (&[][..], 1),
        (&["--dry-run"], 0),
        (&["--dry-run", "--yes"], 0),
    ] {
        let shown = install(&ade, &[&["--repo", APP], args].concat());
        let parts = [
            "봇: 정하지 않았습니다",
            "아무것도 바꾸지 않았습니다",
            "`--yes`",
        ];
        assert_ends(&shown, code, &parts);
        assert!(!ade.at(".atelier").exists());
    }
    let folders = fs::read_to_string(ade.at("bin/orca.folders")).unwrap();
    let home = fs::canonicalize(ade.at("")).unwrap();
    assert!(folders.lines().all(|folder| Path::new(folder) == home));
    assert_ends(
        &install(&ade, &["--yes"]),
        2,
        &["assistant (ID bot-1), helper (ID bot-2)"],
    );
    assert_eq!(ade.automations(), [Value::Null; 0]);
}

#[test]
fn a_dry_run_that_cannot_make_a_plan_ends_with_1() {
    let ade = Ade::new();
    assert_ends(&install(&ade, &["--repo", APP, "--yes"]), 0, &[]);
    fs::write(ade.at(".atelier/install.json"), "{").unwrap();
    for args in [&["--dry-run"][..], &["--yes"]] {
        assert_ends(&install(&ade, args), 1, &["install.json"]);
    }
}

#[test]
fn an_orca_that_is_off_is_to_be_started_first() {
    let ade = Ade::new();
    fs::write(ade.at("bin/orca.off"), "").unwrap();
    let ended = install(&ade, &["--repo", APP, "--yes"]);
    assert_ends(&ended, 1, &["할 일:", "Orca 앱을 켜세요"]);
    assert!(!ade.at(".atelier/config.json").exists());
    fs::remove_file(ade.at("bin/orca.off")).unwrap();
    assert_ends(&install(&ade, &["--repo", APP, "--yes"]), 0, &[]);
}

#[test]
fn a_missing_or_wrong_argument_ends_with_2() {
    let ade = Ade::new();
    for args in [
        &["plugin", "install"][..],
        &["plugin", "install", "--yes"],
        &["plugin", "install", "--orca", "--repo", "app"],
        &["plugin", "install", "--orca", "--bot"],
        &["plugin", "install", "--orca", "--model", "x"],
    ] {
        assert_eq!(ade.run(&mut ade.command(args)).code, 2, "{args:?}");
    }
    assert!(!ade.orca_was_called());
    assert_ends(
        &install(&ade, &["--bot", "nobody", "--yes"]),
        2,
        &["assistant"],
    );
    assert!(!ade.at(".atelier/config.json").exists());
}

#[test]
fn variables_that_point_at_another_computer_stop_the_install() {
    for (name, value, stops) in [
        ("ORCA_ENVIRONMENT", "", false),
        ("ORCA_ENVIRONMENT", "local", false),
        ("ORCA_ENVIRONMENT", "far-secret", true),
        ("ORCA_PAIRING_CODE", "", false),
        ("ORCA_PAIRING_CODE", "far-secret", true),
        ("ORCA_PAIRING_CODE", "local", true),
    ] {
        let ade = Ade::new();
        for mode in ["--dry-run", "--yes"] {
            let mut command = ade.command(&[&INSTALL[..], &["--repo", APP, mode]].concat());
            let ended = ade.run(command.env(name, value));
            if stops {
                let again = "env -u ORCA_ENVIRONMENT -u ORCA_PAIRING_CODE \
                             atelier ade plugin install --orca --repo example-org/app";
                assert_ends(&ended, 2, &[name, again]);
                assert!(!(ended.stdout + &ended.stderr).contains("secret"));
                assert!(!ade.orca_was_called() && !ade.at(".atelier").exists());
            } else {
                assert_ends(&ended, 0, &[]);
            }
        }
    }
}

#[test]
fn the_test_before_turning_on_sees_only_what_an_automation_would() {
    let ade = Ade::new();
    fs::remove_file(ade.at(".local/bin/atelier")).unwrap();
    let body = "[ \"$1\" = check ] || exit 9\n\
                echo \"$*\" >> \"$0.calls\"\n\
                env > \"$0.env\"\n\
                pwd -P > \"$0.folder\"\n\
                [ \"$2\" = baseline ] && exit 0\n\
                [ \"$3\" = health ] && exit 1\n\
                echo 'the reason' >&2; exit 5\n";
    add_command(&ade.at(".local/bin/atelier"), body);
    let mut command = ade.command(&[&INSTALL[..], &["--repo", APP, "--yes"]].concat());
    let ended = ade.run(command.env("GH_TOKEN", "given"));
    assert_ends(
        &ended,
        1,
        &["실패:", "종료 코드 5", "the reason", "atelier/intake: 꺼짐"],
    );
    let read = |kind: &str| {
        let path = ade.at(".local/bin").join(format!("atelier.{kind}"));
        fs::read_to_string(path).unwrap()
    };
    let calls = "check baseline intake\ncheck run intake\ncheck run health\n";
    assert_eq!(read("calls"), calls);
    let env = read("env");
    let given = |name: &str| env.lines().any(|line| line.starts_with(name));
    assert!(given("PATH=/usr/bin:/bin") && given("HOME="));
    assert!(!given("GH_TOKEN") && !given("ORCA_"), "{env}");
    let folder = fs::canonicalize(ade.at(".atelier")).unwrap();
    assert_eq!(Path::new(read("folder").trim_end()), folder);
}

#[test]
fn only_one_install_at_a_time_and_checks_go_on() {
    let ade = Ade::new();
    assert_ends(&install(&ade, &["--repo", APP, "--yes"]), 0, &[]);
    let home = AtelierHome::new(Some(ade.at("").into())).unwrap();
    let lock = home.lock("ade-install", LOCK_WAIT).unwrap();
    fs::remove_file(ade.at("bin/orca.args")).unwrap();

    let mut check = Command::new(env!("CARGO_BIN_EXE_atelier"));
    check.args(["check", "run", "intake"]).env_clear();
    check.env("HOME", ade.at("")).env("PATH", "/usr/bin:/bin");
    assert_eq!(ade.run(&mut check).code, 1);
    assert_ends(&install(&ade, &["--dry-run"]), 0, &[]);
    fs::remove_file(ade.at("bin/orca.args")).unwrap();
    let busy = install(&ade, &["--yes"]);
    assert!(
        busy.stderr.starts_with("오류[lock_busy]: "),
        "{}",
        busy.stderr
    );
    assert_ends(&busy, 1, &[]);
    assert!(!ade.orca_was_called());
    drop(lock);
    assert_ends(&install(&ade, &["--yes"]), 0, &[]);
}

#[test]
fn two_installs_at_once_register_each_automation_once() {
    let ade = Ade::new();
    let both = || ade.command(&[&INSTALL[..], &["--repo", APP, "--yes"]].concat());
    let children = [(); 2].map(|()| {
        let mut command = both();
        command.stdout(std::process::Stdio::null());
        command.stderr(std::process::Stdio::null()).spawn().unwrap()
    });
    for mut child in children {
        assert!(matches!(child.wait().unwrap().code(), Some(0 | 1)));
    }
    assert_eq!(ade.automations().len(), 2);
    assert_ends(&install(&ade, &["--yes"]), 0, &[]);
}

#[test]
fn a_configured_orca_that_is_missing_is_told() {
    let ade = Ade::new();
    let missing = ade.at("missing/orca").to_str().unwrap().to_string();
    ade.0
        .configure(json!({"schema": 1, "paths": {"orca": missing}}));
    let ended = install(&ade, &["--yes"]);
    let looked = "찾아본 곳: 설정의 paths.orca. 정하지 않았으면 PATH와 /Applications/Orca.app/";
    assert_ends(
        &ended,
        1,
        &["할 일:", "atelier config set paths.orca", looked],
    );
    let shown = format!("{}{}", ended.stdout, ended.stderr);
    assert!(!shown.contains(ade.at("").to_str().unwrap()), "{shown}");
    assert!(!ade.orca_was_called());
}

#[test]
fn a_report_that_nobody_reads_is_not_a_success() {
    let ade = Ade::new();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let mut command = ade.command(&[&INSTALL[..], &["--dry-run"]].concat());
    let code = command.stdout(writer).status().unwrap().code();
    assert_eq!(code, Some(1));
}

#[test]
fn a_terminal_is_asked_before_anything_changes() {
    for (answer, code, registered) in [("n\n", 1, 0), ("\u{4}", 1, 0), ("y\n", 0, 2)] {
        let ade = Ade::new();
        let command = ade.command(&[&INSTALL[..], &["--repo", APP]].concat());
        let (ended, shown) = in_terminal(command, answer);
        assert_eq!(ended, Some(code), "{shown}");
        assert!(shown.contains("계속할까요? [y/N]"), "{shown}");
        assert_eq!(ade.automations().len(), registered);
    }
}

#[test]
fn work_that_is_dropped_with_its_repo_is_told() {
    let ade = Ade::new();
    let said = install(&ade, &["--repo", APP, "--yes"]);
    assert_ends(&said, 0, &["열린 이슈 1건"]);
    ade.0.lists(APP, "open", &[issue(APP, 11), issue(APP, 10)]);
    assert_eq!(ade.0.code(&["run", "intake"]), 0);

    let config = fs::read(ade.at(".atelier/config.json")).unwrap();
    let mut config: Value = serde_json::from_slice(&config).unwrap();
    config["repos"] = json!([OTHER]);
    ade.0.configure(config);
    ade.0.lists(OTHER, "all", &[issue(OTHER, 1)]);
    ade.0.lists(OTHER, "open", &[]);
    let told = ["설정에서 빠져", APP, "대기 1건"];
    assert_ends(&install(&ade, &["--yes"]), 0, &told);
}

#[test]
fn a_check_that_this_version_does_not_know_keeps_a_new_automation_off() {
    let ade = Ade::new();
    let with_checks = |config: &mut Value, checks: Value| {
        config["jobs"] = json!({"intake": {"checks": checks}});
        ade.0.configure(&*config);
    };
    let mut config = json!({"schema": 1});
    with_checks(&mut config, json!(["new", "new.discord"]));
    let ended = install(&ade, &["--repo", APP, "--yes"]);
    let told = [
        "시험이 실패했습니다",
        "종료 코드 3",
        "모르는 점검이라 건너뜁니다: \"new.discord\"",
        "atelier를 업데이트하세요",
        "atelier/intake: 꺼짐",
        "atelier/health: 켜짐",
    ];
    assert_ends(&ended, 1, &told);
    let is_on = |name: &str| {
        let automations = ade.automations();
        let mut found = automations.iter().filter(|it| it["name"] == name);
        found.next().unwrap()["enabled"].clone()
    };
    assert_eq!(is_on("atelier/intake"), false);

    let config = fs::read(ade.at(".atelier/config.json")).unwrap();
    let mut config: Value = serde_json::from_slice(&config).unwrap();
    with_checks(&mut config, json!(["new"]));
    assert_ends(&install(&ade, &["--yes"]), 0, &["atelier/intake: 켜짐"]);
    assert_eq!(is_on("atelier/intake"), true);
    assert_eq!(ade.automations().len(), 2);
}

#[test]
fn an_orca_outside_the_test_is_refused_before_atelier_starts() {
    let ade = Ade::new();
    let outside = tempfile::TempDir::new().unwrap();
    let theirs = outside.path().join("orca");
    add_command(&theirs, ": > \"$0.ran\"");
    let refuses = |change: &dyn Fn(&mut Command)| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_atelier"));
        command
            .args(["ade", "plugin", "install", "--orca"])
            .env_clear();
        command.env("HOME", ade.at("")).env("PATH", ade.at("bin"));
        change(&mut command);
        let run = std::panic::AssertUnwindSafe(|| ade.run(&mut command));
        assert!(std::panic::catch_unwind(run).is_err());
    };
    refuses(&|command| {
        command.env("PATH", outside.path());
    });
    // Without one in PATH, atelier looks in the macOS app.
    refuses(&|command| {
        command.env("PATH", "/nonexistent");
    });
    refuses(&|command| {
        command.env_remove("PATH");
    });
    let configured = json!({"schema": 1, "paths": {"orca": theirs}});
    ade.0.configure(&configured);
    refuses(&|_| {});
    let started = std::panic::AssertUnwindSafe(|| ade.command(&INSTALL));
    assert!(std::panic::catch_unwind(started).is_err());
    assert!(!outside.path().join("orca.ran").exists());
    assert!(!ade.orca_was_called());

    orca_inside::point_at_no_orca(&ade.at(""));
    refuses(&|command| {
        command
            .env("HOME", outside.path())
            .env("PATH", outside.path());
    });
    assert_ends(&install(&ade, &["--yes"]), 1, &["paths.orca"]);
}

#[test]
fn the_help_tells_which_profile_to_use() {
    let help = Ade::new()
        .command(&["plugin", "install", "--help"])
        .output();
    let help = String::from_utf8(help.unwrap().stdout).unwrap();
    assert!(help.contains("Orca profile"), "{help}");
}
