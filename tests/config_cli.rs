use assert_cmd::Command;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::process::{Command as Process, Stdio};
use tempfile::TempDir;

struct Home(TempDir);

struct Outcome {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Home {
    fn new() -> Self {
        Home(TempDir::new().unwrap())
    }

    fn with_config(content: impl ToString) -> Self {
        let home = Self::new();
        fs::create_dir(home.folder()).unwrap();
        fs::write(home.path(), content.to_string()).unwrap();
        home
    }

    fn folder(&self) -> PathBuf {
        self.0.path().join(".atelier")
    }

    fn path(&self) -> PathBuf {
        self.folder().join("config.json")
    }

    fn text(&self) -> String {
        fs::read_to_string(self.path()).unwrap()
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.text()).unwrap()
    }

    fn run(&self, args: &[&str]) -> Outcome {
        let output = Command::cargo_bin("atelier")
            .unwrap()
            .env("HOME", self.0.path())
            .arg("config")
            .args(args)
            .output()
            .unwrap();
        Outcome {
            code: output.status.code().unwrap(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }

    fn code(&self, args: &[&str]) -> i32 {
        self.run(args).code
    }
}

#[test]
fn set_replaces_the_whole_list_and_get_prints_one_per_line() {
    let home = Home::new();
    assert_eq!(home.code(&["set", "repos", "example-org/old"]), 0);
    assert_eq!(
        home.code(&["set", "repos", "example-org/app", "octocat/hello.world"]),
        0
    );

    let got = home.run(&["get", "repos"]);
    assert_eq!(
        (got.code, got.stdout.as_str()),
        (0, "example-org/app\noctocat/hello.world\n")
    );
    assert_eq!(
        home.json(),
        json!({"schema": 1, "repos": ["example-org/app", "octocat/hello.world"]})
    );
}

#[test]
fn get_falls_back_to_the_default_and_exits_one_without_a_value() {
    let home = Home::new();
    assert_eq!(home.run(&["get", "jobs.intake.checks"]).stdout, "new\n");
    assert_eq!(home.run(&["get", "jobs.health.checks"]).stdout, "health\n");

    let missing = home.run(&["get", "account"]);
    assert_eq!((missing.code, missing.stdout.as_str()), (1, ""));
    assert!(missing.stderr.contains("값이 없습니다"));
    assert!(!home.folder().exists());
}

#[test]
fn unset_returns_a_key_to_its_default() {
    let home = Home::new();
    home.run(&["set", "jobs.intake.checks", "new.issue"]);
    assert_eq!(
        home.run(&["get", "jobs.intake.checks"]).stdout,
        "new.issue\n"
    );

    assert_eq!(home.code(&["set", "--unset", "jobs.intake.checks"]), 0);
    assert_eq!(home.run(&["get", "jobs.intake.checks"]).stdout, "new\n");
    assert_eq!(home.code(&["set", "--unset", "account"]), 0);
}

#[test]
fn argument_errors_exit_two_without_touching_the_home() {
    let home = Home::new();
    for args in [
        &[][..],
        &["set", "account"],
        &["set", "account", "octocat", "hubot"],
        &["set", "--unset", "account", "octocat"],
        &["set", "color", "blue"],
        &["get", "jobs.sweep.checks"],
        &["get", "schema"],
    ] {
        assert_eq!(home.code(args), 2, "{args:?}");
    }
    assert!(!home.folder().exists());
}

#[test]
fn malformed_values_are_rejected_before_writing() {
    let home = Home::new();
    let long = "a".repeat(129);
    for (key, value) in [
        ("repos", "-org/app"),
        ("repos", "_org/app"),
        ("repos", "example-org/.."),
        ("repos", "example-org/."),
        ("repos", "example org/app"),
        ("repos", "example-org/app "),
        ("repos", "github.com/example-org/app"),
        ("repos", "https://github.com/example-org/app"),
        ("repos", "app"),
        ("repos", ""),
        ("account", "-octocat"),
        ("account", "octo\ncat"),
        ("account", ""),
        ("jobs.intake.bot", &long),
        ("paths.gh", "bin/gh"),
        ("paths.gh", "~/bin/gh"),
        ("jobs.intake.checks", "pr"),
    ] {
        let outcome = home.run(&["set", key, "--", value]);
        assert_eq!(outcome.code, 3, "{key}={value:?}: {}", outcome.stderr);
        assert!(outcome.stderr.contains(key), "{}", outcome.stderr);
    }
    assert_eq!(
        home.code(&["set", "repos", "example-org/app", "Example-Org/App"]),
        3
    );
    assert!(!home.path().exists());
}

#[test]
fn an_owner_name_may_contain_an_underscore() {
    let home = Home::new();
    assert_eq!(home.code(&["set", "repos", "octocat_example/app"]), 0);
    assert_eq!(home.run(&["get", "repos"]).stdout, "octocat_example/app\n");
}

#[test]
fn a_missing_executable_is_saved_with_a_warning() {
    let home = Home::new();
    let outcome = home.run(&["set", "paths.gh", "/nonexistent/gh"]);
    assert_eq!(outcome.code, 0);
    assert!(outcome.stderr.contains("경고"));
    assert_eq!(home.json()["paths"]["gh"], "/nonexistent/gh");
}

#[test]
fn unknown_entries_survive_a_write_and_are_listed_as_warnings() {
    let original = json!({
        "future": {"nested": [{"deep": true}]},
        "schema": 1,
        "paths.gh": "/usr/bin/gh",
        "paths": {"glab": "/usr/bin/glab"},
        "jobs": {
            "intake": {"checks": ["new", "pr"], "deadline": {"hours": 4}},
            "sweep": {"checks": ["stuck"]}
        }
    });
    let home = Home::with_config(&original);

    assert_eq!(home.code(&["set", "jobs.intake.bot", "bot-1"]), 0);

    let mut expected = original;
    expected["jobs"]["intake"]["bot"] = "bot-1".into();
    assert_eq!(home.text(), format!("{expected:#}\n"));

    let list = home.run(&["list"]);
    assert_eq!(list.code, 0);
    for name in [
        "\"future\"",
        "\"paths.gh\"",
        "\"paths.glab\"",
        "\"jobs.intake.deadline\"",
        "\"jobs.sweep\"",
        "\"pr\"",
    ] {
        assert!(list.stderr.contains(name), "{name}: {}", list.stderr);
    }
    assert_eq!(list.stderr.lines().count(), 6);
}

#[test]
fn list_shows_every_key_and_marks_defaults() {
    let home = Home::with_config(json!({"schema": 1, "repos": ["example-org/app", "octocat/b"]}));
    assert_eq!(
        home.run(&["list"]).stdout,
        "repos = example-org/app octocat/b\n\
         account = (없음)\n\
         paths.gh = (없음)\n\
         paths.orca = (없음)\n\
         jobs.intake.checks = new (기본값)\n\
         jobs.intake.bot = (없음)\n\
         jobs.health.checks = health (기본값)\n\
         jobs.health.bot = (없음)\n"
    );
}

#[test]
fn unusable_settings_exit_three_and_keep_their_bytes() {
    for content in [
        "",
        "{\"schema\": 1,",
        "{}",
        "{\"schema\":2, \"repos\":[]}",
        "{\"schema\":1, \"repos\":\"example-org/app\"}",
        "{\"schema\":1, \"repos\":[\"../app\"]}",
        "{\"schema\":1, \"jobs\":[]}",
    ] {
        let home = Home::with_config(content);
        for args in [
            &["get", "account"][..],
            &["list"],
            &["set", "account", "octocat"],
        ] {
            assert_eq!(home.code(args), 3, "{content:?} {args:?}");
        }
        assert_eq!(home.text(), content);
    }
}

#[test]
fn set_repairs_the_key_it_replaces() {
    let home = Home::with_config(json!({"schema": 1, "account": 5}));
    assert_eq!(home.code(&["set", "account", "octocat"]), 0);
    assert_eq!(home.json()["account"], "octocat");
}

#[test]
fn two_jobs_cannot_own_the_same_rule_and_unit() {
    let home = Home::with_config(json!({"schema": 1, "repos": ["example-org/app"]}));
    let before = home.text();

    let outcome = home.run(&["set", "jobs.health.checks", "health", "new.issue"]);

    assert_eq!(outcome.code, 3);
    for part in ["intake", "health", "new.issue", "example-org/app"] {
        assert!(outcome.stderr.contains(part), "{part}: {}", outcome.stderr);
    }
    assert_eq!(home.text(), before);
}

#[test]
fn a_family_and_its_rule_in_one_job_do_not_conflict() {
    let home = Home::with_config(json!({"schema": 1, "repos": ["example-org/app"]}));
    assert_eq!(
        home.code(&["set", "jobs.intake.checks", "new", "new.issue"]),
        0
    );
}

#[test]
fn concurrent_sets_of_different_keys_all_survive() {
    let home = Home::new();
    let settings = [
        ("repos", "example-org/app"),
        ("account", "octocat"),
        ("paths.gh", "/bin/sh"),
        ("paths.orca", "/bin/sh"),
        ("jobs.intake.bot", "bot-1"),
        ("jobs.health.bot", "bot-2"),
    ];
    let children: Vec<_> = settings
        .iter()
        .map(|(key, value)| {
            Process::new(env!("CARGO_BIN_EXE_atelier"))
                .args(["config", "set", key, value])
                .env("HOME", home.0.path())
                .stderr(Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    for (key, value) in settings {
        assert_eq!(home.run(&["get", key]).stdout, format!("{value}\n"));
    }
}

#[test]
fn a_write_cut_short_keeps_the_original_and_leaves_no_temporary_file() {
    let home = Home::with_config(json!({"schema": 1, "future": "x".repeat(8192)}));
    let before = home.text();

    let status = Process::new("/bin/sh")
        .args(["-c", "trap '' XFSZ; ulimit -f 1; exec \"$0\" \"$@\""])
        .arg(env!("CARGO_BIN_EXE_atelier"))
        .args(["config", "set", "account", "octocat"])
        .env("HOME", home.0.path())
        .stderr(Stdio::null())
        .status()
        .unwrap();

    assert_eq!(status.code(), Some(3));
    assert_eq!(home.text(), before);
    let mut names: Vec<_> = fs::read_dir(home.folder())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["config.json", "config.json.atelier.lock"]);
}

#[test]
fn an_unusable_home_exits_three() {
    for home in ["", "relative"] {
        Command::cargo_bin("atelier")
            .unwrap()
            .env("HOME", home)
            .args(["config", "list"])
            .assert()
            .code(3);
    }
}

#[test]
fn a_value_that_cannot_be_printed_is_not_a_success() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let status = Process::new(env!("CARGO_BIN_EXE_atelier"))
        .args(["config", "get", "jobs.intake.checks"])
        .env("HOME", TempDir::new().unwrap().path())
        .stdout(writer)
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(5));
}
