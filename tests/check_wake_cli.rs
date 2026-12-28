mod check_home;
mod fake_command;

use check_home::*;
use serde_json::json;
use std::fs::{self, File};
use std::os::unix::fs::{symlink, PermissionsExt as _};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

const RUN: [&str; 3] = ["run", "health", "--wake-on-failure"];
const MINUTE: u64 = 60;

fn stamp(home: &Home, name: &str) -> PathBuf {
    home.at(".atelier/wake").join(name)
}

fn stamps(home: &Home) -> Vec<String> {
    let Ok(entries) = fs::read_dir(home.at(".atelier/wake")) else {
        return vec![];
    };
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.collect();
    names.sort();
    names
}

fn date(home: &Home, name: &str, time: SystemTime) {
    let file = File::options().write(true).open(stamp(home, name));
    file.unwrap().set_modified(time).unwrap();
}

fn ago(minutes: u64) -> SystemTime {
    SystemTime::now() - Duration::from_secs(minutes * MINUTE)
}

fn healthy() -> Home {
    Home::with_config(json!({"schema": 1, "repos": [APP]}))
}

fn break_health_ledger(home: &Home) {
    fs::create_dir_all(home.at(".atelier/state")).unwrap();
    fs::write(home.at(".atelier/state/health.json"), "{").unwrap();
}

#[test]
fn a_failure_wakes_the_agent_once_in_fifty_minutes() {
    let home = Home::with_config("{");
    let plain = home.run(&["run", "health"]);
    assert_eq!((plain.code, stamps(&home).len()), (3, 0));

    let first = home.run(&RUN);
    assert_eq!((first.code, &first.stderr), (0, &plain.stderr));
    assert_eq!(stamps(&home), ["health-3"]);
    let folder = fs::metadata(home.at(".atelier/wake")).unwrap();
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);

    let second = home.run(&RUN);
    assert_eq!((second.code, &second.stderr), (3, &plain.stderr));
    date(&home, "health-3", ago(49));
    assert_eq!(home.code(&RUN), 3);
    date(&home, "health-3", ago(50));
    assert_eq!(home.code(&RUN), 0);
    assert_eq!(home.code(&RUN), 3);
}

#[test]
fn another_failure_wakes_the_agent_at_once() {
    let home = Home::with_config("{");
    assert_eq!(home.code(&RUN), 0);
    home.configure(json!({"schema": 1, "repos": [APP]}));
    break_health_ledger(&home);
    assert_eq!(home.code(&RUN), 0);
    assert_eq!(home.code(&RUN), 4);

    home.configure(json!({"schema": 1, "repos": [APP]}));
    let intake = ["run", "intake", "--wake-on-failure"];
    let run = home.run(&intake);
    assert_eq!(run.code, 0);
    assert!(run.stderr.contains("(baseline_required)"));
    assert_eq!(home.code(&intake), 5);
    assert_eq!(stamps(&home), ["health-3", "health-4", "intake-5"]);
}

#[test]
fn a_failure_that_returns_after_a_recovery_wakes_the_agent_at_once() {
    for recovery in [&RUN[..], &RUN[..2]] {
        let home = Home::with_config("{");
        assert_eq!(home.code(&RUN), 0);
        home.configure(json!({"schema": 1, "repos": [APP]}));
        assert_eq!(home.code(recovery), 1);
        assert!(stamps(&home).is_empty());
        home.configure("{");
        assert_eq!(home.code(&RUN), 0);
    }
}

#[test]
fn a_run_that_ends_well_shows_that_the_program_works() {
    let home = Home::watching(&[APP]);
    let intake: &[&str] = &["run", "intake"];
    let place = || {
        fs::create_dir_all(home.at(".atelier/wake")).unwrap();
        for name in ["cli", "health-5"] {
            fs::write(stamp(&home, name), "").unwrap();
        }
    };
    place();
    assert_eq!(home.code(intake), 1);
    assert_eq!(stamps(&home), ["health-5"]);
    place();
    home.lists(APP, "open", &[issue(APP, 11)]);
    assert_eq!(home.code(intake), 0);
    assert_eq!(stamps(&home), ["health-5"]);

    place();
    home.configure("{");
    assert_eq!(home.code(intake), 3);
    assert_eq!(home.code(&["run", "intake", "--wake-on-failure"]), 0);
    assert_eq!(stamps(&home), ["cli", "health-5", "intake-3"]);
}

#[test]
fn work_and_no_change_keep_their_exit() {
    let home = healthy();
    assert_eq!(home.code(&RUN), 1);
    home.write_ledger("{");
    assert_eq!(home.code(&RUN), 0);
    assert!(home.run(&RUN).stdout.contains("대기 1"));
    assert!(!home.at(".atelier/wake").exists());
}

#[test]
fn a_mistake_in_the_arguments_does_not_wake_anyone() {
    let home = Home::with_config("{");
    let cases: [&[&str]; 3] = [
        &["run", "--wake-on-failure"],
        &["run", "health", "--wake-on-failure", "--nope"],
        &["due", "health", "--wake-on-failure"],
    ];
    for args in cases {
        assert_eq!(home.code(args), 2, "{args:?}");
    }
    assert!(stamps(&home).is_empty());
}

#[test]
fn a_job_that_does_not_exist_wakes_the_agent() {
    let home = healthy();
    let run = ["run", "../healht", "--wake-on-failure"];
    assert_eq!((home.code(&run), home.code(&run)), (0, 3));
    assert_eq!(stamps(&home), ["unknown-3"]);
}

#[test]
fn the_agent_is_woken_every_time_when_that_cannot_be_recorded() {
    let blocked = Home::with_config("{");
    fs::write(home_wake(&blocked), "").unwrap();
    let folder = Home::with_config("{");
    fs::create_dir_all(stamp(&folder, "health-3")).unwrap();
    for home in [blocked, folder] {
        for _ in 0..2 {
            let run = home.run(&RUN);
            assert_eq!(run.code, 0);
            assert!(run.stderr.contains("경고: "), "{}", run.stderr);
        }
    }

    let homeless = Home::new();
    for _ in 0..2 {
        let status = homeless.command(&RUN).env_remove("HOME").status();
        assert_eq!(status.unwrap().code(), Some(0));
    }
}

fn home_wake(home: &Home) -> PathBuf {
    home.at(".atelier/wake")
}

#[test]
fn a_record_that_cannot_be_right_is_replaced() {
    let home = Home::with_config("{");
    assert_eq!(home.code(&RUN), 0);
    date(
        &home,
        "health-3",
        SystemTime::now() + Duration::from_secs(60 * MINUTE),
    );
    assert_eq!((home.code(&RUN), home.code(&RUN)), (0, 3));

    let other = home.at("other");
    fs::write(&other, "text").unwrap();
    fs::remove_file(stamp(&home, "health-3")).unwrap();
    symlink(&other, stamp(&home, "health-3")).unwrap();
    assert_eq!((home.code(&RUN), home.code(&RUN)), (0, 3));
    assert_eq!(fs::read_to_string(other).unwrap(), "text");
}

#[test]
fn a_record_that_cannot_be_removed_does_not_change_the_answer() {
    let home = healthy();
    fs::create_dir_all(stamp(&home, "cli")).unwrap();
    let run = home.run(&RUN);
    assert_eq!(run.code, 1);
    assert!(run.stderr.contains("경고: "), "{}", run.stderr);
}
