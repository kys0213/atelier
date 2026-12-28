mod check_home;
mod fake_command;

use check_home::*;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::time::{Duration, SystemTime};

const HEALTH: &str = ".atelier/state/health.json";
const WAKE: [&str; 3] = ["run", "health", "--wake-on-failure"];
const LATER: &str = "new.discord";
const DAY: u64 = 24 * 60 * 60;

fn config(job: &str, checks: &[&str]) -> Value {
    json!({"schema": 1, "repos": [APP], "jobs": {job: {"checks": checks}}})
}

/// `APP` has a baseline and `checks` are what `job` does.
fn with_checks(job: &str, checks: &[&str]) -> Home {
    let home = Home::watching(&[APP]);
    home.configure(config(job, checks));
    home
}

fn due(home: &Home, job: &str) -> Value {
    let due = home.run(&["due", job]);
    assert_eq!(due.code, 0, "{}", due.stderr);
    serde_json::from_str(&due.stdout).unwrap()
}

fn keys(due: &Value) -> Vec<String> {
    let items = due["items"].as_array().unwrap().iter();
    items
        .map(|item| item["key"].as_str().unwrap().to_string())
        .collect()
}

/// Takes everything that waits and closes it.
fn close_all(home: &Home, job: &str) -> usize {
    let mut closed = 0;
    loop {
        let keys = keys(&due(home, job));
        if keys.is_empty() {
            return closed;
        }
        closed += keys.len();
        let mut args = vec!["ack", job];
        args.extend(keys.iter().map(String::as_str));
        assert_eq!(home.code(&args), 0);
    }
}

fn stamps(home: &Home) -> Vec<String> {
    let entries = fs::read_dir(home.at(".atelier/wake"));
    let names = entries.into_iter().flatten();
    names
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[test]
fn no_change_is_a_mistake_in_the_settings() {
    let home = with_checks("intake", &["new", LATER]);
    let run = home.run(&["run", "intake"]);
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (3, "새 건 0, 대기 0, 실패 0\n")
    );
    assert_eq!(home.ledger()["runs"]["done"]["exit"], 3);
    let advice = |line: &&str| line.contains(r#""new.discord" (jobs.intake.checks)"#);
    let line = run.stderr.lines().find(advice).unwrap();
    for part in [
        "atelier를 업데이트하세요",
        "설정에서 지우지 마세요",
        "`atelier config set jobs.intake.checks <남길 점검>`",
    ] {
        assert!(line.contains(part), "{line}");
    }
    home.configure(config("intake", &["new"]));
    assert_eq!(home.code(&["run", "intake"]), 1);
}

#[test]
fn a_failure_is_told_next_to_the_unknown_check() {
    let home = Home::watching(&[APP, OTHER]);
    let mut config = config("intake", &["new", LATER]);
    config["repos"] = json!([APP, OTHER]);
    home.configure(config);
    home.fails(OTHER, "HTTP 401: Bad credentials");
    let told = |code| {
        let run = home.run(&["run", "intake"]);
        assert_eq!(run.code, code, "{}", run.stderr);
        assert!(run.stderr.contains(LATER), "{}", run.stderr);
        assert!(run.stderr.contains("gh auth login"), "{}", run.stderr);
    };
    told(5);
    home.lists(APP, "open", &[issue(APP, 11)]);
    told(0);
}

#[test]
fn a_preview_ends_as_the_run_would() {
    let home = with_checks("intake", &["new", LATER]);
    let both = |code| {
        let preview = home.run(&["preview", "intake"]);
        let run = home.run(&["run", "intake"]);
        assert_eq!((preview.code, run.code), (code, code));
        assert!(preview.stderr.contains(LATER));
    };
    both(3);
    home.fails(APP, "HTTP 401: Bad credentials");
    both(5);
    home.recovers(APP);
    home.lists(APP, "open", &[issue(APP, 11)]);
    both(0);
}

#[test]
fn a_job_with_unknown_checks_only_opens_no_ledger() {
    let home = with_checks("intake", &[LATER]);
    let other = Home::with_config(config("health", &[LATER]));
    for (home, job) in [(&home, "intake"), (&other, "health")] {
        let before = home.snapshot();
        for args in [
            &["run", job][..],
            &["baseline", job],
            &["preview", job],
            &["due", job],
            &["ack", job, "key"],
        ] {
            let ended = home.run(args);
            assert_eq!((ended.code, ended.stdout.as_str()), (3, ""), "{args:?}");
            for part in [
                LATER.to_string(),
                "atelier를 업데이트하세요".to_string(),
                format!("`atelier config set jobs.{job}.checks <남길 점검>`"),
            ] {
                assert!(ended.stderr.contains(&part), "{}", ended.stderr);
            }
        }
        assert_eq!(home.snapshot(), before);
    }
}

#[test]
fn due_names_the_checks_that_its_job_skips() {
    let many: Vec<String> = (0..21).map(|index| format!("later.{index}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let (whole, longer) = ("가".repeat(100), "가".repeat(101));
    let cases: [(&[&str], Value); 7] = [
        (&[], json!({"total": 0, "names": [], "is_truncated": false})),
        (
            &[LATER, "b", LATER],
            json!({"total": 2, "names": [LATER, "b"], "is_truncated": false}),
        ),
        (
            &many[..20],
            json!({"total": 20, "names": &many[..20], "is_truncated": false}),
        ),
        (
            &many,
            json!({"total": 21, "names": &many[..20], "is_truncated": true}),
        ),
        (
            &[&whole],
            json!({"total": 1, "names": [whole], "is_truncated": false}),
        ),
        (
            &[&longer],
            json!({"total": 1, "names": [whole], "is_truncated": true}),
        ),
        (
            &["a\u{3164}\n\u{1b}"],
            json!({"total": 1, "names": ["a\u{3164}\n\u{1b}"], "is_truncated": false}),
        ),
    ];
    let home = Home::watching(&[APP]);
    for (unknown, expected) in cases {
        home.configure(config("intake", &[&["new"], unknown].concat()));
        assert_eq!(due(&home, "intake")["skipped_checks"], expected);
    }
    let printed = home.run(&["due", "intake"]).stdout;
    assert!(printed.contains(r#""a\u3164\n\u001b""#), "{printed}");

    let empty = json!({"total": 0, "names": [], "is_truncated": false});
    assert_eq!(due(&home, "health")["skipped_checks"], empty);
    home.configure(config("health", &["health", LATER]));
    let own = json!({"total": 1, "names": [LATER], "is_truncated": false});
    assert_eq!(due(&home, "health")["skipped_checks"], own);
}

#[test]
fn the_warning_is_short_and_shows_what_is_hidden() {
    let home = Home::watching(&[APP]);
    let many: Vec<String> = (0..21).map(|index| format!("later.{index}")).collect();
    let longer = "x".repeat(200_000);
    let hidden = "$(touch x)\u{3164}\u{202e}\n경고";
    let mut names = vec!["new", hidden, &longer];
    names.extend(many.iter().map(String::as_str));
    home.configure(config("intake", &names));
    for (code, args) in [
        (3, &["run", "intake"][..]),
        (0, &["baseline", "intake"]),
        (0, &["due", "intake"]),
        (5, &["ack", "intake", "key"]),
    ] {
        let ended = home.run(args);
        assert_eq!(ended.code, code, "{args:?}");
        let warnings = ended.stderr.lines().filter(|line| line.contains("later."));
        let warnings: Vec<_> = warnings.collect();
        assert_eq!(warnings.len(), 1, "{}", ended.stderr);
        let line = warnings[0];
        assert!(line.contains(r#""$(touch x)\u3164\u202e\n경고""#), "{line}");
        assert!(line.contains(&format!("\"{}\"…", "x".repeat(100))));
        assert!(!line.contains(&"x".repeat(101)));
        assert!(line.contains("later.17") && !line.contains("later.18"));
        assert!(line.contains("외 3개"), "{line}");
        for command in line.split('`').skip(1).step_by(2) {
            assert_eq!(command, "atelier config set jobs.intake.checks <남길 점검>");
        }
    }
}

#[test]
fn health_hands_out_the_unknown_check_of_another_job() {
    let home = with_checks("intake", &["new", LATER]);
    let run = home.run(&["run", "health"]);
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (0, "새 건 1, 대기 1, 실패 0\n")
    );
    let preview = home.run(&["preview", "health"]);
    let line = r#"  intake "new.discord" (check_unknown): "#;
    let mut lines = preview.stdout.lines();
    assert!(
        lines.any(|it| it.starts_with(line) && it.contains("업데이트")),
        "{}",
        preview.stdout
    );

    let given = due(&home, "health");
    let item = &given["items"][0];
    assert_eq!(
        (&item["rule"], &item["unit"]),
        (&json!("health.check"), &json!("intake"))
    );
    let facts = &item["facts"];
    let since = facts["since"].as_u64().unwrap();
    assert!(since > PAST);
    assert_eq!(
        facts.to_string(),
        json!({"job": "intake", "rule": null, "failed_unit": null, "check": LATER, "code": "check_unknown",
               "class": "fix", "since": since, "days": 0})
        .to_string()
    );
    assert_eq!(
        (&item["untrusted"], &item["truncated"]),
        (&json!({}), &json!([]))
    );
    assert_eq!(given["errors"], json!([]));

    let key = item["key"].as_str().unwrap();
    assert_eq!(home.code(&["ack", "health", key]), 0);
    let run = home.run(&["run", "health"]);
    assert_eq!(run.code, 1);
    let start = r#"이어지는 고장: intake "new.discord" (check_unknown): "#;
    assert!(run.stderr.lines().any(|line| line.starts_with(start)));

    home.configure(config("intake", &["new"]));
    let run = home.run(&["run", "health"]);
    assert_eq!((run.code, run.stderr.as_str()), (1, ""));
}

#[test]
fn an_unknown_check_of_health_itself_wakes_the_agent_once_a_day() {
    let home = with_checks("health", &["health", LATER]);
    assert_eq!(home.code(&WAKE), 0);
    assert_eq!(home.code(&WAKE), 0);
    let given = due(&home, "health");
    assert_eq!(given["items"][0]["facts"]["job"], "health");
    assert_eq!(home.code(&WAKE), 3);
    let key = &keys(&given)[0];
    assert_eq!(home.code(&["ack", "health", key]), 0);
    for args in [&WAKE[..], &WAKE[..2]] {
        let run = home.run(args);
        assert_eq!(run.code, 3);
        assert!(run.stderr.contains("이미 건으로 알렸습니다"));
    }
    assert!(stamps(&home).is_empty());

    let mut health: Value = serde_json::from_slice(&fs::read(home.at(HEALTH)).unwrap()).unwrap();
    let memo = &mut health["scopes"]["health.check"]["health"]["memo"]["check_unknown"];
    let entries = memo.as_object_mut().unwrap();
    assert_eq!(entries.len(), 1);
    for entry in entries.values_mut() {
        entry["since"] = json!(entry["since"].as_u64().unwrap() - DAY);
    }
    fs::write(home.at(HEALTH), health.to_string()).unwrap();
    assert_eq!(home.code(&WAKE), 0);
    assert_eq!(due(&home, "health")["items"][0]["facts"]["days"], 1);
}

#[test]
fn a_known_reason_does_not_hide_the_next_one() {
    let home = with_checks("health", &["health", LATER]);
    home.configure("{");
    assert_eq!((home.code(&WAKE), home.code(&WAKE)), (0, 3));
    home.configure(config("health", &["health", LATER]));
    assert_eq!(home.code(&WAKE), 0);
    assert_eq!(close_all(&home, "health"), 1);
    assert_eq!(home.code(&WAKE), 3);
    home.configure("{");
    assert_eq!((home.code(&WAKE), home.code(&WAKE)), (0, 3));
}

#[test]
fn a_known_reason_forgets_the_alarm_before_it() {
    let many: Vec<String> = (0..21).map(|index| format!("later.{index}")).collect();
    let mut checks = vec!["health"];
    checks.extend(many.iter().map(String::as_str));
    let home = with_checks("health", &checks);
    assert_eq!(home.code(&WAKE), 0);
    assert_eq!(close_all(&home, "health"), 20);
    assert_eq!((home.code(&WAKE), home.code(&WAKE)), (0, 3));
    home.configure(config("health", &checks[..21]));
    assert_eq!(home.code(&WAKE), 3);
    home.configure("{");
    assert_eq!(home.code(&WAKE), 0);
}

#[test]
fn a_misspelled_check_is_told_with_the_known_names() {
    let home = with_checks("intake", &["New"]);
    let known = "이 버전이 아는 점검: new, new.issue, health, health.check";
    for args in [["run", "intake"], ["run", "health"], ["preview", "health"]] {
        let told = home.run(&args);
        let told = told.stdout + &told.stderr;
        assert!(told.contains(known), "{told}");
        assert!(told.contains("atelier를 업데이트하세요"), "{told}");
    }
}

#[test]
fn a_known_reason_that_was_never_stored_wakes_the_agent() {
    let home = with_checks("health", &["health", LATER]);
    assert_eq!(home.code(&WAKE), 0);
    close_all(&home, "health");
    let lock = home.at(".atelier/state/health.json.atelier.lock");
    fs::remove_file(&lock).unwrap();
    fs::create_dir(&lock).unwrap();
    assert_eq!((home.code(&WAKE), home.code(&WAKE)), (0, 4));
}

#[test]
fn without_the_health_check_the_agent_is_woken_every_fifty_minutes() {
    let home = with_checks("health", &[LATER]);
    assert_eq!((home.code(&WAKE), home.code(&WAKE)), (0, 3));
    let stamp = File::options()
        .write(true)
        .open(home.at(".atelier/wake/health-3"));
    let before = SystemTime::now() - Duration::from_secs(50 * 60);
    stamp.unwrap().set_modified(before).unwrap();
    assert_eq!((home.code(&WAKE), home.code(&WAKE)), (0, 3));
}

#[test]
fn more_unknown_checks_than_health_names_wake_the_agent() {
    let many: Vec<String> = (0..21).map(|index| format!("later.{index}")).collect();
    let mut checks = vec!["health"];
    checks.extend(many.iter().map(String::as_str));
    for (count, woken) in [(20, false), (21, true)] {
        let home = with_checks("health", &checks[..count + 1]);
        assert_eq!(home.code(&WAKE), 0);
        assert_eq!(close_all(&home, "health"), 20);
        let ended = (home.code(&WAKE), home.code(&WAKE));
        assert_eq!(ended, if woken { (0, 3) } else { (3, 3) }, "{count}");
    }
}
