//! What the registration needs from other programs.

use crate::config::core::key::Job;
use crate::shared::clock::{Clock, Deadline, SystemClock};
use crate::shared::exec::{self, Stopped};
use crate::shared::executable::PATH_WHEN_UNSET;
use crate::sources::gh::{Gh, GhError};
use crate::sources::orca::{Orca, PRECHECK_TIMEOUT_SECONDS};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const LOGIN_LIMIT: Duration = Duration::from_secs(20);

pub struct Outside<'a> {
    pub orca: &'a dyn Orca,
    pub accounts: &'a dyn Accounts,
    pub program: &'a dyn Program,
    pub clock: &'a dyn Clock,
}

pub trait Accounts {
    /// The login on github.com.
    fn login(&self) -> Result<String, GhError>;
}

impl Accounts for Gh {
    fn login(&self) -> Result<String, GhError> {
        Gh::login(self, &Deadline::after(LOGIN_LIMIT, &SystemClock))
    }
}

/// The installed program, as an automation would start it.
pub trait Program {
    fn is_installed(&self) -> bool;
    fn check(&self, action: Action, job: Job) -> End;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Baseline,
    Run,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Action::Baseline => "baseline",
            Action::Run => "run",
        }
    }
}

/// How a check ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// `code` is `None` when a signal ended it.
    Exited {
        code: Option<i32>,
        stdout: String,
        stderr: String,
    },
    TimedOut,
    /// It gave no result for another reason.
    Lost(String),
}

pub const INSTALLED: &str = ".local/bin/atelier";

pub struct Installed {
    pub home: PathBuf,
    /// An existing folder.
    pub folder: PathBuf,
}

impl Program for Installed {
    fn is_installed(&self) -> bool {
        self.home.join(INSTALLED).exists()
    }

    fn check(&self, action: Action, job: Job) -> End {
        let mut command = command(&self.home, &self.folder, action, job);
        let limit = Duration::from_secs(PRECHECK_TIMEOUT_SECONDS);
        match exec::run(&mut command, &self.folder, limit) {
            Ok(finished) => End::Exited {
                code: finished.code,
                stdout: String::from_utf8_lossy(&finished.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&finished.stderr).into_owned(),
            },
            Err(Stopped::TimedOut) => End::TimedOut,
            Err(Stopped::TooMuchOutput) => End::Lost("출력이 너무 큽니다".to_string()),
            Err(Stopped::NotStarted(error) | Stopped::Io(error)) => End::Lost(error.to_string()),
        }
    }
}

/// Orca runs a precheck with `/bin/sh`, not with a login shell.
fn command(home: &Path, folder: &Path, action: Action, job: Job) -> Command {
    let line = format!(
        "\"$HOME/{INSTALLED}\" check {} {}",
        action.name(),
        job.name()
    );
    let mut command = Command::new("/bin/sh");
    command.args(["-c", &line]).current_dir(folder);
    command.env_clear();
    command.env("HOME", home).env("PATH", PATH_WHEN_UNSET);
    command
}
