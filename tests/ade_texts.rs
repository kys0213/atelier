mod fake_command;

use atelier::ade::core::texts::{is_marked, texts, Difference};
use atelier::check::core::engine::BUDGET;
use atelier::config::core::key::Job;
use atelier::shared::exec;
use atelier::shared::store::LOCK_WAIT;
use atelier::sources::orca::{Precheck, PRECHECK_TIMEOUT_SECONDS};
use fake_command::add_command;
use std::fs;
use std::process::Command;
use std::time::Duration;
use tempfile::TempDir;

/// The exit code and stdout of a shell with the environment of an automation.
fn shell(home: &TempDir, line: &str) -> (i32, String) {
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", line]).env_clear();
    shell.env("HOME", home.path()).env("PATH", "/usr/bin:/bin");
    let ended = exec::run(&mut shell, home.path(), Duration::from_secs(60)).unwrap();
    let stdout = String::from_utf8(ended.stdout).unwrap();
    (ended.code.unwrap(), stdout)
}

fn home_with_program(body: &str) -> TempDir {
    let home = TempDir::new().unwrap();
    fs::create_dir_all(home.path().join(".local/bin")).unwrap();
    add_command(&home.path().join(".local/bin/atelier"), body);
    home
}

#[test]
fn each_job_has_its_own_name_schedule_and_mark() {
    let found = Job::ALL.map(texts).map(|t| (t.name, t.schedule, t.mark));
    let expected = [
        ("atelier/intake", "*/10 * * * *", "[atelier:intake]"),
        ("atelier/health", "5 * * * *", "[atelier:health]"),
    ];
    assert_eq!(found, expected);
}

/// The minutes of an hour in which a job starts, every hour.
fn minutes(job: Job) -> Vec<u32> {
    let (minute, hours) = texts(job).schedule.split_once(' ').unwrap();
    assert_eq!(hours, "* * * *");
    match minute.strip_prefix("*/") {
        Some(step) => (0..60).step_by(step.parse().unwrap()).collect(),
        None => vec![minute.parse().unwrap()],
    }
}

/// `health` would take a round of `intake` that has only just begun for one
/// that did not end.
#[test]
fn the_two_jobs_never_start_in_the_same_minute() {
    let [intake, health] = [Job::Intake, Job::Health].map(minutes);
    for one in &health {
        for other in &intake {
            let apart = one.abs_diff(*other);
            let apart = apart.min(60 - apart);
            assert!(apart >= 5, "{one} and {other} are {apart} minutes apart");
        }
    }
    assert_eq!((intake.len() * 24, health.len() * 24), (144, 24));
}

/// Orca skips a run whose check takes too long, and tells nobody.
#[test]
fn a_check_ends_before_orca_stops_it() {
    let to_begin_and_to_end = LOCK_WAIT * 2;
    let longest = BUDGET + to_begin_and_to_end;
    assert!(longest < Duration::from_secs(PRECHECK_TIMEOUT_SECONDS));
}

#[test]
fn the_check_and_the_prompt_call_the_installed_program() {
    let home = home_with_program("echo \"$*\"; exit 5");
    for (job, checked) in [
        (Job::Intake, "check run intake\n"),
        (Job::Health, "check run health --wake-on-failure\n"),
    ] {
        let texts = texts(job);
        assert_eq!(shell(&home, texts.precheck), (5, checked.to_string()));
        let (command, _) = texts.prompt.split_once(" 를 실행하고").unwrap();
        let guided = format!("check guide {}\n", job.name());
        assert_eq!(shell(&home, command), (5, guided));
    }
}

#[test]
fn a_mark_is_the_whole_last_line() {
    for job in Job::ALL {
        let (prompt, mark) = (texts(job).prompt, texts(job).mark);
        assert_eq!(Job::ALL.map(|other| is_marked(prompt, other)), {
            Job::ALL.map(|other| other == job)
        });
        for marked in [
            mark.to_string(),
            format!("{prompt}\n"),
            format!("{prompt} \t\r\n\r\n \n"),
            prompt.replace('\n', "\r\n"),
            format!("other\n{mark}"),
        ] {
            assert!(is_marked(&marked, job), "{marked:?}");
        }
        for unmarked in [
            String::new(),
            format!("{prompt}\nmore"),
            format!("x{mark}"),
            format!(" {mark}"),
            format!("{mark}x"),
            mark.to_uppercase(),
        ] {
            assert!(!is_marked(&unmarked, job), "{unmarked:?}");
        }
    }
}

#[test]
fn only_line_ends_and_the_end_of_a_prompt_may_differ() {
    for job in Job::ALL {
        let texts = texts(job);
        let prompt = texts.prompt;
        for (stored, expected) in [
            (prompt.to_string(), Difference::Same),
            (prompt.replace('\n', "\r\n"), Difference::Tolerated),
            (format!("{prompt}\n"), Difference::Tolerated),
            (format!("{prompt} \r\n\n"), Difference::Tolerated),
            (prompt.replacen(' ', "  ", 1), Difference::Changed),
            (prompt.replacen('\n', " \n", 1), Difference::Changed),
            (prompt.replacen('\n', "\n\n", 1), Difference::Changed),
            (prompt.replacen('\n', "\r", 1), Difference::Changed),
            (format!(" {prompt}"), Difference::Changed),
            (prompt.replace(texts.mark, ""), Difference::Changed),
            (String::new(), Difference::Changed),
        ] {
            assert_eq!(texts.prompt_difference(&stored), expected, "{stored:?}");
        }
    }
}

#[test]
fn only_blanks_at_the_end_of_a_check_may_differ() {
    for job in Job::ALL {
        let texts = texts(job);
        let command = texts.precheck;
        let difference = |command: String, timeout_seconds| {
            texts.precheck_difference(Some(&Precheck {
                command,
                timeout_seconds,
                others: Default::default(),
            }))
        };
        for (stored, expected) in [
            (command.to_string(), Difference::Same),
            (format!("{command} "), Difference::Tolerated),
            (format!("{command}\n"), Difference::Tolerated),
            (format!(" {command}"), Difference::Changed),
            (command.replacen(' ', "  ", 1), Difference::Changed),
            (command.replace('"', "“"), Difference::Changed),
            (command.replace("$HOME", "/home/x"), Difference::Changed),
            (format!("{command};"), Difference::Changed),
            (String::new(), Difference::Changed),
        ] {
            assert_eq!(difference(stored.clone(), 60), expected, "{stored:?}");
        }
        assert_eq!(difference(command.to_string(), 61), Difference::Changed);
        assert_eq!(texts.precheck_difference(None), Difference::Changed);
    }
}
