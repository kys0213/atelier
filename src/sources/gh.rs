//! The edge to the `gh` executable.

use crate::shared::clock::Deadline;
use crate::shared::exec::{self, Finished, Stopped};
use crate::shared::executable::{resolve_command, LookupError, ResolvedCommand};
use serde::Deserialize;
use std::cmp::Reverse;
use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

/// The system gives a file that is not a program to a shell, which ends with
/// these. So does a script around `gh` whose command is missing. `gh` itself
/// ends with 0, 1, 2, 4 or 8.
const SHELL_CANNOT_EXECUTE: i32 = 126;
const SHELL_FINDS_NO_COMMAND: i32 = 127;
const CALL_LIMIT: Duration = Duration::from_secs(20);
/// The most open issues that a repo can have.
pub const OPEN_LIMIT: usize = 1000;
/// The most issues that [`Gh::newest_issues`] gives.
pub const NEWEST: usize = 1000;
const FIELDS: &str = "number,url,title,author,labels,createdAt,state";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GhError {
    PathUnusable,
    /// No file in PATH that may be executed, or no file at the path in the
    /// settings.
    NotFound,
    /// There is a file at this path, and it does not run.
    CannotRun(PathBuf),
    TimedOut,
    OutputTooLarge,
    Auth,
    RepoNotFound,
    Incompatible,
    Network,
    RateLimited,
    ServerError,
    Forbidden,
    IssuesDisabled,
    UnexpectedFormat,
    /// More than [`OPEN_LIMIT`] are open.
    TooManyIssues,
    /// The time ended before the call.
    BudgetExhausted,
    Unknown,
}

/// `title`, `author` and `labels` are text that other people wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub number: u64,
    pub url: String,
    pub title: String,
    pub author: String,
    pub labels: Vec<String>,
    /// Seconds since the epoch.
    pub created_at: u64,
    pub open: bool,
}

pub struct Gh {
    configured: Option<String>,
    path: Option<OsString>,
    folder: PathBuf,
}

impl Gh {
    /// `configured` is the path in the settings, and the only one used when it
    /// is there. `path` is the PATH value. `gh` runs in `folder`.
    pub fn new(configured: Option<String>, path: Option<OsString>, folder: PathBuf) -> Self {
        Gh {
            configured,
            path,
            folder,
        }
    }

    /// The open issues numbered above `floor`, largest number first.
    ///
    /// `gh` lists by creation time, and an issue that was transferred from
    /// another repo has its old time and a new number. Only a whole list has
    /// every issue above the floor.
    pub fn open_issues(
        &self,
        repo: &str,
        floor: u64,
        deadline: &Deadline,
    ) -> Result<Vec<Issue>, GhError> {
        let mut issues = self.list(repo, "open", OPEN_LIMIT + 1, deadline)?;
        if issues.len() > OPEN_LIMIT {
            return Err(GhError::TooManyIssues);
        }
        issues.retain(|issue| issue.number > floor);
        Ok(issues)
    }

    /// The issues that were made last, closed ones included, largest number
    /// first.
    pub fn newest_issues(&self, repo: &str, deadline: &Deadline) -> Result<Vec<Issue>, GhError> {
        self.list(repo, "all", NEWEST, deadline)
    }

    /// The account that `gh` uses for github.com. A token in the environment
    /// comes before the account that is logged in.
    pub fn login(&self, deadline: &Deadline) -> Result<String, GhError> {
        let mut command = self.command()?;
        command.args(["api", "--hostname=github.com", "--jq=.login", "user"]);
        let stdout = self.ask(command, deadline)?;
        let login = String::from_utf8(stdout).unwrap_or_default();
        let login = login.trim_end();
        let known = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        if login.is_empty() || login.starts_with('-') || !login.chars().all(known) {
            return Err(GhError::UnexpectedFormat);
        }
        Ok(login.to_string())
    }

    /// The path of the program that the other calls start.
    pub fn program(&self) -> Result<PathBuf, GhError> {
        self.resolve().map(|resolved| resolved.program)
    }

    fn list(
        &self,
        repo: &str,
        state: &str,
        limit: usize,
        deadline: &Deadline,
    ) -> Result<Vec<Issue>, GhError> {
        let mut command = self.command()?;
        command.args(["issue", "list"]).args([
            format!("--repo=github.com/{repo}"),
            format!("--state={state}"),
            format!("--limit={limit}"),
            format!("--json={FIELDS}"),
        ]);
        let stdout = self.ask(command, deadline)?;
        parse(&stdout, repo, limit).ok_or(GhError::UnexpectedFormat)
    }

    /// What `gh` printed when it succeeded.
    fn ask(&self, mut command: Command, deadline: &Deadline) -> Result<Vec<u8>, GhError> {
        let remaining = deadline.remaining().ok_or(GhError::BudgetExhausted)?;
        let program = PathBuf::from(command.get_program());
        let finished =
            exec::run(&mut command, &self.folder, call_limit(remaining)).map_err(|stopped| {
                match stopped {
                    Stopped::NotStarted(e) if !is_about_the_file(&e) => GhError::Unknown,
                    Stopped::NotStarted(_) if program.exists() => {
                        GhError::CannotRun(program.clone())
                    }
                    Stopped::NotStarted(_) => GhError::NotFound,
                    Stopped::TimedOut => GhError::TimedOut,
                    Stopped::TooMuchOutput => GhError::OutputTooLarge,
                    Stopped::Io(_) => GhError::Unknown,
                }
            })?;
        match finished {
            Finished {
                code: Some(0),
                stdout,
                ..
            } => Ok(stdout),
            Finished {
                code: Some(SHELL_CANNOT_EXECUTE | SHELL_FINDS_NO_COMMAND),
                ..
            } => Err(GhError::CannotRun(program)),
            Finished { code, stderr, .. } => Err(classify(code, &String::from_utf8_lossy(&stderr))),
        }
    }

    fn resolve(&self) -> Result<ResolvedCommand, GhError> {
        let name = self.configured.as_deref().unwrap_or("gh");
        resolve_command(name, self.path.as_deref()).map_err(|error| match error {
            LookupError::NoAbsoluteEntry => GhError::PathUnusable,
            LookupError::NotFound => GhError::NotFound,
        })
    }

    fn command(&self) -> Result<Command, GhError> {
        let resolved = self.resolve()?;
        let mut command = Command::new(resolved.program);
        command.current_dir(&self.folder).env("PATH", resolved.path);
        for name in [
            "GH_HOST",
            "GH_REPO",
            "GH_DEBUG",
            "DEBUG",
            "GH_FORCE_TTY",
            "CLICOLOR_FORCE",
        ] {
            command.env_remove(name);
        }
        command.env("GH_TELEMETRY", "false");
        for name in ["GH_PROMPT_DISABLED", "GH_NO_UPDATE_NOTIFIER", "NO_COLOR"] {
            command.env(name, "1");
        }
        Ok(command)
    }
}

/// Whether a program did not start because of its file. A missing interpreter
/// is `NotFound` too.
fn is_about_the_file(error: &io::Error) -> bool {
    const ENOEXEC: i32 = 8;
    const MACOS_EBADARCH: i32 = 86;
    const MACOS_EBADMACHO: i32 = 88;
    let code = error.raw_os_error();
    matches!(
        error.kind(),
        ErrorKind::NotFound | ErrorKind::PermissionDenied | ErrorKind::NotADirectory
    ) || code == Some(ENOEXEC)
        || (cfg!(target_os = "macos") && matches!(code, Some(MACOS_EBADARCH | MACOS_EBADMACHO)))
}

fn call_limit(remaining: Duration) -> Duration {
    remaining.min(CALL_LIMIT)
}

/// How `gh` starts the text of a connection that failed or broke. The first
/// three are for a request that got no answer, the others for a broken answer.
const CONNECTION: [&str; 7] = [
    "Post \"https://",
    "Get \"https://",
    "error connecting to ",
    "unexpected EOF",
    "read tcp ",
    "stream error: ",
    "http2: ",
];

/// `gh` ends with 1 for most failures, so only its text tells them apart.
/// GitHub also answers a request over its rate limit with 200.
fn classify(code: Option<i32>, stderr: &str) -> GhError {
    let has = |text: &str| stderr.contains(text);
    let line_starts = |text: &str| stderr.lines().any(|line| line.starts_with(text));
    let rate_limit = stderr.to_ascii_lowercase().contains("rate limit");
    if code == Some(4) || has("HTTP 401") {
        GhError::Auth
    } else if has("Could not resolve to a Repository") {
        GhError::RepoNotFound
    } else if has("Unknown JSON field") {
        GhError::Incompatible
    } else if CONNECTION.into_iter().any(line_starts) {
        GhError::Network
    } else if has("HTTP 429") || rate_limit {
        GhError::RateLimited
    } else if has("HTTP 5") {
        GhError::ServerError
    } else if has("HTTP 403") || has(" SAML ") {
        GhError::Forbidden
    } else if has("has disabled issues") {
        GhError::IssuesDisabled
    } else {
        GhError::Unknown
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawIssue {
    number: u64,
    url: String,
    title: String,
    author: RawAuthor,
    labels: Vec<RawLabel>,
    created_at: String,
    state: RawState,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
enum RawState {
    Open,
    Closed,
}

#[derive(Deserialize)]
struct RawAuthor {
    login: String,
}

#[derive(Deserialize)]
struct RawLabel {
    name: String,
}

/// Largest number first. `None` for anything but different issues of `repo`, at
/// most `limit`.
fn parse(stdout: &[u8], repo: &str, limit: usize) -> Option<Vec<Issue>> {
    let mut raw: Vec<RawIssue> = serde_json::from_slice(stdout).ok()?;
    raw.sort_by_key(|issue| Reverse(issue.number));
    let repeated = raw.windows(2).any(|pair| pair[0].number == pair[1].number);
    if raw.len() > limit || repeated {
        return None;
    }
    let issues = raw.into_iter().map(|issue| {
        is_issue_url(&issue.url, repo, issue.number).then_some(())?;
        Some(Issue {
            created_at: epoch_seconds(&issue.created_at)?,
            open: issue.state == RawState::Open,
            number: issue.number,
            url: issue.url,
            title: issue.title,
            author: issue.author.login,
            labels: issue.labels.into_iter().map(|label| label.name).collect(),
        })
    });
    issues.collect()
}

fn is_issue_url(url: &str, repo: &str, number: u64) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let expected = format!("github.com/{repo}");
    let Some((place, issue)) = rest.split_at_checked(expected.len()) else {
        return false;
    };
    place.eq_ignore_ascii_case(&expected) && issue == format!("/issues/{number}")
}

/// Reads the one form that GitHub writes: `2026-12-27T09:30:00Z`.
fn epoch_seconds(text: &str) -> Option<u64> {
    let digits = text.as_bytes();
    let form = b"dddd-dd-ddTdd:dd:ddZ";
    let matches = digits.len() == form.len()
        && digits.iter().zip(form).all(|(digit, form)| match form {
            b'd' => digit.is_ascii_digit(),
            _ => digit == form,
        });
    if !matches {
        return None;
    }
    let part = |range: std::ops::Range<usize>| text[range].parse::<u64>().ok();
    let (year, month, day) = (part(0..4)?, part(5..7)?, part(8..10)?);
    let (hour, minute, second) = (part(11..13)?, part(14..16)?, part(17..19)?);
    let leap = |year: u64| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    let february = if leap(year) { 29 } else { 28 };
    let months = [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let days_in_month = *months.get(month.checked_sub(1)? as usize)?;
    let valid = year >= 1970
        && (1..=days_in_month).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60;
    if !valid {
        return None;
    }
    let days = (1970..year)
        .map(|y| if leap(y) { 366 } else { 365 })
        .sum::<u64>()
        + months[..month as usize - 1].iter().sum::<u64>()
        + day
        - 1;
    Some(((days * 24 + hour) * 60 + minute) * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_gets_20_seconds_or_what_is_left() {
        for (remaining, limit) in [(45, 20), (20, 20), (7, 7)] {
            let limit = Duration::from_secs(limit);
            assert_eq!(call_limit(Duration::from_secs(remaining)), limit);
        }
    }
}
