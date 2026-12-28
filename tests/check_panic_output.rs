//! A process has one panic hook, so every case runs in a process of its own.

mod fake_command;
mod orca_inside;

use atelier::check::commands::output::guarded;
use orca_inside::{assert_command_inside, point_at_no_orca};
use serde_json::{json, Value};
use std::panic::catch_unwind;
use std::process::Command;
use tempfile::TempDir;

const TITLE: &str = "TITLE of someone else";

/// What the ignored test `name` writes to stderr.
fn stderr_of(name: &str) -> String {
    let home = TempDir::new().unwrap();
    point_at_no_orca(home.path());
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.env_clear();
    command.env("HOME", home.path()).env("PATH", home.path());
    // Stops `ade` before it starts a program.
    command.env("ORCA_ENVIRONMENT", "elsewhere");
    command.args(["--ignored", "--exact", "--nocapture", name]);
    assert_command_inside(home.path(), &command);
    let output = command.output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stderr).unwrap()
}

/// The caller of `panicking` is in serde_json.
fn panic_in_a_dependency() {
    let mut text: Value = json!("text");
    text[TITLE] = json!(1);
}

fn run_check() {
    atelier::check::run_from(["check", "--version"]);
}

#[test]
#[ignore = "run by another test"]
fn a_check_that_panics() {
    run_check();
    let commands: [fn(); 2] = [|| panic!("{TITLE}"), panic_in_a_dependency];
    for command in commands {
        let exit = guarded(&mut Vec::new(), &mut std::io::stderr().lock(), |_| {
            command();
            unreachable!()
        });
        assert_eq!(exit.code(), 5);
    }
}

#[test]
#[ignore = "run by another test"]
fn another_command_that_panics() {
    atelier::config::run_from(["config", "get", "account"]);
    assert!(catch_unwind(|| panic!("{TITLE}")).is_err());
}

#[test]
#[ignore = "run by another test"]
fn a_command_that_reads_the_records_and_panics() {
    assert_eq!(
        atelier::ade::run_from(["ade", "plugin", "install", "--orca"]),
        2
    );
    assert!(catch_unwind(|| panic!("{TITLE}")).is_err());
}

#[test]
#[ignore = "run by another test"]
fn a_status_that_panics() {
    assert_eq!(atelier::status::run_from(["status"]), 0);
    assert!(catch_unwind(|| panic!("{TITLE}")).is_err());
}

#[test]
fn a_panic_after_reading_the_records_keeps_their_text_back() {
    for name in [
        "a_command_that_reads_the_records_and_panics",
        "a_status_that_panics",
    ] {
        let stderr = stderr_of(name);
        assert!(!stderr.contains(TITLE), "{stderr}");
        let place = "오류 위치: tests/check_panic_output.rs:";
        assert!(stderr.contains(place), "{stderr}");
    }
}

#[test]
fn a_panic_in_check_tells_its_place_and_not_its_text() {
    let stderr = stderr_of("a_check_that_panics");
    assert!(!stderr.contains(TITLE), "{stderr}");
    let places: Vec<_> = stderr
        .lines()
        .filter_map(|line| line.strip_prefix("오류 위치: "))
        .collect();
    assert_eq!(places.len(), 2, "{stderr}");
    let files = ["tests/check_panic_output.rs:", "serde_json-"];
    for (place, file) in places.iter().zip(files) {
        assert!(place.starts_with(file), "{place}");
        let line = place.rsplit_once(':').unwrap().1;
        assert!(line.parse::<u32>().is_ok(), "{place}");
    }
}

#[test]
fn a_panic_in_another_command_keeps_its_text() {
    let stderr = stderr_of("another_command_that_panics");
    assert!(stderr.contains(TITLE), "{stderr}");
}
