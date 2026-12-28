mod fake_command;

use atelier::check::core::engine::{Class, Failure};
use atelier::shared::clock::{Clock, Deadline, SystemClock};
use atelier::shared::exec::OUTPUT_LIMIT;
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
const LIMITS: [usize; 4] = [1, 100, 1000, 1001];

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

    /// `issues` are in the order that `gh` lists them in, and are cut at the
    /// limit that it is asked for.
    fn listing(state: &str, issues: &[Value]) -> Self {
        let fx = Self::new(ANSWER);
        for limit in LIMITS {
            let page = json!(issues[..issues.len().min(limit)]);
            fx.write_page(state, limit, &page.to_string());
        }
        fx
    }

    /// Open issues in a form that may be wrong.
    fn saying(answer: &str) -> Self {
        let fx = Self::new(ANSWER);
        for limit in LIMITS {
            fx.write_page("open", limit, answer);
        }
        fx
    }

    fn write_page(&self, state: &str, limit: usize, content: &str) {
        let page = self.at(&format!("bin/{state}-{limit}.json"));
        std::fs::write(page, content).unwrap();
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
        "state": "OPEN",
    })
}

/// Issues numbered from `newest` down.
fn issues(newest: u64, count: u64) -> Vec<Value> {
    (0..count).map(|index| issue(newest - index)).collect()
}

fn numbers(issues: Vec<Issue>) -> Vec<u64> {
    issues.into_iter().map(|issue| issue.number).collect()
}

#[test]
fn open_issues_above_the_floor_come_newest_first() {
    let fx = Fixture::listing("open", &issues(12, 5));
    let found = fx.issues(10).unwrap();
    let first = Issue {
        number: 12,
        url: "https://github.com/example-org/app/issues/12".to_string(),
        title: "a title".to_string(),
        author: "octocat".to_string(),
        labels: vec!["bug".to_string()],
        created_at: 1_798_363_800,
        open: true,
    };
    assert_eq!(found[0], first);
    assert_eq!(numbers(found), [12, 11]);
    assert_eq!(
        fx.read("bin/gh.args"),
        "issue\nlist\n--repo=github.com/example-org/app\n--state=open\n--limit=1001\n\
         --json=number,url,title,author,labels,createdAt,state\n"
    );
}

/// An issue that moved here from another repo has a new number and its old
/// time, and `gh` lists by time.
fn with_moved(newest: u64, count: u64, moved: u64, place: usize) -> Vec<Value> {
    let mut listed = issues(newest, count);
    listed.insert(place, issue(moved));
    listed
}

#[test]
fn an_issue_that_moved_here_is_found_in_any_place() {
    for (count, place) in [(3, 1), (3, 3), (150, 100), (150, 150), (998, 998)] {
        let fx = Fixture::listing("open", &with_moved(2000, count, 2001, place));
        let found = fx.issues(1999).map(numbers);
        assert_eq!(found, Ok(vec![2001, 2000]), "{count} {place}");
    }
}

#[test]
fn a_repo_with_more_than_1000_open_issues_is_a_failure() {
    for (count, floor, expected) in [
        (1000, 0, Ok(1000)),
        (1000, 1500, Ok(500)),
        (1001, 0, Err(GhError::TooManyIssues)),
        (1001, 1500, Err(GhError::TooManyIssues)),
        (1500, 1999, Err(GhError::TooManyIssues)),
    ] {
        let fx = Fixture::listing("open", &issues(2000, count));
        let found = fx.issues(floor).map(|issues| issues.len());
        assert_eq!(found, expected, "{count} {floor}");
        assert!(fx.read("bin/gh.args").contains("\n--limit=1001\n"));
    }
    let moved_last = Fixture::listing("open", &with_moved(2000, 999, 2001, 999));
    assert_eq!(moved_last.issues(1500).map(|issues| issues.len()), Ok(501));
}

#[test]
fn the_newest_issues_have_closed_ones_and_start_with_the_largest_number() {
    let mut mixed = issues(7, 3);
    mixed[1]["state"] = "CLOSED".into();
    let fx = Fixture::listing("all", &mixed);
    let newest = fx.gh().newest_issues(REPO, &ample()).unwrap();
    let newest: Vec<_> = newest.iter().map(|it| (it.number, it.open)).collect();
    assert_eq!(newest, [(7, true), (6, false), (5, true)]);

    for (listed, latest, count) in [
        (issues(42, 1), Some(42), 1),
        (vec![], None, 0),
        (with_moved(42, 3, 43, 3), Some(43), 4),
        (with_moved(500, 300, 501, 300), Some(501), 301),
        (issues(5000, 1500), Some(5000), 1000),
    ] {
        let fx = Fixture::listing("all", &listed);
        let newest = numbers(fx.gh().newest_issues(REPO, &ample()).unwrap());
        assert_eq!((newest.first().copied(), newest.len()), (latest, count));
        assert!(fx.read("bin/gh.args").contains("\n--limit=1000\n"));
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
        let fx = Fixture::listing("open", &[found]);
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
        json!([issue(2), issue(2)]).to_string(),
        json!([issue(2), issue(1), issue(2)]).to_string(),
        json!(issues(2000, 1002)).to_string(),
        with("number", json!("42")),
        with("author", Value::Null),
        with("labels", json!([{}])),
        with("title", Value::Null),
        with("state", json!("MERGED")),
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
    for field in [
        "number",
        "url",
        "title",
        "author",
        "labels",
        "createdAt",
        "state",
    ] {
        let mut missing = issue(42);
        missing.as_object_mut().unwrap().remove(field);
        answers.push(json!([missing]).to_string());
    }
    for answer in answers {
        let fx = Fixture::saying(&answer);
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
        let fx = Fixture::listing("open", &[found]);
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
        (
            1,
            "GraphQL: API rate limit exceeded for user ID 1.",
            GhError::RateLimited,
        ),
        (
            1,
            "GraphQL: API rate limit already exceeded for user ID 1.",
            GhError::RateLimited,
        ),
        (
            1,
            "GraphQL: You have exceeded a secondary rate limit. Please wait a few minutes.",
            GhError::RateLimited,
        ),
        (
            1,
            "HTTP 403: You have exceeded a secondary rate limit (https://api.github.com/graphql)",
            GhError::RateLimited,
        ),
        (
            1,
            "HTTP 429: 429 Too Many Requests (https://api.github.com/graphql)",
            GhError::RateLimited,
        ),
        (1, "HTTP 429 (https://api.github.com/graphql)", GhError::RateLimited),
        (
            1,
            "HTTP 502: 502 Bad Gateway (https://api.github.com/graphql)",
            GhError::ServerError,
        ),
        (1, "HTTP 504 (https://api.github.com/graphql)", GhError::ServerError),
        (1, "unexpected EOF", GhError::Network),
        (
            1,
            "read tcp 192.0.2.1:50000->192.0.2.2:443: read: connection reset by peer",
            GhError::Network,
        ),
        (
            1,
            "stream error: stream ID 1; INTERNAL_ERROR; received from peer",
            GhError::Network,
        ),
        (
            1,
            "http2: server sent GOAWAY and closed the connection; LastStreamID=1",
            GhError::Network,
        ),
        (1, "http2: client connection lost", GhError::Network),
        (
            1,
            "GraphQL: Could not resolve to a Repository with the name 'example-org/HTTP5'.",
            GhError::RepoNotFound,
        ),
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
        (1, "something else", GhError::Unknown),
        (2, "", GhError::Unknown),
    ];
    for (code, stderr, expected) in cases {
        let fx = Fixture::new("cat \"$0.stderr\" >&2; exit \"$(cat \"$0.code\")\"");
        std::fs::write(fx.at("bin/gh.stderr"), stderr).unwrap();
        std::fs::write(fx.at("bin/gh.code"), code.to_string()).unwrap();
        assert_eq!(fx.issues(0), Err(expected), "{code} {stderr}");
    }
    for code in [126, 127] {
        let fx = Fixture::new(&format!("echo 'HTTP 401' >&2; exit {code}"));
        assert_eq!(fx.issues(0), Err(GhError::CannotRun(fx.at("bin/gh"))));
    }
    let killed = Fixture::new("kill -9 $$");
    assert_eq!(killed.issues(0), Err(GhError::Unknown));
    let flooding = Fixture::new("cat \"$0.bytes\"");
    let bytes = vec![b'x'; OUTPUT_LIMIT as usize + 1];
    std::fs::write(flooding.at("bin/gh.bytes"), bytes).unwrap();
    assert_eq!(flooding.issues(0), Err(GhError::OutputTooLarge));
}

#[test]
fn a_configured_path_is_the_only_one_used() {
    let fx = Fixture::listing("open", &issues(1, 1));
    std::fs::write(fx.at("plain"), "").unwrap();
    let ask = |configured: &str, path: Option<OsString>| {
        let configured = (!configured.is_empty()).then(|| fx.at(configured));
        let configured = configured.map(|path| path.to_str().unwrap().to_string());
        let gh = Gh::new(configured, path, fx.at("folder"));
        gh.open_issues(REPO, 0, &ample()).map(numbers)
    };
    let elsewhere = || Some(OsString::from("/usr/bin:/bin"));

    assert_eq!(ask("bin/gh", elsewhere()), Ok(vec![1]));
    assert_eq!(ask("missing", Some(fx.path())), Err(GhError::NotFound));
    for unusable in ["plain", "folder"] {
        let expected = GhError::CannotRun(fx.at(unusable));
        assert_eq!(ask(unusable, Some(fx.path())), Err(expected));
    }
    let nowhere = Some(fx.at("folder").into_os_string());
    assert_eq!(ask("", nowhere), Err(GhError::NotFound));
    for configured in ["bin/gh", ""] {
        let relative = Some(OsString::from("bin:."));
        assert_eq!(ask(configured, relative), Err(GhError::PathUnusable));
    }
    assert_eq!(ask("bin/gh", None), Ok(vec![1]));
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
    let started = Instant::now();
    let found = sleeping.gh().open_issues(REPO, 0, &deadline);
    assert_eq!(found, Err(GhError::TimedOut));
    let took = started.elapsed();
    assert!(took < Duration::from_secs(10), "{took:?}");

    clock.elapsed.set(budget);
    let fx = Fixture::listing("open", &issues(1, 1));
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
    let fx = Fixture::listing("open", &issues(1, 1));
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
        .env("GH_TELEMETRY", "log")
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
        "GH_TELEMETRY=false",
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
        (GhError::CannotRun("/bin/gh".into()), "gh_not_found", fix),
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
        (GhError::TooManyIssues, "too_many_issues", fix),
        (GhError::BudgetExhausted, "budget_exhausted", transient),
        (GhError::Unknown, "unknown", fix),
    ] {
        let failure = Failure::from(error);
        assert_eq!((failure.code.name(), failure.code.class()), (code, class));
    }
}

#[test]
fn the_login_is_one_word_or_a_failure() {
    let saying = |answer: &str| {
        let fx = Fixture::new(ANSWER);
        std::fs::write(fx.at("bin/-.json"), answer).unwrap();
        fx
    };
    let fx = saying("octo-cat\n");
    assert_eq!(fx.gh().login(&ample()), Ok("octo-cat".to_string()));
    assert_eq!(
        fx.read("bin/gh.args"),
        "api\n--hostname=github.com\n--jq=.login\nuser\n"
    );
    for answer in ["", "\n", "null value", "a\nb", "-x", "\u{1b}[2J"] {
        let found = saying(answer).gh().login(&ample());
        assert_eq!(found, Err(GhError::UnexpectedFormat), "{answer:?}");
    }
    let refused = Fixture::new("echo 'gh auth login' >&2; exit 4");
    assert_eq!(refused.gh().login(&ample()), Err(GhError::Auth));
    for code in [126, 127] {
        let broken = Fixture::new(&format!("exit {code}"));
        let found = broken.gh().login(&ample());
        assert!(matches!(found, Err(GhError::CannotRun(_))), "{found:?}");
    }
}
