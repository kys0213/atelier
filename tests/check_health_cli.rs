mod check_home;
mod fake_command;

use check_home::*;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};

const HEALTH: &str = ".atelier/state/health.json";

fn with_intake(ledger: impl ToString) -> Home {
    let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
    home.write_ledger(ledger);
    home
}

fn failing(code: &str) -> Value {
    json!({"schema": 1, "scopes": {"new.issue": {APP:
        {"fail": {"code": code, "class": "fix", "since": PAST, "count": 2}}}}})
}

fn due(home: &Home) -> Vec<Value> {
    let due = home.run(&["due", "health"]);
    assert_eq!((due.code, due.stderr.as_str()), (0, ""));
    let due: Value = serde_json::from_str(&due.stdout).unwrap();
    assert_eq!(due["job"], "health");
    due["items"].as_array().unwrap().clone()
}

#[test]
fn a_failure_of_another_job_is_handed_out_and_closed() {
    let home = Home::watching(&["Example-Org/App"]);
    home.fails("Example-Org/App", "HTTP 401: Bad credentials");
    assert_eq!(home.code(&["run", "intake"]), 5);

    let run = home.run(&["run", "health"]);
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (0, "새 건 1, 대기 1, 실패 0\n")
    );
    let items = due(&home);
    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(
        (&item["rule"], &item["unit"]),
        (&json!("health.check"), &json!("intake"))
    );
    let facts = item["facts"].as_object().unwrap();
    let names: Vec<_> = facts.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "job",
            "rule",
            "failed_unit",
            "check",
            "code",
            "class",
            "since",
            "days"
        ]
    );
    assert_eq!(facts["failed_unit"], "Example-Org/App");
    assert_eq!(facts["check"], Value::Null);
    assert_eq!(
        (&item["untrusted"], &item["truncated"]),
        (&json!({}), &json!([]))
    );

    let key = item["key"].as_str().unwrap();
    assert_eq!(home.code(&["ack", "health", key, "--result", "acted"]), 0);
    assert_eq!(home.code(&["run", "health"]), 1);

    home.recovers("Example-Org/App");
    assert_eq!(home.code(&["run", "intake"]), 1);
    assert_eq!(home.code(&["run", "health"]), 1);
}

#[test]
fn a_repo_that_atelier_fails_to_read_is_told_while_the_others_are_read() {
    let home = Home::watching(&["Example-Org/App", OTHER]);
    assert_eq!(home.code(&["run", "intake"]), 1);
    let mut ledger = home.ledger();
    ledger["scopes"]["new.issue"][APP]["fail"] =
        json!({"code": "internal_error", "class": "fix", "since": PAST, "count": 1});
    home.write_ledger(&ledger);

    let preview = home.run(&["preview", "health"]).stdout;
    let line = preview.lines().find(|line| line.contains("internal_error"));
    let line = line.unwrap();
    for part in ["atelier --version", "저장소 이름과 이슈의 글은 적지 마세요"] {
        assert!(line.contains(part), "{line}");
    }

    for added in [1, 0] {
        let run = home.run(&["run", "health"]);
        let summary = format!("새 건 {added}, 대기 1, 실패 0\n");
        assert_eq!((run.code, run.stdout), (0, summary));
    }
    let items = due(&home);
    assert_eq!(items[0]["facts"]["failed_unit"], "Example-Org/App");
    assert_eq!(items[0]["facts"]["code"], "internal_error");
    assert_eq!(home.code(&["run", "health"]), 1);
    let key = items[0]["key"].as_str().unwrap();
    assert_eq!(home.code(&["ack", "health", key]), 0);
    assert_eq!(home.code(&["run", "health"]), 1);
}

/// The document that `due health` gives.
fn due_errors(home: &Home) -> Value {
    let due = home.run(&["due", "health"]);
    assert_eq!((due.code, due.stderr.as_str()), (0, ""));
    serde_json::from_str::<Value>(&due.stdout).unwrap()["errors"].take()
}

#[test]
fn a_failure_that_goes_on_is_told_after_its_item_is_closed() {
    let home = Home::watching(&["Example-Org/App", OTHER]);
    let mut ledger = home.ledger();
    ledger["scopes"]["new.issue"][APP]["fail"] =
        json!({"code": "internal_error", "class": "fix", "since": PAST, "count": 3});
    home.write_ledger(&ledger);
    let before = fs::read(home.ledger_path()).unwrap();
    let start = "이어지는 고장: new.issue Example-Org/App (internal_error): \
                 2023-11-14 22:13 UTC부터 3번 연속 실패했습니다. ";
    let told = |code| {
        let run = home.run(&["run", "health"]);
        assert_eq!(run.code, code, "{}", run.stderr);
        let lines: Vec<_> = run.stderr.lines().collect();
        let line = lines.iter().find(|line| line.starts_with(start));
        assert!(
            line.is_some_and(|line| line.contains("atelier --version")),
            "{lines:?}"
        );
    };
    let errors = json!([{"rule": "new.issue", "unit": "Example-Org/App",
                         "code": "internal_error", "class": "fix",
                         "since": PAST, "consecutive": 3}]);
    told(0);
    let key = due(&home)[0]["key"].as_str().unwrap().to_string();
    told(1);
    assert_eq!(due_errors(&home), errors);
    assert_eq!(home.code(&["ack", "health", &key]), 0);
    told(1);
    assert_eq!(due_errors(&home), errors);
    assert!(due(&home).is_empty());
    assert_eq!(fs::read(home.ledger_path()).unwrap(), before);

    ledger["scopes"]["new.issue"][APP]["fail"] = Value::Null;
    home.write_ledger(&ledger);
    let run = home.run(&["run", "health"]);
    assert_eq!((run.code, run.stderr.as_str()), (1, ""));
    assert_eq!(due_errors(&home), json!([]));
}

#[test]
fn only_failures_that_need_help_go_on_in_the_answer() {
    let home = with_intake(json!({"schema": 1}));
    for (code, class, count, told) in [
        ("timeout", "transient", 1, 0),
        ("timeout", "transient", 2, 1),
        ("auth", "fix", 1, 1),
    ] {
        let fail = json!({"code": code, "class": class, "since": PAST, "count": count});
        home.write_ledger(json!({"schema": 1, "scopes": {"new.issue":
            {APP: {"fail": fail}, OTHER: {"fail": fail}}}}));
        let errors = due_errors(&home);
        assert_eq!(errors.as_array().unwrap().len(), told, "{code} {count}");
        let run = home.run(&["run", "health"]);
        assert_eq!(run.stderr.matches("이어지는 고장").count(), told);
    }
    home.write_ledger("{");
    assert_eq!(due_errors(&home), json!([]));
}

fn waiting(rounds: u64) -> Value {
    let item = json!({"state": "pending", "first": PAST, "seen": PAST, "tries": 0,
                      "facts": {}, "untrusted": {}});
    json!({"schema": 1, "runs": {"unclaimed": rounds},
           "scopes": {"new.issue": {APP: {"items": {"k": item}}}}})
}

fn dead_round() -> Value {
    json!({"schema": 1, "gen": 1, "runs": {"open": {"1": {"at": PAST}}}})
}

#[test]
fn a_failure_of_a_whole_job_is_told_after_its_item_is_closed() {
    let past = "2023-11-14 22:13 UTC부터 ";
    for (code, ledger, since) in [
        ("round_unfinished", dead_round().to_string(), past),
        ("items_unclaimed", waiting(3).to_string(), past),
        ("ledger_unreadable", "{".to_string(), " UTC부터 "),
    ] {
        let home = with_intake(ledger);
        let start = format!("이어지는 고장: intake ({code}): ");
        let told = |exit| {
            let run = home.run(&["run", "health"]);
            assert_eq!(run.code, exit, "{}", run.stderr);
            let lines: Vec<_> = run.stderr.lines().collect();
            let lines: Vec<_> = lines.iter().filter(|line| line.contains("고장")).collect();
            assert_eq!(lines.len(), 1, "{code}: {}", run.stderr);
            assert!(lines[0].starts_with(&start), "{}", lines[0]);
            assert!(lines[0].contains(since), "{}", lines[0]);
            assert!(lines[0].contains("`atelier check "), "{}", lines[0]);
        };
        told(0);
        let items = due(&home);
        assert_eq!(items[0]["facts"]["code"], code);
        told(1);
        let key = items[0]["key"].as_str().unwrap();
        assert_eq!(home.code(&["ack", "health", key]), 0);
        told(1);
        assert_eq!(due_errors(&home), json!([]));

        let ended = json!({"gen": 9, "at": PAST, "end": PAST, "exit": 1});
        home.write_ledger(json!({"schema": 1, "gen": 9, "runs": {"done": ended}}));
        let run = home.run(&["run", "health"]);
        assert_eq!((run.code, run.stderr.as_str()), (1, ""), "{code}");
    }
}

#[test]
fn a_dead_round_is_not_told_while_there_is_no_repo_to_read() {
    let home = with_intake(dead_round());
    let run = || {
        let run = home.run(&["run", "health"]);
        (run.code, run.stderr.contains("intake (round_unfinished): "))
    };
    assert_eq!(run(), (0, true));
    home.configure(json!({"schema": 1}));
    assert_eq!(run(), (1, false));

    home.configure(json!({"schema": 1, "repos": [APP]}));
    assert_eq!(run(), (0, true));
    for state in ["all", "open"] {
        home.lists(APP, state, &[]);
    }
    assert_eq!(home.code(&["baseline", "intake"]), 0);
    assert_eq!(run(), (0, true));
    assert_eq!(home.code(&["run", "intake"]), 1);
    assert_eq!(run(), (1, false));
}

#[test]
fn the_other_failures_of_a_job_are_told_without_a_repo() {
    for (code, ledger) in [
        ("items_unclaimed", waiting(3).to_string()),
        ("ledger_unreadable", "{".to_string()),
    ] {
        let home = Home::with_config(json!({"schema": 1}));
        home.write_ledger(ledger);
        let told = home.run(&["run", "health"]);
        assert_eq!(told.code, 0);
        assert!(
            told.stderr.contains("저장소를 다시 넣고"),
            "{}",
            told.stderr
        );
        if code == "items_unclaimed" {
            for command in ["run", "preview"] {
                let told = home.run(&[command, "health"]);
                let told = told.stdout + &told.stderr;
                let line = told.lines().find(|line| line.contains("(items_unclaimed)"));
                let line = line.unwrap();
                assert!(line.contains("저장소를 다시 넣고"), "{line}");
                assert!(line.contains("`atelier check run intake`"), "{line}");
                assert!(!line.contains("check due"), "{line}");
            }
        }
        assert_eq!(due(&home)[0]["facts"]["code"], code);
    }
}

#[test]
fn a_job_without_a_known_check_is_not_one_without_a_repo() {
    for checks in [json!([]), json!(["new.discord"])] {
        for (code, ledger, command) in [
            (
                "items_unclaimed",
                waiting(3).to_string(),
                "`atelier check run intake`",
            ),
            (
                "ledger_unreadable",
                "{".to_string(),
                "`atelier check preview intake`",
            ),
        ] {
            let home = Home::with_config(json!({"schema": 1, "repos": [APP],
                "jobs": {"intake": {"checks": checks}}}));
            home.write_ledger(ledger);
            for asked in ["run", "preview"] {
                let told = home.run(&[asked, "health"]);
                let told = told.stdout + &told.stderr;
                let start = format!("({code}): ");
                let line = told.lines().find(|line| line.contains(&start)).unwrap();
                assert!(line.contains("jobs.intake.checks"), "{line}");
                assert!(line.contains("아는 점검"), "{line}");
                assert!(line.contains(command), "{line}");
                assert!(!line.contains("check due"), "{line}");
                assert!(!line.contains("저장소"), "{line}");
            }
        }
    }
}

#[test]
fn repos_that_fail_together_are_told_in_one_answer() {
    let repos: Vec<_> = (1..=12).map(|n| format!("example-org/r{n}")).collect();
    let repos: Vec<_> = repos.iter().map(String::as_str).collect();
    for (count, handed_out, left) in [(3, vec![3, 0], 0), (12, vec![10, 2, 0], 2)] {
        let repos = &repos[..count];
        let home = Home::watching(repos);
        repos.iter().for_each(|repo| home.fails(repo, "HTTP 401"));
        assert_eq!(home.code(&["run", "intake"]), 5);
        let run = home.run(&["run", "health"]);
        assert_eq!(run.code, 0);
        assert_eq!(run.stdout, format!("새 건 {count}, 대기 {count}, 실패 0\n"));
        assert_eq!(run.stderr.matches(" (auth): ").count(), count);

        let mut told = Vec::new();
        for (round, expected) in handed_out.into_iter().enumerate() {
            let due = home.run(&["due", "health"]);
            let due: Value = serde_json::from_str(&due.stdout).unwrap();
            let items = due["items"].as_array().unwrap();
            assert_eq!(items.len(), expected);
            if round == 0 {
                assert_eq!(due["pending_remaining"], left);
                assert_eq!(home.code(&["run", "health"]), i32::from(left == 0));
            }
            let errors = due["errors"].as_array().unwrap().iter();
            let mut errors: Vec<_> = errors.map(|it| it["unit"].as_str().unwrap()).collect();
            errors.sort();
            let mut all = repos.to_vec();
            all.sort();
            assert_eq!(errors, all);
            told.extend(items.iter().map(|item| item["key"].to_string()));
        }
        told.sort();
        told.dedup();
        assert_eq!(told.len(), count);
        assert_eq!(home.code(&["run", "health"]), 1);
    }
}

#[test]
fn without_a_job_to_watch_the_ledger_stays() {
    let home = with_intake(failing("auth"));
    assert_eq!(home.code(&["run", "health"]), 0);
    let before = fs::read(home.at(HEALTH)).unwrap();
    let checks = json!(["health"]);
    let jobs = json!({"intake": {"checks": checks}, "health": {"checks": checks}});
    home.configure(json!({"schema": 1, "repos": [APP], "jobs": jobs}));
    for command in ["run", "baseline", "preview", "due"] {
        assert_eq!(home.code(&[command, "health"]), 3, "{command}");
    }
    assert_eq!(fs::read(home.at(HEALTH)).unwrap(), before);
}

#[test]
fn a_ledger_that_cannot_be_read_is_told_and_not_touched() {
    let wrong_form = json!({"schema": 1, "scopes": 3}).to_string();
    let newer = json!({"schema": 2}).to_string();
    for content in ["{", &wrong_form, &newer, ""] {
        let home = with_intake(content);
        assert_told_once(&home, content);
        assert_eq!(fs::read_to_string(home.ledger_path()).unwrap(), content);
        home.write_ledger(r#"{"schema": 1}"#);
        assert_eq!(home.code(&["run", "health"]), 1, "{content:?}");
        assert!(due(&home).is_empty());
    }

    let home = with_intake(json!({"schema": 1}));
    let mode = |mode| fs::set_permissions(home.ledger_path(), PermissionsExt::from_mode(mode));
    mode(0o000).unwrap();
    assert_told_once(&home, "no permission");
    mode(0o600).unwrap();
    assert_eq!(home.code(&["run", "health"]), 1);

    let home = with_intake("");
    fs::remove_file(home.ledger_path()).unwrap();
    symlink(home.at("missing.json"), home.ledger_path()).unwrap();
    assert_told_once(&home, "dangling link");
    assert!(!home.at("missing.json").exists());
}

fn assert_told_once(home: &Home, case: &str) {
    for added in [1, 0] {
        let run = home.run(&["run", "health"]);
        let summary = format!("새 건 {added}, 대기 1, 실패 0\n");
        assert_eq!((run.code, run.stdout), (0, summary), "{case}");
    }
    let preview = home.run(&["preview", "health"]);
    assert!(preview.stdout.contains("(ledger_unreadable): "), "{case}");
    let state = fs::read_dir(home.at(".atelier/state")).unwrap();
    let names: Vec<_> = state.map(|entry| entry.unwrap().file_name()).collect();
    assert!(!names.iter().any(|name| {
        let name = name.to_string_lossy();
        name.contains("intake") && name != "intake.json"
    }));
}

#[test]
fn a_job_that_never_ran_is_not_a_failure() {
    let home = Home::with_config(json!({"schema": 1}));
    assert_eq!(home.code(&["run", "health"]), 1);
    assert!(!home.ledger_path().exists());
}

#[test]
fn a_job_does_not_watch_itself() {
    let home = with_intake(json!({"schema": 1}));
    let dead =
        json!({"schema": 1, "gen": 1, "runs": {"open": {"1": {"at": PAST}}, "unclaimed": 9}});
    fs::write(home.at(HEALTH), dead.to_string()).unwrap();
    let run = home.run(&["run", "health"]);
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (1, "새 건 0, 대기 0, 실패 0\n")
    );
    let health: Value = serde_json::from_slice(&fs::read(home.at(HEALTH)).unwrap()).unwrap();
    let units = health["scopes"]["health.check"].as_object().unwrap();
    assert_eq!(units.keys().collect::<Vec<_>>(), ["health", "intake"]);
    assert_eq!(units["health"]["items"], json!({}));
}

#[test]
fn a_repo_removed_from_the_settings_is_no_longer_told() {
    let home = with_intake(failing("auth"));
    assert_eq!(home.code(&["run", "health"]), 0);
    home.configure(json!({"schema": 1, "repos": [OTHER]}));
    assert_eq!(home.code(&["run", "health"]), 1);
}

#[test]
fn a_preview_tells_what_failed_and_what_to_do() {
    let home = with_intake(failing("baseline_required"));
    let mut ledger = home.ledger();
    ledger["gen"] = json!(1);
    ledger["runs"] = json!({"unclaimed": 3, "open": {"1": {"at": PAST}}});
    let item = json!({"state": "pending", "first": PAST, "seen": PAST, "tries": 0,
                      "facts": {}, "untrusted": {}});
    ledger["scopes"]["new.issue"][APP]["items"] = json!({"k": item});
    home.write_ledger(&ledger);

    let before = home.snapshot();
    let preview = home.run(&["preview", "health"]);
    assert_eq!((preview.code, preview.stderr.as_str()), (0, ""));
    let lines: Vec<_> = preview.stdout.lines().collect();
    assert_eq!(lines.len(), 5, "{lines:?}");
    assert!(lines.contains(&"health.check intake: 대기 3건"));
    for (start, advice) in [
        ("  intake (round_unfinished): ", "atelier check run intake"),
        ("  intake (items_unclaimed): ", "atelier check due intake"),
        (
            "  intake (items_unclaimed): ",
            "직접 실행하면 건을 받아 갑니다",
        ),
        (
            "  new.issue example-org/app (baseline_required): ",
            "atelier check baseline intake",
        ),
    ] {
        let line = lines.iter().find(|line| line.starts_with(start));
        assert!(line.is_some_and(|line| line.contains(advice)), "{lines:?}");
    }
    assert_eq!(home.snapshot(), before);

    let run = home.run(&["run", "health"]);
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (0, "새 건 3, 대기 3, 실패 0\n")
    );
}

#[test]
fn a_preview_names_the_repo_to_leave_out() {
    let home = with_intake(failing("too_many_issues"));
    let preview = home.run(&["preview", "health"]);
    let advice = format!("| grep -vixF '{APP}')`");
    assert!(preview.stdout.contains(&advice), "{}", preview.stdout);
}

#[test]
fn a_job_without_baselines_says_so() {
    let home = with_intake(json!({"schema": 1}));
    let baseline = home.run(&["baseline", "health"]);
    assert_eq!(baseline.code, 0);
    assert_eq!(
        baseline.stdout,
        "health에는 기준이 필요한 점검이 없습니다\n"
    );
    assert!(!baseline.stderr.contains("이슈"), "{}", baseline.stderr);
}
