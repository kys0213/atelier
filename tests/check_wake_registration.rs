//! The command that a scheduler runs before it starts an agent, in the shells
//! that can be its `/bin/sh`.

mod fake_command;

use atelier::ade::core::texts::texts;
use atelier::config::core::key::Job;
use atelier::shared::exec;
use fake_command::add_command;
use serde_json::json;
use std::fs::{self, File};
use std::io::Write as _;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};
use tempfile::TempDir;

/// The program and the arguments before the command.
type Shell = &'static [&'static str];

const SHELLS: [Shell; 4] = [
    &["/bin/sh", "-c"],
    &["/bin/sh", "-e", "-c"],
    &["/bin/dash", "-c"],
    &["/bin/dash", "-e", "-c"],
];

/// A home folder with a space in its path.
struct Home {
    root: TempDir,
    shell: Shell,
}

impl Home {
    fn new(shell: Shell) -> Self {
        let root = TempDir::new().unwrap();
        fs::create_dir_all(root.path().join("a home/.local/bin")).unwrap();
        Home { root, shell }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.root.path().join("a home").join(name)
    }

    fn program(&self) -> PathBuf {
        self.at(".local/bin/atelier")
    }

    fn installs(&self, body: &str) {
        self.uninstall();
        add_command(&self.program(), body);
    }

    fn installs_real(&self) {
        self.uninstall();
        symlink(env!("CARGO_BIN_EXE_atelier"), self.program()).unwrap();
    }

    fn uninstall(&self) {
        let _ = fs::remove_file(self.program());
        let _ = fs::remove_file(self.at(".local/bin/atelier.body"));
    }

    fn configure(&self, config: impl ToString) {
        fs::create_dir_all(self.at(".atelier")).unwrap();
        fs::write(self.at(".atelier/config.json"), config.to_string()).unwrap();
    }

    fn stamp(&self) -> PathBuf {
        self.at(".atelier/wake/cli")
    }

    fn date(&self, seconds_ago: u64) {
        self.date_at(SystemTime::now() - Duration::from_secs(seconds_ago));
    }

    fn date_at(&self, time: SystemTime) {
        let file = File::options().write(true).open(self.stamp()).unwrap();
        file.set_modified(time).unwrap();
    }

    fn check(&self) -> i32 {
        self.check_of(Job::Health)
    }

    fn check_of(&self, job: Job) -> i32 {
        let mut command = Command::new(self.shell[0]);
        command.args(&self.shell[1..]).arg(texts(job).precheck);
        command.env_clear();
        command.env("HOME", self.at(""));
        command.env("PATH", "/usr/bin:/bin");
        let limit = Duration::from_secs(60);
        let ended = exec::run(&mut command, self.root.path(), limit).unwrap();
        ended.code.unwrap()
    }
}

fn in_each_shell(test: impl Fn(Shell)) {
    for shell in SHELLS {
        if Path::new(shell[0]).exists() {
            test(shell);
        } else {
            let in_ci = std::env::var_os("CI").is_some_and(|value| !value.is_empty());
            assert!(!in_ci, "no {shell:?}");
            // Unlike `eprintln!`, this is shown for a test that passes.
            let _ = writeln!(std::io::stderr(), "skipped: no {}", shell[0]);
        }
    }
}

#[test]
fn an_answer_of_the_program_is_passed_on() {
    in_each_shell(|shell| {
        for code in [0, 1, 3, 4, 5] {
            let home = Home::new(shell);
            home.installs(&format!(
                "[ \"$*\" = 'check run health --wake-on-failure' ] || exit 9; exit {code}"
            ));
            assert_eq!((home.check(), home.check()), (code, code), "{shell:?}");
            assert!(!home.at(".atelier").exists());
        }
    });
}

#[test]
fn the_answer_for_intake_is_passed_on_with_nothing_else() {
    in_each_shell(|shell| {
        let home = Home::new(shell);
        // The shell of macOS ends with 1 instead of 127 with `-e`.
        assert_ne!(home.check_of(Job::Intake), 0, "{shell:?}");
        for code in [0, 1, 2, 3, 4, 5, 101] {
            home.installs(&format!(
                "[ \"$*\" = 'check run intake' ] || exit 9; exit {code}"
            ));
            assert_eq!(home.check_of(Job::Intake), code, "{shell:?}");
        }
        assert!(!home.at(".atelier").exists());
    });
}

#[test]
fn a_program_that_cannot_answer_wakes_the_agent_once_in_fifty_minutes() {
    type Break = fn(&Home);
    let cases: [(&str, i32, Break); 6] = [
        ("missing", 127, |_| {}),
        ("not executable", 126, |home| {
            fs::write(home.program(), "#!/bin/sh\n").unwrap();
            fs::set_permissions(home.program(), PermissionsExt::from_mode(0o600)).unwrap();
        }),
        ("killed", 137, |home| home.installs("kill -KILL $$")),
        ("aborted", 134, |home| home.installs("exit 134")),
        ("panicked", 101, |home| home.installs("exit 101")),
        ("without the command", 2, |home| home.installs("exit 2")),
    ];
    in_each_shell(|shell| {
        for (name, code, break_it) in cases {
            let home = Home::new(shell);
            break_it(&home);
            assert_eq!((home.check(), home.check()), (0, code), "{shell:?}: {name}");
            home.date(50 * 60 - 30);
            assert_eq!(home.check(), code, "{shell:?}: {name}");
            // `find` on macOS takes a file up to a second older for younger.
            home.date(50 * 60 + 5);
            assert_eq!((home.check(), home.check()), (0, code), "{shell:?}: {name}");
        }
    });
}

#[test]
fn the_agent_is_woken_every_time_when_that_cannot_be_recorded() {
    in_each_shell(|shell| {
        let home = Home::new(shell);
        fs::write(home.at(".atelier"), "").unwrap();
        assert_eq!((home.check(), home.check()), (0, 0), "{shell:?}");
    });
}

#[test]
fn a_record_from_the_future_does_not_hide_a_failure() {
    in_each_shell(|shell| {
        let home = Home::new(shell);
        assert_eq!(home.check(), 0, "{shell:?}");
        home.date_at(SystemTime::now() + Duration::from_secs(24 * 60 * 60));
        assert_eq!((home.check(), home.check()), (0, 127), "{shell:?}");
    });
}

#[test]
fn the_agent_is_woken_when_the_present_cannot_be_marked() {
    in_each_shell(|shell| {
        let home = Home::new(shell);
        assert_eq!(home.check(), 0, "{shell:?}");
        let folder = home.at(".atelier/wake");
        let _ = fs::remove_file(folder.join("cli.now"));
        fs::set_permissions(&folder, PermissionsExt::from_mode(0o500)).unwrap();
        let ended = (home.check(), home.check());
        fs::set_permissions(&folder, PermissionsExt::from_mode(0o700)).unwrap();
        assert_eq!(ended, (0, 0), "{shell:?}");
    });
}

#[test]
fn the_real_program_takes_over_and_hands_back() {
    in_each_shell(|shell| {
        let home = Home::new(shell);
        home.configure(json!({"schema": 1}));
        assert_eq!((home.check(), home.check()), (0, 127), "{shell:?}");

        home.installs_real();
        assert_eq!(home.check(), 1, "{shell:?}");
        home.uninstall();
        assert_eq!((home.check(), home.check()), (0, 127), "{shell:?}");

        home.installs_real();
        home.configure("{");
        assert_eq!((home.check(), home.check()), (0, 3), "{shell:?}");
        home.configure(json!({"schema": 1}));
        assert_eq!(home.check(), 1, "{shell:?}");
        home.configure("{");
        assert_eq!((home.check(), home.check()), (0, 3), "{shell:?}");
    });
}
