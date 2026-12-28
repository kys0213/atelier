//! The binary with a fake `orca` and a fake `gh`, in a temporary HOME.

mod ade_support;
mod check_home;
mod fake_command;
mod orca_inside;

use ade_support::orca::{bot, World};
use atelier::ade::core::texts::texts;
use atelier::config::core::key::Job;
use atelier::shared::exec;
use atelier::shared::store::{AtelierHome, LOCK_WAIT};
use atelier::sources::orca::{Automation, ContentChange, NewAutomation, Orca as _};
use check_home::{issue, Home, Outcome, APP, OTHER};
use fake_command::add_command;
use orca_inside::assert_command_inside;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{Read as _, Write as _};
use std::os::fd::{FromRawFd as _, OwnedFd};
use std::os::unix::fs::{symlink, PermissionsExt as _};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Seconds after which a program under test is ended.
const LIMIT: u32 = 120;
const FAKE: &str = "ATELIER_TEST_FAKE_ORCA";
const INSTALL: [&str; 3] = ["plugin", "install", "--orca"];

struct Ade(Home);

impl Ade {
    fn new() -> Self {
        let ade = Ade(Home::new());
        let test = std::env::current_exe().unwrap();
        // The tests of this file answer for `orca`; see `answer_as_orca`.
        let body = format!(
            "printf '%s\\0' \"$@\" > \"$0.args\"\n\
             env > \"$0.env\"\n\
             pwd -P >> \"$0.folders\"\n\
             rm -f \"$0.answer\"\n\
             {FAKE}=\"$0\" '{}' --exact answer_as_orca > /dev/null 2>&1\n\
             cat \"$0.answer\"\n",
            test.display()
        );
        add_command(&ade.at("bin/orca"), &body);
        ade.login("octocat");
        ade.0.lists(APP, "all", &[issue(APP, 10)]);
        ade.0.lists(APP, "open", &[issue(APP, 10)]);
        fs::create_dir_all(ade.at(".local/bin")).unwrap();
        let program = env!("CARGO_BIN_EXE_atelier");
        symlink(program, ade.at(".local/bin/atelier")).unwrap();
        ade
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.at(name)
    }

    fn login(&self, login: &str) {
        fs::write(self.at("bin/gh.answers/login"), format!("{login}\n")).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_atelier"));
        command.arg("ade").args(args).env_clear();
        command.env("HOME", self.at("")).current_dir(self.at(""));
        let path = format!("{}:/usr/bin:/bin", self.at("bin").display());
        command.env("PATH", path);
        let limit = || {
            // SAFETY: the call has no preconditions, also between fork and exec.
            unsafe { libc::alarm(LIMIT) };
            Ok(())
        };
        // SAFETY: `limit` only makes a call that is safe in a signal handler.
        unsafe { command.pre_exec(limit) };
        assert_command_inside(&self.at(""), &command);
        command
    }

    fn run(&self, command: &mut Command) -> Outcome {
        assert_command_inside(&self.at(""), command);
        let limit = Duration::from_secs(LIMIT.into());
        let ended = exec::run(command, &self.at(""), limit).unwrap();
        Outcome {
            code: ended.code.unwrap(),
            stdout: String::from_utf8(ended.stdout).unwrap(),
            stderr: String::from_utf8(ended.stderr).unwrap(),
        }
    }

    fn install(&self, args: &[&str]) -> Outcome {
        self.run(&mut self.command(&[&INSTALL, args].concat()))
    }

    fn automations(&self) -> Vec<Value> {
        let stored = fs::read(self.at("bin/orca.stored")).unwrap_or_else(|_| b"[]".to_vec());
        serde_json::from_slice(&stored).unwrap()
    }

    fn orca_was_called(&self) -> bool {
        self.at("bin/orca.args").exists()
    }
}

#[track_caller]
fn assert_ends(outcome: &Outcome, code: i32, parts: &[&str]) {
    let all = format!("{}{}", outcome.stdout, outcome.stderr);
    assert_eq!(outcome.code, code, "{all}");
    for part in parts {
        assert!(all.contains(part), "no {part:?} in\n{all}");
    }
}

fn to_json(automation: &Automation) -> Value {
    let precheck = automation.precheck.as_ref().unwrap();
    json!({
        "id": automation.id, "name": automation.name, "prompt": automation.prompt,
        "precheck": {"command": precheck.command, "timeoutSeconds": precheck.timeout_seconds},
        "rrule": automation.rrule, "enabled": automation.enabled,
        "bot": {"botId": automation.bot.as_ref().unwrap().id},
        "updatedAt": 1, "resultsTo": "chat",
    })
}

/// Not a test of its own: the fake `orca` runs it to get its answer.
#[test]
fn answer_as_orca() {
    let Some(fake) = std::env::var_os(FAKE) else {
        return;
    };
    let beside = |kind: &str| PathBuf::from(format!("{}.{kind}", fake.to_str().unwrap()));
    let args = fs::read_to_string(beside("args")).unwrap();
    let args: Vec<_> = args.strip_suffix('\0').unwrap().split('\0').collect();
    let world = World::new();
    if beside("bots").exists() {
        world.bots.borrow_mut().push(bot(2, "helper"));
    }
    let stored = fs::read(beside("stored")).unwrap_or_else(|_| b"[]".to_vec());
    let stored: Vec<Automation> = serde_json::from_slice(&stored).unwrap();
    let after = |flag: &str| {
        let at = args.iter().position(|arg| *arg == flag);
        at.map(|at| args[at + 1])
    };
    let made = stored.len();
    *world.automations.borrow_mut() = stored;
    let result = match args[..] {
        // As the source of Orca 1.4.324 answers for an app that is not running.
        ["status", "--json"] if beside("off").exists() => json!({
            "app": {"running": false, "pid": null},
            "runtime": {"state": "not_running", "reachable": false, "runtimeId": null},
        }),
        ["status", "--json"] => json!({
            "app": {"running": true},
            "runtime": {"reachable": true, "appVersion": "1.4.323"},
        }),
        ["bot", "list", "--json"] => {
            let bots = world.bots.borrow();
            let bots = bots.iter();
            let bots = bots.map(|b| json!({"id": b.id, "name": b.name, "paused": b.paused}));
            json!({"bots": bots.collect::<Vec<_>>()})
        }
        ["automations", "list", "--json"] => {
            let automations = world.automations.borrow();
            json!({"automations": automations.iter().map(to_json).collect::<Vec<_>>()})
        }
        ["automations", "create", ..] => {
            assert!(args.contains(&"--disabled"));
            let new = NewAutomation {
                name: after("--name").unwrap(),
                schedule: after("--trigger").unwrap(),
                prompt: after("--prompt").unwrap(),
                bot: after("--bot").unwrap(),
                precheck: after("--precheck").unwrap(),
            };
            world.create(&new).unwrap();
            let mut automations = world.automations.borrow_mut();
            automations.last_mut().unwrap().id = format!("auto-{}", made + 1);
            json!({})
        }
        ["automations", "edit", id, "--enabled", "--json"] => {
            world.set_enabled(id, true).unwrap();
            json!({})
        }
        ["automations", "edit", id, "--precheck", precheck, "--json"] => {
            world
                .set_content(id, ContentChange::Precheck(precheck))
                .unwrap();
            json!({})
        }
        _ => panic!("{args:?}"),
    };
    let automations = world.automations.borrow();
    let automations: Vec<_> = automations.iter().map(to_json).collect();
    fs::write(beside("stored"), json!(automations).to_string()).unwrap();
    let answer = json!({"ok": true, "result": result});
    fs::write(beside("answer"), answer.to_string()).unwrap();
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
    assert_ends(&ade.install(&["--yes"]), 0, &["바꿀 것이 없습니다"]);
    assert_eq!(ade.automations(), automations);
    let kept = |name: &str| ade.0.snapshot()[&ade.at(name)] == before[&ade.at(name)];
    assert!(kept(".atelier/config.json") && kept(".atelier/install.json"));
}

#[test]
fn a_run_that_only_shows_the_plan_leaves_no_trace() {
    let ade = Ade::new();
    fs::write(ade.at("bin/orca.bots"), "").unwrap();
    for args in [&[][..], &["--dry-run"], &["--dry-run", "--yes"]] {
        let shown = ade.install(&[&["--repo", APP], args].concat());
        let parts = ["봇: 정하지 않았습니다", "아무것도 바꾸지 않았습니다"];
        assert_ends(&shown, 0, &parts);
        assert!(!ade.at(".atelier").exists());
    }
    let folders = fs::read_to_string(ade.at("bin/orca.folders")).unwrap();
    let home = fs::canonicalize(ade.at("")).unwrap();
    assert!(folders.lines().all(|folder| Path::new(folder) == home));
    assert_ends(
        &ade.install(&["--yes"]),
        2,
        &["assistant (ID bot-1), helper (ID bot-2)"],
    );
    assert_eq!(ade.automations(), [Value::Null; 0]);
}

#[test]
fn an_orca_that_is_off_is_to_be_started_first() {
    let ade = Ade::new();
    fs::write(ade.at("bin/orca.off"), "").unwrap();
    let ended = ade.install(&["--repo", APP, "--yes"]);
    assert_ends(&ended, 1, &["할 일:", "Orca 앱을 켜세요"]);
    assert!(!ade.at(".atelier/config.json").exists());
    fs::remove_file(ade.at("bin/orca.off")).unwrap();
    assert_ends(&ade.install(&["--repo", APP, "--yes"]), 0, &[]);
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
        &ade.install(&["--bot", "nobody", "--yes"]),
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
    assert_ends(&ade.install(&["--repo", APP, "--yes"]), 0, &[]);
    let home = AtelierHome::new(Some(ade.at("").into())).unwrap();
    let lock = home.lock("ade-install", LOCK_WAIT).unwrap();
    fs::remove_file(ade.at("bin/orca.args")).unwrap();

    let mut check = Command::new(env!("CARGO_BIN_EXE_atelier"));
    check.args(["check", "run", "intake"]).env_clear();
    check.env("HOME", ade.at("")).env("PATH", "/usr/bin:/bin");
    assert_eq!(ade.run(&mut check).code, 1);
    assert_ends(&ade.install(&["--dry-run"]), 0, &[]);
    fs::remove_file(ade.at("bin/orca.args")).unwrap();
    let busy = ade.install(&["--yes"]);
    assert!(
        busy.stderr.starts_with("오류[lock_busy]: "),
        "{}",
        busy.stderr
    );
    assert_ends(&busy, 1, &[]);
    assert!(!ade.orca_was_called());
    drop(lock);
    assert_ends(&ade.install(&["--yes"]), 0, &[]);
}

#[test]
fn two_installs_at_once_register_each_automation_once() {
    let ade = Ade::new();
    let install = || ade.command(&[&INSTALL[..], &["--repo", APP, "--yes"]].concat());
    let children = [(); 2].map(|()| {
        let mut command = install();
        command.stdout(std::process::Stdio::null());
        command.stderr(std::process::Stdio::null()).spawn().unwrap()
    });
    for mut child in children {
        assert!(matches!(child.wait().unwrap().code(), Some(0 | 1)));
    }
    assert_eq!(ade.automations().len(), 2);
    assert_ends(&ade.install(&["--yes"]), 0, &[]);
}

#[test]
fn a_configured_orca_that_is_missing_is_told() {
    let ade = Ade::new();
    let missing = ade.at("missing/orca").to_str().unwrap().to_string();
    ade.0
        .configure(json!({"schema": 1, "paths": {"orca": missing}}));
    let ended = ade.install(&["--yes"]);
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

fn terminal() -> (File, OwnedFd) {
    let (mut ours, mut theirs) = (0, 0);
    let null = std::ptr::null_mut();
    // SAFETY: both descriptors are written before they are read, and the other
    // arguments may be null.
    let opened = unsafe { libc::openpty(&mut ours, &mut theirs, null, null as _, null as _) };
    assert_eq!(opened, 0);
    // SAFETY: `openpty` succeeded, and nothing else owns the descriptors.
    unsafe { (File::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs)) }
}

#[test]
fn a_terminal_is_asked_before_anything_changes() {
    for (answer, code, registered) in [("n\n", 1, 0), ("\u{4}", 1, 0), ("y\n", 0, 2)] {
        let ade = Ade::new();
        let (mut ours, theirs) = terminal();
        let mut command = ade.command(&[&INSTALL[..], &["--repo", APP]].concat());
        command.stdin(theirs.try_clone().unwrap());
        command.stdout(theirs.try_clone().unwrap()).stderr(theirs);
        let mut child = command.spawn().unwrap();
        drop(command);
        ours.write_all(answer.as_bytes()).unwrap();
        let mut shown = Vec::new();
        let mut chunk = [0; 4096];
        // Linux ends the reading with an error once the other side is closed.
        while let Ok(count @ 1..) = ours.read(&mut chunk) {
            shown.extend_from_slice(&chunk[..count]);
            assert!(shown.len() < 1 << 20);
        }
        let shown = String::from_utf8_lossy(&shown);
        assert_eq!(child.wait().unwrap().code(), Some(code), "{shown}");
        assert!(shown.contains("계속할까요? [y/N]"), "{shown}");
        assert_eq!(ade.automations().len(), registered);
    }
}

#[test]
fn work_that_is_dropped_with_its_repo_is_told() {
    let ade = Ade::new();
    let said = ade.install(&["--repo", APP, "--yes"]);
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
    assert_ends(&ade.install(&["--yes"]), 0, &told);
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
    let ended = ade.install(&["--repo", APP, "--yes"]);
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
    assert_ends(&ade.install(&["--yes"]), 0, &["atelier/intake: 켜짐"]);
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
    assert_ends(&ade.install(&["--yes"]), 1, &["paths.orca"]);
}
