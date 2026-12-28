mod check_home;
mod fake_command;

use check_home::*;
use fake_command::write_executable;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

/// A new baseline can hide issues.
const HIDDEN: &str = "아직 처리하지 않은 이슈도 확인한 것으로 표시됐을 수 있습니다";

#[test]
fn a_new_issue_waits_with_its_verified_facts_apart_from_the_text_of_others() {
    let home = Home::watching(&[APP]);
    home.lists(APP, "open", &[issue(APP, 11), issue(APP, 10)]);

    let run = home.run(&["run", "intake"]);
    assert_eq!((run.code, run.stderr.as_str()), (0, ""));
    assert_eq!(run.stdout, "새 건 1, 대기 1, 실패 0\n");

    let items = home.scope(APP)["items"].as_object().unwrap().clone();
    assert_eq!(items.len(), 1);
    let (key, item) = items.iter().next().unwrap();
    assert_eq!(key, "12bf99253b31991cadb65955");
    assert_eq!(item["state"], "pending");
    assert_eq!(
        item["facts"],
        json!({"url": url(APP, 11), "author_is_owner": null, "created_at": 1_798_363_800})
    );
    assert_eq!(
        item["untrusted"],
        json!({"title": "TITLE \u{1b}[2J\u{202e}", "author": "Octocat", "labels": ["LABEL \u{1b}"]})
    );
}

#[test]
fn the_owner_is_known_only_when_the_settings_name_one() {
    for (account, expected) in [("octocat", true), ("someone-else", false)] {
        let home = Home::watching(&[APP]);
        home.configure(json!({"schema": 1, "repos": [APP], "account": account}));
        home.lists(APP, "open", &[issue(APP, 11)]);
        assert_eq!(home.code(&["run", "intake"]), 0);
        let items = home.scope(APP)["items"].clone();
        let item = items.as_object().unwrap().values().next().unwrap();
        assert_eq!(item["facts"]["author_is_owner"], expected, "{account}");
    }
}

#[test]
fn nothing_new_is_no_change() {
    let home = Home::watching(&[APP]);
    let run = home.run(&["run", "intake"]);
    assert_eq!((run.code, run.stderr.as_str()), (1, ""));
    assert_eq!(run.stdout, "새 건 0, 대기 0, 실패 0\n");
}

#[test]
fn a_run_before_the_baseline_fails_without_offering_old_issues() {
    let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
    home.lists(APP, "open", &[issue(APP, 10)]);
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 5);
    assert!(run.stderr.contains("baseline_required"), "{}", run.stderr);
    assert!(run.stderr.contains("`atelier check baseline intake`"));
    assert_eq!(home.scope(APP)["items"], json!({}));
    assert_eq!(home.calls(), [""; 0]);
}

#[test]
fn a_second_baseline_keeps_an_issue_opened_since_the_first() {
    let home = Home::with_config(json!({"schema": 1, "repos": ["Example-Org/App"]}));
    home.lists(APP, "all", &[issue(APP, 10)]);
    let first = home.run(&["baseline", "intake"]);
    assert_eq!(first.code, 0);
    assert_eq!(
        first.stdout,
        "new.issue Example-Org/App: 지금 있는 것을 확인한 것으로 표시했습니다 (기준 번호 10, 열린 이슈 1건)\n"
    );
    let next = "`atelier check preview intake`";
    assert!(first.stderr.contains(next), "{}", first.stderr);

    home.lists(APP, "all", &[issue(APP, 11), issue(APP, 10)]);
    home.lists(APP, "open", &[issue(APP, 11), issue(APP, 10)]);
    let second = home.run(&["baseline", "intake"]);
    assert_eq!(second.code, 0);
    assert_eq!(
        second.stdout,
        "new.issue Example-Org/App: 이미 표시되어 있습니다 (기준 번호 10)\n"
    );
    assert_eq!(home.code(&["run", "intake"]), 0);
    assert_eq!(home.urls(APP), [url(APP, 11)]);
}

#[test]
fn a_baseline_tells_how_many_open_issues_it_marked() {
    let closed = |number| {
        let mut issue = issue(APP, number);
        issue["state"] = "CLOSED".into();
        issue
    };
    let mixed = |count| -> Vec<_> {
        let numbers = (1..=count).rev();
        numbers
            .map(|n| {
                if n % 10 == 0 {
                    issue(APP, n)
                } else {
                    closed(n)
                }
            })
            .collect()
    };
    for (listed, told) in [
        (mixed(0), "(기준 번호 0, 열린 이슈 0건)"),
        (mixed(9), "(기준 번호 9, 열린 이슈 0건)"),
        (mixed(999), "(기준 번호 999, 열린 이슈 99건)"),
        (
            mixed(1000),
            "(기준 번호 1000, 최근 1,000건 가운데 열린 이슈 100건)",
        ),
    ] {
        let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
        home.lists(APP, "all", &listed);
        let baseline = home.run(&["baseline", "intake"]);
        assert_eq!(baseline.code, 0);
        assert!(baseline.stdout.contains(told), "{}", baseline.stdout);
        assert_eq!(home.calls().len(), 1);
    }
}

#[test]
fn work_forgotten_with_its_repo_is_told_once() {
    for command in ["run", "baseline"] {
        let home = Home::watching(&["Example-Org/App", OTHER]);
        home.lists(APP, "open", &[issue(APP, 12), issue(APP, 11)]);
        assert_eq!(home.code(&["run", "intake"]), 0);
        let mut ledger = home.ledger();
        let items = ledger["scopes"]["new.issue"][APP]["items"].as_object_mut();
        let taken = items.unwrap().values_mut().next().unwrap();
        taken["state"] = "claimed".into();
        taken["claimed"] = PAST.into();
        home.write_ledger(&ledger);
        home.configure(json!({"schema": 1, "repos": [OTHER]}));

        let preview = home.run(&["preview", "intake"]);
        assert_eq!(preview.code, 1);
        let told = home.run(&[command, "intake"]);
        assert_eq!(told.code, if command == "run" { 1 } else { 0 });
        let line = "new.issue example-org/app (대기 1건, 받아 간 뒤 완료하지 않은 건 1건)";
        assert!(preview.stderr.contains(line), "{}", preview.stderr);
        assert!(told.stderr.contains(line), "{}", told.stderr);
        assert!(!told.stderr.contains("TITLE"));
        let again = home.run(&[command, "intake"]).stderr;
        assert!(!again.contains("example-org/app"), "{again}");
    }
}

#[test]
fn a_repo_forgotten_without_waiting_work_is_not_told() {
    let home = Home::watching(&[APP, OTHER]);
    home.configure(json!({"schema": 1, "repos": [OTHER]}));
    assert_eq!(home.run(&["run", "intake"]).stderr, "");
}

#[test]
fn a_repo_without_issues_starts_at_0() {
    let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
    home.lists(APP, "all", &[]);
    assert_eq!(home.code(&["baseline", "intake"]), 0);
    home.lists(APP, "open", &[issue(APP, 1)]);
    assert_eq!(home.code(&["run", "intake"]), 0);
    assert_eq!(home.urls(APP), [url(APP, 1)]);
}

#[test]
fn a_repo_added_later_fails_alone_until_its_baseline() {
    let home = Home::watching(&[APP]);
    home.configure(json!({"schema": 1, "repos": [APP, OTHER]}));
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 5);
    assert_eq!(run.stdout, "새 건 0, 대기 0, 실패 1\n");
    assert_eq!(home.scope(APP)["fail"], Value::Null);
    assert_eq!(home.scope(OTHER)["fail"]["code"], "baseline_required");

    home.lists(OTHER, "all", &[issue(OTHER, 3)]);
    assert_eq!(home.code(&["baseline", "intake"]), 0);
    home.lists(OTHER, "open", &[issue(OTHER, 3)]);
    assert_eq!(home.code(&["run", "intake"]), 1);
}

#[test]
fn a_baseline_that_fails_for_one_repo_marks_the_others() {
    let home = Home::with_config(json!({"schema": 1, "repos": [APP, OTHER]}));
    home.fails(APP, "HTTP 401: Bad credentials");
    home.lists(OTHER, "all", &[issue(OTHER, 3)]);
    let baseline = home.run(&["baseline", "intake"]);
    assert_eq!(baseline.code, 5);
    assert!(baseline.stderr.contains("new.issue example-org/app (auth)"));
    assert!(baseline.stderr.contains("`gh auth login`"));
    assert!(baseline.stdout.starts_with("new.issue example-org/other: "));
    assert_eq!(home.scope(OTHER)["memo"], json!({"floor": "3"}));
    assert_eq!(home.scope(APP)["baseline"], Value::Null);

    home.recovers(APP);
    home.lists(APP, "all", &[issue(APP, 10)]);
    assert_eq!(home.code(&["baseline", "intake"]), 0);
    assert_eq!(home.scope(APP)["memo"], json!({"floor": "10"}));
}

#[test]
fn a_failing_repo_does_not_hide_a_new_issue_in_another() {
    let home = Home::watching(&[APP, OTHER]);
    home.fails(OTHER, "HTTP 502: Bad Gateway");
    home.lists(APP, "open", &[issue(APP, 11)]);
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 0);
    assert_eq!(run.stdout, "새 건 1, 대기 1, 실패 1\n");
    assert!(run
        .stderr
        .contains("new.issue example-org/other (server_error)"));
    assert_eq!(home.scope(OTHER)["fail"]["code"], "server_error");
}

#[test]
fn a_failing_repo_without_waiting_items_is_a_failure_and_with_them_keeps_them() {
    let home = Home::watching(&[APP, OTHER]);
    home.fails(OTHER, "HTTP 502: Bad Gateway");
    assert_eq!(home.code(&["run", "intake"]), 5);

    home.recovers(OTHER);
    home.lists(OTHER, "open", &[issue(OTHER, 11)]);
    assert_eq!(home.code(&["run", "intake"]), 0);
    home.fails(OTHER, "HTTP 502: Bad Gateway");
    assert_eq!(home.code(&["run", "intake"]), 0);
    assert_eq!(home.urls(OTHER), [url(OTHER, 11)]);
}

#[test]
fn a_list_that_is_too_long_or_misses_a_field_is_a_failure() {
    let mut incomplete = issue(APP, 11);
    incomplete.as_object_mut().unwrap().remove("author");
    let many: Vec<_> = (0..1001).map(|index| issue(APP, 2000 - index)).collect();
    for (listed, code) in [
        (vec![incomplete], "unexpected_format"),
        (many, "too_many_issues"),
    ] {
        let home = Home::watching(&[APP]);
        home.lists(APP, "open", &listed);
        let run = home.run(&["run", "intake"]);
        assert_eq!(run.code, 5, "{code}");
        assert!(run.stderr.contains(code), "{}", run.stderr);
        assert_eq!(home.scope(APP)["items"], json!({}));
    }
}

#[test]
fn a_repo_with_1000_open_issues_can_be_watched() {
    let listed: Vec<_> = (0..1000).map(|index| issue(APP, 5000 - index)).collect();
    let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
    home.lists(APP, "all", &listed);
    home.lists(APP, "open", &listed);
    assert_eq!(home.code(&["baseline", "intake"]), 0);
    assert_eq!(home.code(&["run", "intake"]), 1);
}

#[test]
fn a_repo_with_more_than_1000_open_issues_fails_alone_and_can_be_left_out() {
    let many = |repo| (0..1001).map(|index| issue(repo, 5000 - index)).collect();
    let fine = ["example-org/big-ok", "example-org/big-x"];
    let home = Home::watching(&[
        "Example-Org/Big",
        APP,
        "example-org/big.x",
        fine[0],
        fine[1],
    ]);
    home.lists("example-org/big", "open", &[issue("example-org/big", 11)]);
    assert_eq!(home.code(&["run", "intake"]), 0);
    let before = home.scope("example-org/big");
    for repo in ["example-org/big", "example-org/big.x"] {
        let many: Vec<_> = many(repo);
        home.lists(repo, "open", &many);
    }
    home.lists(APP, "open", &[issue(APP, 11)]);

    let run = home.run(&["run", "intake"]);
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (0, "새 건 1, 대기 2, 실패 2\n")
    );
    assert_eq!(home.urls(APP), [url(APP, 11)]);
    let after = home.scope("example-org/big");
    for name in ["items", "memo", "baseline"] {
        assert_eq!(after[name], before[name], "{name}");
    }
    assert_eq!(
        (&after["fail"]["code"], &after["fail"]["class"]),
        (&json!("too_many_issues"), &json!("fix"))
    );

    let told = run
        .stderr
        .lines()
        .filter(|line| line.contains("too_many_issues"));
    let told: Vec<_> = told.collect();
    assert_eq!(told.len(), 2, "{}", run.stderr);
    let atelier = Path::new(env!("CARGO_BIN_EXE_atelier")).parent().unwrap();
    let path = format!("{}:/usr/bin:/bin", atelier.display());
    let follow = |line: &str, advice: usize| {
        let command = line.split('`').nth(2 * advice + 1).unwrap();
        let mut shell = Command::new("/bin/sh");
        shell
            .args(["-c", command])
            .env_clear()
            .env("HOME", home.at(""));
        let ran = shell.env("PATH", &path).output().unwrap();
        assert!(ran.status.success(), "{command}");
    };
    for (line, repo) in told.iter().zip(["Example-Org/Big", "example-org/big.x"]) {
        assert!(line.contains(repo) && line.contains("1,000건"), "{line}");
        assert!(line.contains("1.0에서는 지원하지 않습니다"), "{line}");
        let (first, _) = line.split_once("atelier config set").unwrap();
        assert!(first.contains("대기 건을 먼저 처리하세요"), "{line}");
        follow(line, 0);
    }
    let repos = || {
        let config = fs::read(home.at(".atelier/config.json")).unwrap();
        serde_json::from_slice::<Value>(&config).unwrap()["repos"].take()
    };
    assert_eq!(repos(), json!([APP, fine[0], fine[1]]));
    follow(told[0], 1);
    assert_eq!(repos(), Value::Null);
}

#[test]
fn a_renamed_repo_is_named_as_a_possible_cause() {
    let home = Home::watching(&[APP]);
    home.lists(APP, "open", &[issue("example-org/renamed", 11)]);
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 5);
    assert!(run.stderr.contains("(unexpected_format)"));
    assert!(run.stderr.contains("저장소 이름이 바뀌었는지 확인"));
}

#[test]
fn runs_without_a_handout_keep_one_item() {
    let home = Home::watching(&[APP]);
    home.lists(APP, "open", &[issue(APP, 11)]);
    assert_eq!(home.code(&["run", "intake"]), 0);
    home.configure(json!({"schema": 1, "repos": ["EXAMPLE-org/APP"]}));
    home.lists(APP, "open", &[issue("Example-Org/App", 11)]);
    let again = home.run(&["run", "intake"]);
    assert_eq!(
        (again.code, again.stdout.as_str()),
        (0, "새 건 0, 대기 1, 실패 0\n")
    );
    assert_eq!(home.urls(APP).len(), 1);
}

#[test]
fn settings_that_do_not_say_what_to_check_leave_the_ledger_alone() {
    let checks = |checks: Value| json!({"schema": 1, "repos": [APP], "jobs": {"intake": checks}});
    let configs = [
        "{".to_string(),
        String::new(),
        json!({"schema": 2, "repos": [APP]}).to_string(),
        json!({"schema": 1, "repos": "text"}).to_string(),
        json!({"schema": 1}).to_string(),
        json!({"schema": 1, "repos": []}).to_string(),
        checks(json!({"checks": []})).to_string(),
        checks(json!({"checks": ["new.discord"]})).to_string(),
        checks(json!({"checks": ["new", "health"]})).to_string(),
    ];
    let home = Home::watching(&[APP]);
    let before = fs::read(home.ledger_path()).unwrap();
    let calls = home.calls();
    for config in configs {
        home.configure(&config);
        for command in ["run", "baseline", "preview"] {
            let ended = home.run(&[command, "intake"]);
            assert_eq!(ended.code, 3, "{command} {config}");
            assert!(ended.stderr.contains("오류: "), "{command} {config}");
        }
    }
    fs::remove_file(home.at(".atelier/config.json")).unwrap();
    assert_eq!(home.code(&["run", "intake"]), 3);
    home.configure(json!({"schema": 1, "repos": [APP]}));
    assert_eq!(home.code(&["run", "nope"]), 3);
    assert_eq!(fs::read(home.ledger_path()).unwrap(), before);
    assert_eq!(home.calls(), calls);

    let empty = Home::new();
    for command in ["run", "baseline", "preview"] {
        assert_eq!(empty.code(&[command, "intake"]), 3);
    }
    assert!(!empty.at(".atelier").exists());
}

#[test]
fn two_jobs_with_the_same_check_are_a_settings_error() {
    let home = Home::with_config(json!({"schema": 1, "repos": [APP],
        "jobs": {"health": {"checks": ["new"]}}}));
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 3);
    assert!(run.stderr.contains("new.issue (example-org/app)"));
}

#[test]
fn a_ledger_that_cannot_be_read_is_not_repaired() {
    for content in ["", "{", r#"{"schema": 2}"#, r#"{"schema": 1, "scopes": 3}"#] {
        let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
        home.write_ledger(content);
        for command in ["run", "baseline", "preview"] {
            let ended = home.run(&[command, "intake"]);
            assert_eq!(ended.code, 4, "{command} {content}");
            assert!(ended.stderr.contains("state/intake.json"));
        }
        assert_eq!(fs::read_to_string(home.ledger_path()).unwrap(), content);
        assert_eq!(home.calls(), [""; 0]);
    }
}

#[test]
fn a_ledger_in_another_form_is_told_with_the_record_that_is_wrong() {
    let item = |state: Value| {
        json!({"state": state, "first": PAST, "seen": PAST, "tries": 0,
               "facts": {}, "untrusted": {}})
    };
    let items = |bad: Value| json!({APP: {"items": {"good": item(json!("pending")), "k\u{1b}[2J\u{202e}": bad}}});
    let one = "new.issue: `example-org/app`: ";
    let key = r"new.issue: `example-org/app`: `k\u{1b}[2J\u{202e}`: ";
    let cases = [
        (items(item(json!("claimed"))), key),
        (items(item(json!("gone\u{1b}"))), key),
        (items(json!({})), key),
        (json!({APP: {"fail": {"code": "auth"}}}), one),
        (json!({APP: {"gen": "x"}}), one),
        (
            json!({APP: {}, "Example-Org/App": {}}),
            "new.issue: `example-org/app`",
        ),
        (json!(3), "new.issue: "),
    ];
    for (units, record) in cases {
        let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
        home.write_ledger(json!({"schema": 1, "scopes": {"new.issue": units}}));
        let told = home.run(&["run", "intake"]).stderr;
        assert!(told.contains(&format!("({record}")), "{told}");
        assert!(
            !told.contains("line ") && !told.contains("column "),
            "{told}"
        );
        assert_eq!(told.matches(char::is_control).count(), 1, "{told}");
        assert!(!told.contains('\u{202e}'), "{told}");
    }
}

#[test]
fn a_long_name_in_the_ledger_is_cut_in_the_error() {
    let long = format!("example-org/{}", "x".repeat(5000));
    let cut = format!("`{}…`", &long[..100]);
    for units in [
        json!({&long: {"gen": "x"}}),
        json!({&long: {}, long.to_uppercase(): {}}),
        json!({APP: {"items": {&long: {}}}}),
    ] {
        let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
        home.write_ledger(json!({"schema": 1, "scopes": {"new.issue": units}}));
        let told = home.run(&["run", "intake"]).stderr;
        assert!(told.contains(&cut), "{told}");
        assert!(!told.contains(&long[..101]), "{told}");
    }
}

#[test]
fn a_ledger_that_cannot_be_written_is_not_no_change() {
    let home = Home::watching(&[APP]);
    fs::remove_file(home.at(".atelier/state/intake.json.atelier.lock")).unwrap();
    fs::create_dir(home.at(".atelier/state/intake.json.atelier.lock")).unwrap();
    assert_eq!(home.code(&["run", "intake"]), 4);
    assert_eq!(home.code(&["baseline", "intake"]), 4);
}

#[test]
fn what_a_newer_version_wrote_is_skipped_and_kept() {
    let home = Home::watching(&[APP]);
    let config = json!({"schema": 1, "repos": [APP], "x_future": {"a": 1},
        "jobs": {"intake": {"checks": ["new", "new.discord"], "x_future": 2}}});
    home.configure(&config);
    let mut ledger = home.ledger();
    ledger["x_future"] = json!([1]);
    ledger["scopes"]["new.discord"] = json!({"channel": {"cursor": "7"}});
    ledger["scopes"]["new.issue"][APP]["cursor"] = json!("7");
    home.write_ledger(&ledger);

    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 3);
    for name in ["x_future", "new.discord"] {
        let warned = |line: &str| line.starts_with("경고: ") && line.contains(name);
        assert!(run.stderr.lines().any(warned), "{}", run.stderr);
    }
    home.lists(APP, "open", &[issue(APP, 11)]);
    assert_eq!(home.code(&["run", "intake"]), 0);
    assert_eq!(home.code(&["baseline", "intake"]), 0);
    let after = home.ledger();
    assert_eq!(after["x_future"], ledger["x_future"]);
    assert_eq!(
        after["scopes"]["new.discord"],
        ledger["scopes"]["new.discord"]
    );
    assert_eq!(home.scope(APP)["cursor"], "7");
    let kept = fs::read_to_string(home.at(".atelier/config.json")).unwrap();
    assert_eq!(kept, config.to_string());
}

#[test]
fn a_new_ledger_is_announced_and_a_baseline_says_what_that_can_hide() {
    let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
    home.lists(APP, "all", &[issue(APP, 10)]);
    let announced = format!(
        "새 처리 기록을 만들었습니다: {}\n",
        home.ledger_path().display()
    );
    let baseline = home.run(&["baseline", "intake"]);
    assert!(
        baseline.stderr.starts_with(&announced),
        "{}",
        baseline.stderr
    );
    assert!(baseline.stderr.contains(HIDDEN));
    let again = home.run(&["baseline", "intake"]).stderr;
    assert_eq!(again.lines().count(), 1, "{again}");
    assert!(again.contains("`atelier check preview intake`"));

    fs::remove_file(home.ledger_path()).unwrap();
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 5);
    assert!(run.stderr.starts_with(&announced));
    assert!(!run.stderr.contains(HIDDEN));
}

#[test]
fn a_preview_tells_what_a_run_would_find_and_changes_nothing() {
    let home = Home::watching(&[APP, OTHER]);
    let done = |repo: &str, number: u64| {
        json!({"state": "done", "done": PAST, "first": PAST, "seen": PAST, "tries": 1,
               "facts": {"url": url(repo, number)}, "untrusted": {}})
    };
    let step = |name: &str, code: i32, stdout: &str| {
        let before = home.snapshot();
        let preview = home.run(&["preview", "intake"]);
        assert_eq!(preview.code, code, "{name}: {}", preview.stderr);
        assert_eq!(preview.stdout, stdout, "{name}");
        assert!(home.snapshot() == before, "{name}");
        assert_eq!(home.code(&["run", "intake"]), code, "{name}");
    };

    step(
        "nothing",
        1,
        "new.issue example-org/app: 대기 0건\nnew.issue example-org/other: 대기 0건\n",
    );
    home.lists(APP, "open", &[issue(APP, 12), issue(APP, 11)]);
    home.fails(OTHER, "HTTP 401: Bad credentials");
    step(
        "new issues and a failure",
        0,
        "new.issue example-org/app: 대기 2건\n  \
         https://github.com/example-org/app/issues/11\n  \
         https://github.com/example-org/app/issues/12\n\
         new.issue example-org/other: 대기 0건, 실패 auth\n",
    );
    let mut ledger = home.ledger();
    let items = ledger["scopes"]["new.issue"][APP]["items"]
        .as_object_mut()
        .unwrap();
    for item in items.values_mut() {
        *item = done(APP, 11);
    }
    home.write_ledger(&ledger);
    step(
        "only a failure",
        5,
        "new.issue example-org/app: 대기 0건\nnew.issue example-org/other: 대기 0건, 실패 auth\n",
    );
}

#[test]
fn a_preview_on_a_new_computer_creates_nothing() {
    let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
    let before = home.snapshot();
    let preview = home.run(&["preview", "intake"]);
    assert_eq!(preview.code, 5);
    assert!(preview.stdout.contains("baseline_required"));
    assert!(home.snapshot() == before);
}

#[test]
fn no_command_shows_the_text_of_others_or_raw_control_characters() {
    let home = Home::watching(&[APP]);
    home.lists(APP, "open", &[issue(APP, 11)]);
    let mut shown = String::new();
    for command in ["preview", "run", "baseline"] {
        let ended = home.run(&[command, "intake"]);
        shown += &(ended.stdout + &ended.stderr);
    }
    home.fails(APP, "TITLE \u{1b}[2J");
    let mut ledger = home.ledger();
    let items = ledger["scopes"]["new.issue"][APP]["items"]
        .as_object_mut()
        .unwrap();
    for item in items.values_mut() {
        item["facts"]["url"] = json!("https://github.com/\u{1b}[2J");
    }
    home.write_ledger(&ledger);
    let failing = home.run(&["preview", "intake"]);
    assert!(failing.stdout.contains(r"https://github.com/\u{1b}[2J"));
    shown += &(failing.stdout + &failing.stderr);
    let run = home.run(&["run", "intake"]);
    shown += &(run.stdout + &run.stderr);

    for text in ["TITLE", "LABEL", "Octocat", "\u{1b}", "\u{202e}"] {
        assert!(!shown.contains(text), "{text:?} in {shown}");
    }
}

#[test]
fn only_a_run_may_lose_its_output() {
    let home = Home::watching(&[APP]);
    assert_eq!(home.code_unread(&["run", "intake"]), 1);
    assert_eq!(home.code_unread(&["preview", "intake"]), 5);
    assert_eq!(home.code_unread(&["baseline", "intake"]), 5);
    assert_eq!(home.code_unread(&["--help"]), 5);
    home.lists(APP, "open", &[issue(APP, 11)]);
    assert_eq!(home.code_unread(&["preview", "intake"]), 5);
    assert_eq!(home.code_unread(&["run", "intake"]), 0);
    home.write_ledger("{");
    assert_eq!(home.code_unread(&["run", "intake"]), 4);
    assert_eq!(home.code_unread(&["preview", "intake"]), 4);
    assert_eq!(home.code_unread(&["nope"]), 2);
}

#[test]
fn only_a_complete_command_runs() {
    let home = Home::watching(&[APP]);
    for args in [
        &[][..],
        &["nope"],
        &["run"],
        &["run", "intake", "more"],
        &["run", "--now", "1", "intake"],
        &["preview"],
        &["baseline"],
    ] {
        let ended = home.run(args);
        assert_eq!((ended.code, ended.stdout.as_str()), (2, ""), "{args:?}");
        assert!(!ended.stderr.is_empty());
    }
    let help = home.run(&["--help"]);
    assert_eq!((help.code, help.stderr.as_str()), (0, ""));
    for command in ["run", "baseline", "preview"] {
        assert!(help.stdout.contains(command));
    }
    assert!(help.stdout.contains("more than 1000 open issues"));
    assert!(help.stdout.contains("Removing a repo from the settings"));
    assert!(help
        .stdout
        .contains("a check that this version does not know"));
    assert_eq!(home.code(&["run", "--help"]), 0);
}

#[test]
fn a_configured_gh_is_the_only_one_asked() {
    let home = Home::watching(&[APP]);
    let gh = home.at("elsewhere/gh");
    home.configure(json!({"schema": 1, "repos": [APP], "paths": {"gh": gh}}));
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 5);
    assert!(run.stderr.contains("(gh_not_found)"));
    assert!(run.stderr.contains("paths.gh"));
}

#[test]
fn a_baseline_that_cannot_be_read_is_made_again_without_losing_an_item() {
    for memo in [
        Value::Null,
        json!({}),
        json!({"floor": 10}),
        json!({"floor": "x"}),
        json!("10"),
    ] {
        let home = Home::watching(&[APP]);
        home.lists(APP, "open", &[issue(APP, 12), issue(APP, 11)]);
        assert_eq!(home.code(&["run", "intake"]), 0);
        let mut ledger = home.ledger();
        let scope = &mut ledger["scopes"]["new.issue"][APP];
        scope["memo"] = memo.clone();
        scope["baseline"]["x_future"] = json!(1);
        let items = scope["items"].as_object_mut().unwrap();
        items.retain(|_, item| item["facts"]["url"] == url(APP, 12));
        home.write_ledger(&ledger);

        let listed = [issue(APP, 20), issue(APP, 12), issue(APP, 11)];
        home.lists(APP, "open", &listed);
        home.lists(APP, "all", &listed);
        let run = home.run(&["run", "intake"]);
        assert_eq!(run.stdout, "새 건 0, 대기 1, 실패 1\n", "{memo}");
        assert!(run.stderr.contains("(baseline_required)"), "{}", run.stderr);
        assert!(run.stderr.contains("`atelier check baseline intake`"));

        let again = home.run(&["baseline", "intake"]);
        assert_eq!(again.code, 0, "{memo}");
        assert_eq!(
            again.stdout,
            "new.issue example-org/app: 읽을 수 없는 기준을 다시 만들었습니다 (기준 번호 11, 열린 이슈 1건)\n"
        );
        assert!(again.stderr.contains(HIDDEN), "{}", again.stderr);
        assert_eq!(home.scope(APP)["fail"], Value::Null);
        assert_eq!(home.scope(APP)["baseline"]["x_future"], 1);

        assert_eq!(home.code(&["run", "intake"]), 0);
        assert_eq!(home.urls(APP), [url(APP, 12), url(APP, 20)]);
        let third = home.run(&["baseline", "intake"]);
        assert!(third
            .stdout
            .contains("이미 표시되어 있습니다 (기준 번호 11)"));
        assert!(!third.stderr.contains(HIDDEN), "{}", third.stderr);
    }
}

#[test]
fn a_baseline_made_again_is_below_every_item() {
    let home = Home::watching(&[APP]);
    let listed = [issue(APP, 15), issue(APP, 14), issue(APP, 12)];
    home.lists(APP, "open", &listed);
    home.lists(APP, "all", &listed);
    assert_eq!(home.code(&["run", "intake"]), 0);
    let mut ledger = home.ledger();
    ledger["scopes"]["new.issue"][APP]["memo"] = json!({"floor": "x"});
    home.write_ledger(&ledger);
    assert_eq!(home.code(&["baseline", "intake"]), 0);
    assert_eq!(home.scope(APP)["memo"], json!({"floor": "11"}));
    assert_eq!(home.code(&["run", "intake"]), 0);
    assert_eq!(home.urls(APP).len(), 3);
}

#[test]
fn a_preview_tells_what_the_next_run_forgets() {
    let home = Home::watching(&[APP, OTHER]);
    home.lists(APP, "open", &[issue(APP, 12), issue(APP, 11)]);
    assert_eq!(home.code(&["run", "intake"]), 0);
    home.configure(json!({"schema": 1, "repos": [OTHER]}));
    let before = home.snapshot();
    for _ in 0..2 {
        let preview = home.run(&["preview", "intake"]);
        assert_eq!(preview.code, 1);
        let told = "다음 `run`이나 `baseline`이 처리 기록을 지웁니다: new.issue example-org/app (대기 2건, 받아 간 뒤 완료하지 않은 건 0건)";
        assert!(preview.stderr.contains(told), "{}", preview.stderr);
        assert!(!preview.stderr.contains("TITLE"));
    }
    let after = home.snapshot();
    let ledger = home.ledger_path();
    assert_eq!(after[&ledger], before[&ledger]);
}

#[test]
fn a_misspelled_key_is_named_when_there_is_nothing_to_read() {
    let home = Home::with_config(json!({"schema": 1, "repo": [APP]}));
    for command in ["run", "baseline", "preview", "due"] {
        let ended = home.run(&[command, "intake"]);
        assert_eq!(ended.code, 3);
        let warned = r#"경고: 모르는 항목이라 건너뜁니다: "repo""#;
        assert!(ended.stderr.contains(warned), "{}", ended.stderr);
        assert!(ended
            .stderr
            .contains("오류: 새 이슈를 볼 저장소가 없습니다"));
    }
}

#[test]
fn a_damaged_ledger_is_described_without_what_it_holds() {
    let home = Home::watching(&[APP]);
    home.lists(APP, "open", &[issue(APP, 11)]);
    assert_eq!(home.code(&["run", "intake"]), 0);
    let whole = home.ledger();
    let secret = "SECRET, expected TITLE";
    for (field, value) in [
        ("untrusted", json!(secret)),
        ("facts", json!([secret])),
        ("state", json!(secret)),
        ("first", json!(secret)),
        ("truncated", json!([{"a": secret}])),
        ("claimed", json!(secret)),
    ] {
        let mut ledger = whole.clone();
        let items = ledger["scopes"]["new.issue"][APP]["items"].as_object_mut();
        let (key, item) = items.unwrap().iter_mut().next().unwrap();
        item[field] = value;
        let key = key.clone();
        home.write_ledger(&ledger);
        for command in ["run", "due"] {
            let ended = home.run(&[command, "intake"]);
            assert_eq!(ended.code, 4, "{field}");
            assert!(!ended.stderr.contains("SECRET"), "{}", ended.stderr);
            assert!(!ended.stderr.contains("TITLE"), "{}", ended.stderr);
            assert!(ended.stderr.contains(&key), "{}", ended.stderr);
            assert!(ended.stderr.contains(", expected "), "{}", ended.stderr);
        }
    }
}

#[test]
fn a_file_that_is_one_text_is_described_without_it() {
    for (file, code) in [("state/intake.json", 4), ("config.json", 3)] {
        let home = Home::watching(&[APP]);
        let text = json!("SECRET, expected TITLE").to_string();
        fs::write(home.at(&format!(".atelier/{file}")), text).unwrap();
        for command in ["run", "baseline", "preview", "due"] {
            let ended = home.run(&[command, "intake"]);
            assert_eq!(ended.code, code);
            assert!(ended.stderr.contains(file), "{}", ended.stderr);
            assert!(ended.stderr.contains("expected a map"), "{}", ended.stderr);
            assert!(!ended.stderr.contains("SECRET"), "{}", ended.stderr);
            assert!(!ended.stderr.contains("TITLE"), "{}", ended.stderr);
        }
    }
}

#[test]
fn the_field_that_is_wrong_is_named_without_its_value() {
    let item = |name: &str, value: Value| {
        let mut item = json!({"state": "pending", "first": PAST, "seen": PAST, "tries": 0,
                              "facts": {}, "untrusted": {}});
        item[name] = value;
        json!({"scopes": {"new.issue": {APP: {"items": {"k": item}}}}})
    };
    let scope = |scope: Value| json!({"scopes": {"new.issue": {APP: scope}}});
    let of_app = "new.issue: `example-org/app`: ";
    let number_as_key = "expected key to be a number in quotes";
    let cases = [
        (
            json!({"gen": "SECRET"}),
            "(`gen`: ".to_string(),
            "expected u64",
        ),
        (
            json!({"runs": "SECRET"}),
            "(`runs`: ".to_string(),
            ", expected ",
        ),
        (
            json!({"runs": {"open": "SECRET"}}),
            "(`runs`: `open`: ".to_string(),
            "expected a map",
        ),
        (
            json!({"runs": {"open": {"SECRET": {"at": 1}}}}),
            "(`runs`: `open`: ".to_string(),
            number_as_key,
        ),
        (
            json!({"runs": {"done": {"gen": "SECRET"}}}),
            "(`runs`: `done`: ".to_string(),
            "expected u64",
        ),
        (
            json!({"runs": {"unclaimed": -77}}),
            "(`runs`: `unclaimed`: ".to_string(),
            "expected u64",
        ),
        (
            scope(json!({"gen": "SECRET"})),
            format!("({of_app}`gen`: "),
            "expected u64",
        ),
        (
            scope(json!({"fail": {"code": "auth", "class": 77, "since": 1, "count": 1}})),
            format!("({of_app}`fail`: "),
            "",
        ),
        (
            item("untrusted", json!("SECRET")),
            format!("({of_app}`k`: `untrusted`: "),
            "expected a map",
        ),
        (
            item("state", json!("SECRET")),
            format!("({of_app}`k`: `state`: "),
            "`pending`",
        ),
        (
            item("state", json!(77)),
            format!("({of_app}`k`: `state`: "),
            "",
        ),
        (
            item("state", json!(["SECRET"])),
            format!("({of_app}`k`: `state`: "),
            "",
        ),
        (
            item("tries", json!(7_777_777_777_u64)),
            format!("({of_app}`k`: `tries`: "),
            "expected u32",
        ),
        (
            item("tries", json!(-77)),
            format!("({of_app}`k`: `tries`: "),
            "expected u32",
        ),
    ];
    for (mut ledger, place, expected) in cases {
        let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
        ledger["schema"] = json!(1);
        home.write_ledger(&ledger);
        for command in ["run", "due"] {
            let ended = home.run(&[command, "intake"]);
            assert_eq!(ended.code, 4, "{ledger}");
            let (_, told) = ended.stderr.split_once("intake.json: ").unwrap();
            assert!(told.contains(&place), "{told}");
            assert!(told.contains(expected), "{told}");
            assert!(!told.contains("SECRET") && !told.contains("77"), "{told}");
        }
    }
}

/// A `gh` in each of the folders `first` and `second`, by its content and mode.
fn with_gh_in(places: &[(&str, &str, u32)]) -> (Home, String) {
    let home = Home::watching(&[APP]);
    for (folder, content, mode) in places {
        fs::create_dir(home.at(folder)).unwrap();
        let program = home.at(folder).join("gh");
        write_executable(&program, content);
        fs::set_permissions(&program, fs::Permissions::from_mode(*mode)).unwrap();
    }
    let folders = places.iter().map(|(folder, ..)| home.at(folder));
    let folders = folders.chain([home.at("nothing")]);
    let path = std::env::join_paths(folders).unwrap();
    (home, path.into_string().unwrap())
}

const NO_GH: &str = "실행할 수 있는 `gh`를 찾지 못했습니다";
const UNUSABLE_GH: &str = "`gh`가 있지만 실행할 수 없습니다";

fn assert_gh_not_found(home: &Home, path: &str, told: &str, program: Option<&str>) {
    let place = program.map(|program| home.at(program).display().to_string());
    for command in ["run", "preview", "baseline"] {
        if command == "baseline" {
            let mut ledger = home.ledger();
            ledger["scopes"]["new.issue"][APP]["memo"] = json!({"floor": "x"});
            home.write_ledger(&ledger);
        }
        let mut asked = home.command(&[command, "intake"]);
        let ended = asked.env("PATH", path).output().unwrap();
        let stderr = String::from_utf8(ended.stderr).unwrap();
        assert_eq!(ended.status.code(), Some(5), "{stderr}");
        let line = stderr.lines().find(|line| line.contains("(gh_not_found)"));
        let line = line.unwrap_or_else(|| panic!("{command}: {stderr}"));
        assert!(line.contains(told), "{line}");
        if let Some(place) = &place {
            assert!(line.contains(place), "{line}");
        }
        let stdout = String::from_utf8(ended.stdout).unwrap();
        assert!(!stdout.contains("/gh"), "{stdout}");
        if command == "run" {
            assert_eq!(home.scope(APP)["fail"]["code"], "gh_not_found");
            assert_eq!(home.scope(APP)["fail"]["class"], "fix");
        }
    }
    assert_eq!(home.code(&["run", "health"]), 0);
    for job in ["intake", "health"] {
        let due = home.run(&["due", job]);
        assert!(due.stdout.contains("gh_not_found"), "{}", due.stdout);
        assert!(!due.stdout.contains("/gh"), "{}", due.stdout);
    }
    let folder = fs::read_dir(home.at(".atelier/state")).unwrap();
    for file in folder {
        let content = fs::read_to_string(file.unwrap().path()).unwrap();
        assert!(!content.contains("/gh"), "{content}");
    }
}

#[test]
fn a_gh_that_is_missing_and_one_that_cannot_run_are_told_apart() {
    let (home, path) = with_gh_in(&[]);
    assert_gh_not_found(&home, &path, NO_GH, None);
    let (home, path) = with_gh_in(&[("first", "#!/bin/sh\n", 0o644)]);
    assert_gh_not_found(&home, &path, NO_GH, None);

    for content in [
        "\u{7f}ELF\u{2}\u{1}\u{1}\u{3}",
        "no-such-command-in-gh\n",
        "#!/no/such/interpreter\n",
        "#!/bin/sh\nno-such-command-in-gh\n",
    ] {
        let (home, path) = with_gh_in(&[("first", content, 0o755)]);
        assert_gh_not_found(&home, &path, UNUSABLE_GH, Some("first/gh"));
    }
}

#[test]
fn a_configured_gh_that_cannot_run_is_told_with_its_path() {
    for (configured, told, program) in [
        ("first/gh", UNUSABLE_GH, Some("first/gh")),
        ("first", UNUSABLE_GH, Some("first")),
        ("first/missing", NO_GH, None),
        ("first/gh/missing", NO_GH, None),
    ] {
        let (home, path) = with_gh_in(&[("first", "#!/bin/sh\n", 0o644)]);
        let gh = home.at(configured);
        home.configure(json!({"schema": 1, "repos": [APP], "paths": {"gh": gh}}));
        assert_gh_not_found(&home, &path, told, program);
    }
}

#[test]
fn a_gh_without_permission_does_not_hide_the_next_one() {
    let (home, path) = with_gh_in(&[("first", "", 0o644)]);
    let path = format!("{path}:{}:/usr/bin:/bin", home.at("bin").display());
    let mut run = home.command(&["run", "intake"]);
    let ended = run.env("PATH", path).output().unwrap();
    assert_eq!(ended.status.code(), Some(1));
    assert_eq!(String::from_utf8(ended.stderr).unwrap(), "");
}

#[test]
fn the_last_repo_is_left_out_together_with_the_automation() {
    let home = Home::watching(&[APP]);
    let many: Vec<_> = (1..=1001).map(|number| issue(APP, number)).collect();
    home.lists(APP, "open", &many);
    let told = home.run(&["run", "intake"]).stderr;
    let (_, after) = told
        .split_once("atelier config set repos --unset`")
        .unwrap();
    assert!(
        after.contains("`intake`를 부르는 자동화도 끄세요"),
        "{told}"
    );

    home.fails(APP, "the 'example-org/app' repository has disabled issues");
    let told = home.run(&["run", "intake"]).stderr;
    assert!(told.contains("(issues_disabled)"), "{told}");
    let (before, _) = told.split_once("repos에서 빼세요").unwrap();
    assert!(before.contains("대기 건을 먼저 처리"), "{told}");
}

#[test]
fn a_baseline_that_cannot_be_read_starts_at_the_latest_issue_without_items() {
    let home = Home::watching(&[APP]);
    let mut ledger = home.ledger();
    ledger["scopes"]["new.issue"][APP]["memo"] = json!({"floor": ""});
    home.write_ledger(&ledger);
    home.fails(APP, "HTTP 401: Bad credentials");
    assert_eq!(home.code(&["baseline", "intake"]), 5);
    assert_eq!(home.scope(APP)["memo"], json!({"floor": ""}));

    home.recovers(APP);
    home.lists(APP, "all", &[issue(APP, 15)]);
    assert_eq!(home.code(&["baseline", "intake"]), 0);
    assert_eq!(home.scope(APP)["memo"], json!({"floor": "15"}));
}
