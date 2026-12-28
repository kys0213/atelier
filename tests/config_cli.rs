use assert_cmd::Command;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt as _};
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
fn get_prints_nothing_but_one_line_for_each_value() {
    let home = Home::with_config(json!({
        "schema": 1,
        "repos": [],
        "account": "monalisa octocat",
        "paths": {"gh": "/opt/my tools/gh"},
        "jobs": {
            "intake": {"checks": ["new", "a\nb\r"], "bot": "bot=1"},
            "health": {"checks": []},
        },
        "later": true,
    }));
    for (key, stdout) in [
        ("account", "monalisa octocat\n"),
        ("paths.gh", "/opt/my tools/gh\n"),
        ("jobs.intake.bot", "bot=1\n"),
        ("jobs.intake.checks", "new\na\\u{a}b\\u{d}\n"),
        ("jobs.health.checks", ""),
        ("repos", ""),
    ] {
        let got = home.run(&["get", key]);
        assert_eq!((got.code, got.stdout.as_str()), (0, stdout), "{key}");
        assert_eq!(got.stderr, "", "{key}");
    }
    let missing = home.run(&["get", "jobs.health.bot"]);
    assert_eq!((missing.code, missing.stdout.as_str()), (1, ""));
}

#[test]
fn a_value_other_than_a_check_name_never_has_a_line_break() {
    for (key, config) in [
        (
            "repos",
            json!({"schema": 1, "repos": ["example-org/app\n"]}),
        ),
        ("account", json!({"schema": 1, "account": "a\nb"})),
        ("paths.gh", json!({"schema": 1, "paths": {"gh": "/a\nb"}})),
        (
            "paths.orca",
            json!({"schema": 1, "paths": {"orca": "/a\nb"}}),
        ),
        (
            "jobs.intake.bot",
            json!({"schema": 1, "jobs": {"intake": {"bot": "a\nb"}}}),
        ),
    ] {
        let got = Home::with_config(config).run(&["get", key]);
        assert_eq!((got.code, got.stdout.as_str()), (3, ""), "{key}");
        assert!(got.stderr.contains(key), "{}", got.stderr);
    }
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
        ("repos", "example-org/app.git"),
        ("repos", ""),
        ("account", "-octocat"),
        ("account", "octo\ncat"),
        ("account", ""),
        ("jobs.intake.bot", &long),
        ("paths.gh", "bin/gh"),
        ("paths.gh", "~/bin/gh"),
        ("paths.gh", "/bin/g\nh"),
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
fn a_path_that_cannot_be_run_is_saved_with_a_warning() {
    let home = Home::with_config(json!({"schema": 1}));
    let plain = home.path().to_str().unwrap().to_string();
    for (path, warned) in [
        ("/nonexistent/gh", true),
        (&plain, true),
        ("/bin/sh", false),
    ] {
        let outcome = home.run(&["set", "paths.gh", path]);
        assert_eq!(outcome.code, 0);
        assert_eq!(outcome.stderr.contains("경고"), warned, "{path}");
        assert_eq!(home.json()["paths"]["gh"], path);
    }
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
fn unusable_files_exit_three_and_keep_their_bytes() {
    for content in ["", "{\"schema\": 1,", "{}", "{\"schema\":2, \"repos\":[]}"] {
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
fn a_key_written_twice_is_shown_with_its_place_and_never_overwritten() {
    let content = "{\n  \"schema\": 1,\n  \"account\": \"octocat\",\n  \"account\": \"hubot\"\n}\n";
    let home = Home::with_config(content);
    let path = home.path().display().to_string();
    for args in [
        &["get", "account"][..],
        &["list"],
        &["set", "account", "octocat"],
        &["set", "repos", "example-org/app"],
        &["set", "--unset", "account"],
    ] {
        let outcome = home.run(args);
        assert_eq!((outcome.code, outcome.stdout.as_str()), (3, ""), "{args:?}");
        for part in [
            &path,
            "\"account\"",
            "line 4",
            "객체와 목록이면 합치고, 아니면 하나만 남기세요",
        ] {
            assert!(outcome.stderr.contains(part), "{part}: {}", outcome.stderr);
        }
        assert!(!outcome.stderr.contains("hubot"), "{}", outcome.stderr);
        assert_eq!(home.text(), content);
    }

    fs::write(
        home.path(),
        content.replace("  \"account\": \"hubot\"\n", "  \"repos\": []\n"),
    )
    .unwrap();
    assert_eq!(home.run(&["get", "account"]).stdout, "octocat\n");
}

#[test]
fn malformed_known_keys_exit_three_when_read() {
    for content in [
        "{\"schema\":1, \"repos\":\"example-org/app\"}",
        "{\"schema\":1, \"repos\":[\"../app\"]}",
        "{\"schema\":1, \"jobs\":[]}",
    ] {
        let home = Home::with_config(content);
        assert_eq!(home.code(&["get", "account"]), 3, "{content}");
        assert_eq!(home.code(&["list"]), 3, "{content}");
    }
}

#[test]
fn a_section_that_is_not_an_object_is_not_replaced() {
    let content = "{\"schema\":1, \"jobs\":[]}";
    let home = Home::with_config(content);
    assert_eq!(home.code(&["set", "jobs.intake.bot", "bot-1"]), 3);
    assert_eq!(home.code(&["set", "--unset", "jobs.intake.bot"]), 3);
    assert_eq!(home.text(), content);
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
    for args in [&["get", "jobs.intake.checks"][..], &["list"]] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let status = Process::new(env!("CARGO_BIN_EXE_atelier"))
            .arg("config")
            .args(args)
            .env("HOME", TempDir::new().unwrap().path())
            .stdout(writer)
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(5), "{args:?}");
    }
}

#[test]
fn several_mistakes_can_be_fixed_one_at_a_time() {
    let both = json!({"checks": ["new", "health"]});
    let home = Home::with_config(json!({
        "schema": 1, "repos": ["example-org/app"], "account": 5,
        "jobs": {"intake": both, "health": both}
    }));
    assert_eq!(home.run(&["list"]).stderr.matches("오류: ").count(), 4);

    let first = home.run(&["set", "jobs.intake.checks", "new"]);
    assert_eq!(first.code, 0);
    assert!(first.stderr.contains("account") && first.stderr.contains("new.issue"));
    assert!(!first.stderr.contains("health.check"));

    assert_eq!(home.code(&["set", "--unset", "account"]), 0);
    let last = home.run(&["set", "--unset", "jobs.health.checks"]);
    assert_eq!((last.code, last.stderr.contains("경고")), (0, false));
    assert_eq!(home.code(&["list"]), 0);
}

#[test]
fn each_mistake_is_reported_once() {
    let repeated = Home::with_config(json!({
        "schema": 1, "repos": ["example-org/app"],
        "jobs": {"intake": {"checks": ["health", "new", "health.check"]}}
    }));
    let malformed = Home::with_config(json!({
        "schema": 1, "repos": ["example-org/app"],
        "jobs": {"intake": {"checks": 5}, "health": {"checks": ["health", "new"]}}
    }));
    let units_of_health = 2;
    for (home, count) in [(repeated, units_of_health), (malformed, 1)] {
        let stderr = home.run(&["list"]).stderr;
        assert_eq!(stderr.lines().count(), count, "{stderr}");
    }
}

#[test]
fn a_new_mistake_is_refused_even_next_to_an_old_one() {
    let home = Home::with_config(json!({
        "schema": 1, "repos": ["example-org/a"],
        "jobs": {"health": {"checks": ["health", "new"]}}
    }));
    let before = home.text();
    let more = home.run(&["set", "repos", "example-org/a", "example-org/b"]);
    assert_eq!(more.code, 3);
    assert!(more.stderr.contains("example-org/b") && !more.stderr.contains("example-org/a"));
    assert_eq!(
        home.code(&["set", "jobs.intake.checks", "new", "health"]),
        3
    );
    assert_eq!(home.text(), before);
}

#[test]
fn every_job_covers_the_same_health_units() {
    let home = Home::new();
    let outcome = home.run(&["set", "jobs.intake.checks", "new", "health.check"]);
    assert_eq!(outcome.code, 3);
    assert!(outcome.stderr.contains("health.check"));
}

#[test]
fn two_jobs_with_one_rule_conflict_only_once_there_is_a_unit() {
    let home = Home::new();
    assert_eq!(
        home.code(&["set", "jobs.health.checks", "health", "new"]),
        0
    );
    assert_eq!(home.code(&["set", "repos", "example-org/app"]), 3);
}

#[test]
fn another_spelling_of_a_repo_is_not_another_overlap() {
    let home = Home::with_config(json!({
        "schema": 1, "repos": ["example-org/app"],
        "jobs": {"health": {"checks": ["health", "new"]}}
    }));
    let respelled = home.run(&["set", "repos", "Example-Org/App"]);
    assert_eq!(respelled.code, 0, "{}", respelled.stderr);
    assert!(respelled.stderr.contains("(Example-Org/App)"));
    assert_eq!(home.json()["repos"], json!(["Example-Org/App"]));

    assert_eq!(home.code(&["set", "repos", "example-org/other"]), 3);
    assert_eq!(home.json()["repos"], json!(["Example-Org/App"]));
}

#[test]
fn unknown_checks_that_a_write_removes_are_named() {
    for args in [
        &["set", "jobs.intake.checks", "new"][..],
        &["set", "--unset", "jobs.intake.checks"],
    ] {
        let home =
            Home::with_config(json!({"schema": 1, "jobs": {"intake": {"checks": ["new", "pr"]}}}));
        let outcome = home.run(args);
        assert_eq!(outcome.code, 0);
        assert!(outcome.stderr.contains("\"pr\""), "{}", outcome.stderr);
    }
}

#[test]
fn a_removed_name_of_any_length_is_cut() {
    let longer = "x".repeat(200_000);
    let home = Home::with_config(json!({"schema": 1, "jobs": {"intake": {"checks": [longer]}}}));
    let stderr = home.run(&["set", "jobs.intake.checks", "new"]).stderr;
    assert!(stderr.contains(&format!("\"{}\"…", "x".repeat(100))));
    assert!(!stderr.contains(&"x".repeat(101)));
}

#[test]
fn a_refused_check_is_told_with_the_known_names() {
    let home = Home::new();
    let refused = home.run(&["set", "jobs.intake.checks", "New"]);
    assert_eq!(refused.code, 3);
    let known = "이 버전이 아는 점검: new, new.issue, health, health.check";
    assert!(refused.stderr.contains(known), "{}", refused.stderr);
}

#[test]
fn unknown_check_names_cannot_rearrange_the_terminal() {
    let home = Home::with_config(
        json!({"schema": 1, "jobs": {"intake": {"checks": ["a\u{202e}b\n\u{1b}[2J"]}}}),
    );
    for args in [
        &["list"][..],
        &["get", "jobs.intake.checks"],
        &["set", "jobs.intake.checks", "new"],
    ] {
        let outcome = home.run(args);
        assert_eq!(outcome.code, 0);
        let shown = outcome.stdout + &outcome.stderr;
        assert!(shown.contains("a\\u{202e}b"), "{shown}");
        assert!(!shown.contains(['\u{202e}', '\u{1b}']), "{shown}");
    }
}

#[test]
fn unset_keeps_the_order_and_the_numbers_of_the_rest() {
    let home = Home::with_config(
        r#"{"zeta":123456789012345678901234567890,"schema":1,"account":"octocat","beta":1.50,"alpha":3}"#,
    );
    assert_eq!(home.code(&["set", "--unset", "account"]), 0);
    let written: String = home.text().split_whitespace().collect();
    assert_eq!(
        written,
        r#"{"zeta":123456789012345678901234567890,"schema":1,"beta":1.50,"alpha":3}"#
    );
}

#[test]
fn a_linked_config_is_written_through_even_when_the_disk_is_in_doubt() {
    let home = Home::new();
    let dotfiles = TempDir::new().unwrap();
    let target = dotfiles.path().join("atelier.json");
    fs::write(&target, r#"{"schema":1}"#).unwrap();
    fs::create_dir(home.folder()).unwrap();
    symlink(&target, home.path()).unwrap();
    assert_eq!(home.code(&["set", "account", "hubot"]), 0);

    fs::set_permissions(dotfiles.path(), fs::Permissions::from_mode(0o300)).unwrap();
    let outcome = home.run(&["set", "account", "octocat"]);
    fs::set_permissions(dotfiles.path(), fs::Permissions::from_mode(0o700)).unwrap();

    assert_eq!(outcome.code, 0);
    assert!(outcome.stderr.contains("경고"), "{}", outcome.stderr);
    assert!(home.path().is_symlink());
    assert_eq!(home.json()["account"], "octocat");
}

#[test]
fn a_new_settings_file_is_announced_once() {
    let home = Home::new();
    let first = home.run(&["set", "account", "octocat"]);
    let path = home.path().display().to_string();
    let announced = format!("새 설정 파일을 만들었습니다: {path}\n");
    assert!(first.stderr.contains(&announced), "{}", first.stderr);
    assert_eq!(first.stdout, "");
    let second = home.run(&["set", "account", "hubot"]);
    assert!(!second.stderr.contains("새 설정"), "{}", second.stderr);
}

#[test]
fn a_mistake_in_the_file_is_shown_with_its_path() {
    let home = Home::with_config(json!({"schema": 1, "account": 5, "jobs": []}));
    let path = home.path().display().to_string();
    for args in [
        &["list"][..],
        &["set", "jobs.intake.checks", "new"],
        &["set", "repos", "example-org/app"],
    ] {
        let stderr = home.run(args).stderr;
        let place = format!("{path}: jobs: JSON 객체가 아닙니다");
        assert!(stderr.contains(&place), "{args:?}: {stderr}");
    }
    let argument = home.run(&["set", "repos", "not-a-repo"]);
    assert!(!argument.stderr.contains(&path), "{}", argument.stderr);
}

#[test]
fn a_refusal_names_the_overlap_to_fix_first() {
    let hint = "이미 겹친 점검부터 고치세요";
    let home = Home::with_config(json!({
        "schema": 1, "repos": ["example-org/a", "example-org/b"],
        "jobs": {"health": {"checks": ["health", "new"]}}
    }));
    let add = [
        "set",
        "repos",
        "example-org/a",
        "example-org/b",
        "example-org/c",
        "example-org/d",
    ];
    let refused = home.run(&add);
    assert_eq!(refused.code, 3);
    let last = refused.stderr.lines().last().unwrap();
    for part in [
        hint,
        "new.issue",
        "jobs.intake.checks",
        "jobs.health.checks",
    ] {
        assert!(last.contains(part), "{part}: {}", refused.stderr);
    }
    assert_eq!(refused.stderr.matches(hint).count(), 1);
    assert_eq!(home.code(&["set", "jobs.health.checks", "health"]), 0);
    assert_eq!(home.code(&add), 0);

    let first_overlap = home.run(&["set", "jobs.health.checks", "health", "new"]);
    assert_eq!(first_overlap.code, 3);
    assert!(!first_overlap.stderr.contains(hint));
}

#[test]
fn only_characters_that_would_change_the_screen_are_escaped() {
    let escaped = [
        '\0', '\n', '\u{1b}', '\u{7f}', '\u{85}', '\u{9f}', '\u{61c}', '\u{200e}', '\u{200f}',
        '\u{2028}', '\u{202e}', '\u{2066}', '\u{2069}',
    ];
    let shown = [
        ' ', '~', '\u{a0}', '한', '\u{200d}', '\u{2010}', '\u{2027}', '\u{202f}', '\u{2065}',
        '\u{206a}',
    ];
    let names: Vec<String> = escaped.iter().chain(&shown).map(char::to_string).collect();
    let home = Home::with_config(json!({"schema": 1, "jobs": {"intake": {"checks": names}}}));

    let codes = escaped.map(|c| format!("\\u{{{:x}}}\n", u32::from(c)));
    let texts = shown.map(|c| format!("{c}\n"));
    let expected = codes.concat() + &texts.concat();
    assert_eq!(home.run(&["get", "jobs.intake.checks"]).stdout, expected);
}

#[test]
fn saved_repos_are_followed_by_the_job_that_needs_a_baseline() {
    let hint = |job: &str| format!("`atelier check baseline {job}`");
    let home = Home::new();
    let set = home.run(&["set", "repos", "example-org/app"]);
    assert_eq!(set.code, 0);
    assert!(set.stderr.contains(&hint("intake")), "{}", set.stderr);

    for args in [
        &["set", "account", "octocat"][..],
        &["set", "--unset", "repos"],
    ] {
        assert!(!home.run(args).stderr.contains("baseline"), "{args:?}");
    }

    let moved = Home::with_config(json!({"schema": 1, "jobs":
        {"intake": {"checks": ["health"]}, "health": {"checks": ["new"]}}}));
    let set = moved.run(&["set", "repos", "example-org/app"]);
    assert!(set.stderr.contains(&hint("health")), "{}", set.stderr);
    let unwatched = Home::with_config(json!({"schema": 1, "jobs": {"intake": {"checks": []}}}));
    let set = unwatched.run(&["set", "repos", "example-org/app"]);
    assert!(!set.stderr.contains("baseline"), "{}", set.stderr);
}
