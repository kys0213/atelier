mod fake_command;

use atelier::check::core::engine::{Class, Failure};
use atelier::shared::clock::{Clock, Deadline, SystemClock};
use atelier::sources::gh::{Gh, GhError, Issue};
use fake_command::add_command;
use serde_json::{json, Value};
use std::cell::Cell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const REPO: &str = "example-org/app";

/// Answers with `<state>-<limit>.json` beside the command, and keeps what it
/// was given.
const ANSWER: &str = r#"
for argument in "$@"; do
    printf '%s\n' "$argument" >> "$0.args"
    case $argument in
        --state=*) state=${argument#*=} ;;
        --limit=*) limit=${argument#*=} ;;
    esac
done
pwd -P > "$0.pwd"
env > "$0.env"
cat "${0%/*}/$state-$limit.json"
"#;

struct Fixture {
    home: TempDir,
}

impl Fixture {
    fn new(body: &str) -> Self {
        let home = TempDir::new().unwrap();
        for folder in ["bin", "folder"] {
            std::fs::create_dir(home.path().join(folder)).unwrap();
        }
        add_command(&home.path().join("bin/gh"), body);
        Fixture { home }
    }

    fn answering(pages: &[(&str, String)]) -> Self {
        let fx = Self::new(ANSWER);
        for (page, content) in pages {
            std::fs::write(fx.at(&format!("bin/{page}.json")), content).unwrap();
        }
        fx
    }

    fn at(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.at(name)).unwrap()
    }

    fn path(&self) -> OsString {
        let mut path = self.at("bin").into_os_string();
        path.push(":/usr/bin:/bin");
        path
    }

    fn gh(&self) -> Gh {
        Gh::new(None, Some(self.path()), self.at("folder"))
    }

    fn issues(&self, floor: u64) -> Result<Vec<Issue>, GhError> {
        self.gh().open_issues(REPO, floor, &ample())
    }

    /// The limits that `gh` was asked for.
    fn limits(&self) -> Vec<String> {
        let args = self.read("bin/gh.args");
        let limits = args.lines().filter_map(|arg| arg.strip_prefix("--limit="));
        limits.map(str::to_string).collect()
    }
}

fn ample() -> Deadline<'static> {
    Deadline::after(Duration::from_secs(600), &SystemClock)
}

fn issue(number: u64) -> Value {
    json!({
        "number": number,
        "url": format!("https://github.com/{REPO}/issues/{number}"),
        "title": "a title",
        "author": {"id": "x", "is_bot": false, "login": "octocat", "name": ""},
        "labels": [{"id": "y", "name": "bug", "description": "", "color": "fff"}],
        "createdAt": "2026-12-27T09:30:00Z",
    })
}

/// Issues numbered from `newest` down.
fn issues(newest: u64, count: u64) -> String {
    let numbers = (0..count).map(|index| issue(newest - index));
    Value::Array(numbers.collect()).to_string()
}

fn numbers(issues: Vec<Issue>) -> Vec<u64> {
    issues.into_iter().map(|issue| issue.number).collect()
}

#[test]
fn open_issues_above_the_floor_come_newest_first() {
    let fx = Fixture::answering(&[("open-100", issues(12, 5))]);
    let found = fx.issues(10).unwrap();
    let first = Issue {
        number: 12,
        url: "https://github.com/example-org/app/issues/12".to_string(),
        title: "a title".to_string(),
        author: "octocat".to_string(),
        labels: vec!["bug".to_string()],
        created_at: 1_798_363_800,
    };
    assert_eq!(found[0], first);
    assert_eq!(numbers(found), [12, 11]);
    assert_eq!(
        fx.read("bin/gh.args"),
        "issue\nlist\n--repo=github.com/example-org/app\n--state=open\n--limit=100\n\
         --json=number,url,title,author,labels,createdAt\n"
    );
}

#[test]
fn the_large_page_is_read_only_when_the_small_one_misses_the_floor() {
    let cases = [
        (99, 0, 0, Ok(99), &["100"][..]),
        (100, 901, 0, Ok(99), &["100"]),
        (100, 900, 999, Ok(100), &["100", "1000"]),
        (100, 1, 1000, Ok(999), &["100", "1000"]),
        (100, 0, 1000, Err(GhError::Truncated), &["100", "1000"]),
    ];
    for (small, floor, large, expected, limits) in cases {
        let fx = Fixture::answering(&[
            ("open-100", issues(1000, small)),
            ("open-1000", issues(1000, large)),
        ]);
        let found = fx.issues(floor).map(|issues| issues.len());
        assert_eq!(found, expected, "{small} {floor} {large}");
        assert_eq!(fx.limits(), limits, "{small} {floor} {large}");
    }
}

#[test]
fn the_latest_issue_counts_closed_ones_and_is_0_without_issues() {
    for (count, latest) in [(1, 42), (0, 0)] {
        let fx = Fixture::answering(&[("all-1", issues(42, count))]);
        assert_eq!(fx.gh().latest_issue(REPO, &ample()), Ok(latest));
    }
}

#[test]
fn only_urls_of_issues_in_the_repo_are_accepted() {
    for (url, accepted) in [
        ("https://github.com/example-org/app/issues/42", true),
        ("https://github.com/Example-Org/App/issues/42", true),
        ("https://GitHub.com/example-org/app/issues/42", true),
        ("http://github.com/example-org/app/issues/42", false),
        (
            "https://github.com.example.com/example-org/app/issues/42",
            false,
        ),
        ("https://github.com/example-org/other/issues/42", false),
        ("https://github.com/example-org/app/pull/42", false),
        ("https://github.com/example-org/app/issues/42x", false),
        ("https://github.com/example-org/app/issues/41", false),
        ("https://github.com/example-org/app", false),
    ] {
        let mut found = issue(42);
        found["url"] = url.into();
        let fx = Fixture::answering(&[("open-100", json!([found]).to_string())]);
        let expected = if accepted {
            Ok(url.to_string())
        } else {
            Err(GhError::UnexpectedFormat)
        };
        let found = fx.issues(0).map(|issues| issues[0].url.clone());
        assert_eq!(found, expected, "{url}");
    }
}

#[test]
fn an_answer_in_another_form_is_a_failure() {
    let with = |field: &str, value: Value| {
        let mut changed = issue(42);
        changed[field] = value;
        json!([changed]).to_string()
    };
    let mut answers = vec![
        String::new(),
        "{}".to_string(),
        "null".to_string(),
        "[".to_string(),
        json!([issue(1), issue(2)]).to_string(),
        json!([issue(2), issue(2)]).to_string(),
        issues(1000, 101),
        with("number", json!("42")),
        with("author", Value::Null),
        with("labels", json!([{}])),
        with("title", Value::Null),
    ];
    for time in [
        "2026-12-27",
        "2026-12-27T09:30:00+09:00",
        "2026-13-27T09:30:00Z",
        "2026-02-29T09:30:00Z",
        "2026-12-27T24:30:00Z",
        "1969-12-31T23:59:59Z",
    ] {
        answers.push(with("createdAt", time.into()));
    }
    for field in ["number", "url", "title", "author", "labels", "createdAt"] {
        let mut missing = issue(42);
        missing.as_object_mut().unwrap().remove(field);
        answers.push(json!([missing]).to_string());
    }
    for answer in answers {
        let fx = Fixture::answering(&[("open-100", answer.clone())]);
        let start: String = answer.chars().take(200).collect();
        assert_eq!(fx.issues(0), Err(GhError::UnexpectedFormat), "{start}");
    }
}

#[test]
fn times_are_read_as_seconds_since_the_epoch() {
    for (text, seconds) in [
        ("1970-01-01T00:00:00Z", 0),
        ("2024-02-29T12:00:01Z", 1_709_208_001),
        ("2100-03-01T00:00:00Z", 4_107_542_400),
    ] {
        let mut found = issue(42);
        found["createdAt"] = text.into();
        let fx = Fixture::answering(&[("open-100", json!([found]).to_string())]);
        assert_eq!(fx.issues(0).unwrap()[0].created_at, seconds, "{text}");
    }
}

#[test]
fn failures_are_told_apart_by_the_first_signal_that_fits() {
    let cases = [
        (4, "To get started with GitHub CLI, run: gh auth login", GhError::Auth),
        (1, "HTTP 401: Bad credentials (https://api.github.com/graphql)", GhError::Auth),
        (
            1,
            "GraphQL: Could not resolve to a Repository with the name 'example-org/app'. (repository)",
            GhError::RepoNotFound,
        ),
        (1, "Unknown JSON field: \"createdAt\"\nAvailable fields:", GhError::Incompatible),
        (
            1,
            "Post \"https://api.github.com/graphql\": dial tcp: connect: connection refused",
            GhError::Network,
        ),
        (1, "Get \"https://api.github.com/\": EOF", GhError::Network),
        (
            1,
            "error connecting to api.github.com\ncheck your internet connection",
            GhError::Network,
        ),
        (1, "HTTP 403: API rate limit exceeded for user", GhError::RateLimited),
        (
            1,
            "HTTP 429: You have exceeded a secondary rate limit",
            GhError::RateLimited,
        ),
        (1, "HTTP 502: Bad Gateway", GhError::ServerError),
        (1, "HTTP 403: Resource not accessible", GhError::Forbidden),
        (
            1,
            "GraphQL: Resource protected by organization SAML enforcement.",
            GhError::Forbidden,
        ),
        (
            1,
            "the 'example-org/app' repository has disabled issues",
            GhError::IssuesDisabled,
        ),
        (
            1,
            "the 'example-org/SAML' repository has disabled issues",
            GhError::IssuesDisabled,
        ),
        (1, "HTTP 429: Too Many Requests", GhError::Unknown),
        (1, "something else", GhError::Unknown),
        (2, "", GhError::Unknown),
    ];
    for (code, stderr, expected) in cases {
        let fx = Fixture::new("cat \"$0.stderr\" >&2; exit \"$(cat \"$0.code\")\"");
        std::fs::write(fx.at("bin/gh.stderr"), stderr).unwrap();
        std::fs::write(fx.at("bin/gh.code"), code.to_string()).unwrap();
        assert_eq!(fx.issues(0), Err(expected), "{code} {stderr}");
    }
    let killed = Fixture::new("kill -9 $$");
    assert_eq!(killed.issues(0), Err(GhError::Unknown));
    let flooding = Fixture::new("exec yes");
    assert_eq!(flooding.issues(0), Err(GhError::OutputTooLarge));
}

#[test]
fn a_configured_path_is_the_only_one_used() {
    let fx = Fixture::answering(&[("open-100", issues(1, 1))]);
    std::fs::write(fx.at("plain"), "").unwrap();
    let ask = |configured: &str, path: Option<OsString>| {
        let configured = (!configured.is_empty()).then(|| fx.at(configured));
        let configured = configured.map(|path| path.to_str().unwrap().to_string());
        let gh = Gh::new(configured, path, fx.at("folder"));
        gh.open_issues(REPO, 0, &ample()).map(numbers)
    };
    let elsewhere = || Some(OsString::from("/usr/bin:/bin"));

    assert_eq!(ask("bin/gh", elsewhere()), Ok(vec![1]));
    for unusable in ["missing", "plain", "folder"] {
        assert_eq!(ask(unusable, Some(fx.path())), Err(GhError::NotFound));
    }
    let nowhere = Some(fx.at("folder").into_os_string());
    assert_eq!(ask("", nowhere), Err(GhError::NotFound));
    for relative in [None, Some(OsString::from("bin:."))] {
        assert_eq!(ask("bin/gh", relative.clone()), Err(GhError::PathUnusable));
        assert_eq!(ask("", relative), Err(GhError::PathUnusable));
    }
}

struct FakeClock {
    start: Instant,
    elapsed: Cell<Duration>,
}

impl Clock for FakeClock {
    fn now(&self) -> u64 {
        0
    }

    fn instant(&self) -> Instant {
        self.start + self.elapsed.get()
    }
}

#[test]
fn a_call_ends_with_the_time_that_is_left() {
    let clock = FakeClock {
        start: Instant::now(),
        elapsed: Cell::default(),
    };
    let budget = Duration::from_secs(45);
    let deadline = Deadline::after(budget, &clock);
    clock.elapsed.set(budget - Duration::from_millis(200));
    let sleeping = Fixture::new("exec sleep 60");
    let found = sleeping.gh().open_issues(REPO, 0, &deadline);
    assert_eq!(found, Err(GhError::TimedOut));

    clock.elapsed.set(budget);
    let fx = Fixture::answering(&[("open-100", issues(1, 1))]);
    let found = fx.gh().open_issues(REPO, 0, &deadline);
    assert_eq!(found, Err(GhError::BudgetExhausted));
    assert!(!fx.at("bin/gh.args").exists());
}

const ENVIRONMENT_HOME: &str = "ATELIER_TEST_GH_HOME";

/// Body of the process that `gh_does_not_see_variables_that_change_its_answer`
/// starts.
#[test]
fn ask_gh_in_the_given_home() {
    let Some(home) = std::env::var_os(ENVIRONMENT_HOME).map(PathBuf::from) else {
        return;
    };
    let gh = Gh::new(None, std::env::var_os("PATH"), home.join("folder"));
    assert!(gh.open_issues(REPO, 0, &ample()).is_ok());
}

#[test]
fn gh_does_not_see_variables_that_change_its_answer() {
    let fx = Fixture::answering(&[("open-100", issues(1, 1))]);
    let mut path = OsString::from("relative:");
    path.push(fx.path());
    let removed = [
        "GH_HOST",
        "GH_REPO",
        "GH_DEBUG",
        "DEBUG",
        "GH_FORCE_TTY",
        "CLICOLOR_FORCE",
    ];
    let asked = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "ask_gh_in_the_given_home"])
        .env(ENVIRONMENT_HOME, fx.home.path())
        .env("PATH", path)
        .env("GH_CONFIG_DIR", "/kept")
        .envs(removed.map(|name| (name, "changed")))
        .env("NO_COLOR", "")
        .status();
    assert!(asked.unwrap().success());

    let seen = fx.read("bin/gh.env");
    let has = |line: &str| seen.lines().any(|seen| seen == line);
    for name in removed {
        let assigned = format!("{name}=");
        assert!(
            !seen.lines().any(|line| line.starts_with(&assigned)),
            "{name}"
        );
    }
    for line in [
        "GH_PROMPT_DISABLED=1",
        "GH_NO_UPDATE_NOTIFIER=1",
        "NO_COLOR=1",
        "GH_CONFIG_DIR=/kept",
        &format!("PATH={}", fx.path().to_str().unwrap()),
    ] {
        assert!(has(line), "{line}");
    }
    let folder = std::fs::canonicalize(fx.at("folder")).unwrap();
    assert_eq!(fx.read("bin/gh.pwd").trim_end(), folder.to_str().unwrap());
}

#[test]
fn every_failure_has_its_code_and_class() {
    let (fix, transient) = (Class::Fix, Class::Transient);
    for (error, code, class) in [
        (GhError::PathUnusable, "path_unusable", fix),
        (GhError::NotFound, "gh_not_found", fix),
        (GhError::TimedOut, "timeout", transient),
        (GhError::OutputTooLarge, "output_too_large", fix),
        (GhError::Auth, "auth", fix),
        (GhError::RepoNotFound, "repo_not_found", fix),
        (GhError::Incompatible, "gh_incompatible", fix),
        (GhError::Network, "network", transient),
        (GhError::RateLimited, "rate_limited", transient),
        (GhError::ServerError, "server_error", transient),
        (GhError::Forbidden, "forbidden", fix),
        (GhError::IssuesDisabled, "issues_disabled", fix),
        (GhError::UnexpectedFormat, "unexpected_format", fix),
        (GhError::Truncated, "truncated", fix),
        (GhError::BudgetExhausted, "budget_exhausted", transient),
        (GhError::Unknown, "unknown", fix),
    ] {
        let failure = Failure::from(error);
        assert_eq!((failure.code.as_str(), failure.class), (code, class));
    }
}
