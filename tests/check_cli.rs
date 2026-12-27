mod fake_command;

use fake_command::add_command;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::TempDir;

const APP: &str = "example-org/app";
const OTHER: &str = "example-org/other";
/// Far enough back that a clock never reads it as the future.
const PAST: u64 = 1_700_000_000;

/// Answers with the files that `Home::lists` and `Home::fails` write.
const GH: &str = r#"
for argument in "$@"; do
    case $argument in
        --repo=github.com/*) repo=${argument#--repo=github.com/} ;;
        --state=*) state=${argument#*=} ;;
    esac
done
echo "$repo $state" >> "$0.calls"
answers="$0.answers/$(echo "$repo" | tr / _)"
if [ -f "$answers.fails" ]; then
    cat "$answers.fails" >&2
    exit 1
fi
cat "$answers.$state"
"#;

struct Home(TempDir);

struct Outcome {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Home {
    fn new() -> Self {
        let home = Home(TempDir::new().unwrap());
        fs::create_dir_all(home.at("bin/gh.answers")).unwrap();
        add_command(&home.at("bin/gh"), GH);
        home
    }

    fn with_config(config: impl ToString) -> Self {
        let home = Self::new();
        home.configure(config);
        home
    }

    /// `repos` have a baseline at issue 10.
    fn watching(repos: &[&str]) -> Self {
        let home = Self::with_config(json!({"schema": 1, "repos": repos}));
        for repo in repos {
            home.lists(repo, "all", &[issue(repo, 10)]);
            home.lists(repo, "open", &[issue(repo, 10)]);
        }
        assert_eq!(home.code(&["baseline", "intake"]), 0);
        home
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn configure(&self, config: impl ToString) {
        fs::create_dir_all(self.at(".atelier")).unwrap();
        fs::write(self.at(".atelier/config.json"), config.to_string()).unwrap();
    }

    fn answer(&self, repo: &str, kind: &str) -> PathBuf {
        let repo = repo.to_lowercase().replace('/', "_");
        self.at(&format!("bin/gh.answers/{repo}.{kind}"))
    }

    fn lists(&self, repo: &str, state: &str, issues: &[Value]) {
        fs::write(self.answer(repo, state), json!(issues).to_string()).unwrap();
    }

    fn fails(&self, repo: &str, message: &str) {
        fs::write(self.answer(repo, "fails"), message).unwrap();
    }

    fn recovers(&self, repo: &str) {
        fs::remove_file(self.answer(repo, "fails")).unwrap();
    }

    fn calls(&self) -> Vec<String> {
        let calls = fs::read_to_string(self.at("bin/gh.calls")).unwrap_or_default();
        calls.lines().map(str::to_string).collect()
    }

    fn ledger_path(&self) -> PathBuf {
        self.at(".atelier/state/intake.json")
    }

    fn write_ledger(&self, content: impl ToString) {
        fs::create_dir_all(self.at(".atelier/state")).unwrap();
        fs::write(self.ledger_path(), content.to_string()).unwrap();
    }

    fn ledger(&self) -> Value {
        serde_json::from_slice(&fs::read(self.ledger_path()).unwrap()).unwrap()
    }

    fn scope(&self, repo: &str) -> Value {
        self.ledger()["scopes"]["new.issue"][repo].clone()
    }

    fn urls(&self, repo: &str) -> Vec<String> {
        let scope = self.scope(repo);
        let items = scope["items"].as_object().unwrap().values();
        let mut urls: Vec<_> = items
            .map(|item| item["facts"]["url"].as_str().unwrap().to_string())
            .collect();
        urls.sort();
        urls
    }

    /// Every file and folder with what a write would change.
    fn snapshot(&self) -> BTreeMap<PathBuf, (u64, u32, i64, i64, Vec<u8>)> {
        fn walk(path: &Path, seen: &mut BTreeMap<PathBuf, (u64, u32, i64, i64, Vec<u8>)>) {
            let data = fs::symlink_metadata(path).unwrap();
            let content = if data.is_file() {
                fs::read(path).unwrap()
            } else {
                Vec::new()
            };
            let (time, nanos) = if data.is_file() {
                (data.mtime(), data.mtime_nsec())
            } else {
                (0, 0)
            };
            seen.insert(
                path.to_path_buf(),
                (data.ino(), data.mode(), time, nanos, content),
            );
            if data.is_dir() {
                for entry in fs::read_dir(path).unwrap() {
                    walk(&entry.unwrap().path(), seen);
                }
            }
        }
        let mut seen = BTreeMap::new();
        walk(&self.at(".atelier"), &mut seen);
        seen
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_atelier"));
        command.arg("check").args(args);
        command.env("HOME", self.0.path());
        command.env(
            "PATH",
            format!("{}:/usr/bin:/bin", self.at("bin").display()),
        );
        command.current_dir(self.0.path());
        command
    }

    fn run(&self, args: &[&str]) -> Outcome {
        let output = self.command(args).output().unwrap();
        Outcome {
            code: output.status.code().unwrap(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }

    fn code(&self, args: &[&str]) -> i32 {
        self.run(args).code
    }

    /// The exit code when nobody reads stdout.
    fn code_unread(&self, args: &[&str]) -> i32 {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let mut command = self.command(args);
        command.stdout(writer).stderr(Stdio::null());
        command.status().unwrap().code().unwrap()
    }
}

fn url(repo: &str, number: u64) -> String {
    format!("https://github.com/{repo}/issues/{number}")
}

fn issue(repo: &str, number: u64) -> Value {
    json!({
        "number": number,
        "url": url(repo, number),
        "title": "TITLE \u{1b}[2J\u{202e}",
        "author": {"login": "Octocat"},
        "labels": [{"name": "LABEL \u{1b}"}],
        "createdAt": "2026-12-27T09:30:00Z",
        "state": "OPEN",
    })
}

#[test]
fn a_new_issue_waits_with_its_verified_facts_apart_from_the_text_of_others() {
    let home = Home::watching(&[APP]);
    home.lists(APP, "open", &[issue(APP, 11), issue(APP, 10)]);

    let run = home.run(&["run", "intake"]);
    assert_eq!((run.code, run.stderr.as_str()), (0, ""));
    assert_eq!(run.stdout, "새 건 1, 대기 1, 실패 0\n");

    let items = home.scope(APP)["items"].as_object().unwrap().clone();
    assert_eq!(items.len(), 1);
    let (key, item) = items.iter().next().unwrap();
    assert_eq!(key, "12bf99253b31991cadb65955");
    assert_eq!(item["state"], "pending");
    assert_eq!(
        item["facts"],
        json!({"url": url(APP, 11), "author_is_owner": null, "created_at": 1_798_363_800})
    );
    assert_eq!(
        item["untrusted"],
        json!({"title": "TITLE \u{1b}[2J\u{202e}", "author": "Octocat", "labels": ["LABEL \u{1b}"]})
    );
}

#[test]
fn the_owner_is_known_only_when_the_settings_name_one() {
    for (account, expected) in [("octocat", true), ("someone-else", false)] {
        let home = Home::watching(&[APP]);
        home.configure(json!({"schema": 1, "repos": [APP], "account": account}));
        home.lists(APP, "open", &[issue(APP, 11)]);
        assert_eq!(home.code(&["run", "intake"]), 0);
        let items = home.scope(APP)["items"].clone();
        let item = items.as_object().unwrap().values().next().unwrap();
        assert_eq!(item["facts"]["author_is_owner"], expected, "{account}");
    }
}

#[test]
fn nothing_new_is_no_change() {
    let home = Home::watching(&[APP]);
    let run = home.run(&["run", "intake"]);
    assert_eq!((run.code, run.stderr.as_str()), (1, ""));
    assert_eq!(run.stdout, "새 건 0, 대기 0, 실패 0\n");
}

#[test]
fn a_run_before_the_baseline_fails_without_offering_old_issues() {
    let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
    home.lists(APP, "open", &[issue(APP, 10)]);
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 5);
    assert!(run.stderr.contains("baseline_required"), "{}", run.stderr);
    assert!(run.stderr.contains("`atelier check baseline intake`"));
    assert_eq!(home.scope(APP)["items"], json!({}));
    assert_eq!(home.calls(), [""; 0]);
}

#[test]
fn a_second_baseline_keeps_an_issue_opened_since_the_first() {
    let home = Home::with_config(json!({"schema": 1, "repos": ["Example-Org/App"]}));
    home.lists(APP, "all", &[issue(APP, 10)]);
    let first = home.run(&["baseline", "intake"]);
    assert_eq!(first.code, 0);
    assert_eq!(
        first.stdout,
        "new.issue Example-Org/App: 지금 있는 것을 확인한 것으로 표시했습니다 (기준 번호 10, 열린 이슈 1건)\n"
    );

    home.lists(APP, "all", &[issue(APP, 11), issue(APP, 10)]);
    home.lists(APP, "open", &[issue(APP, 11), issue(APP, 10)]);
    let second = home.run(&["baseline", "intake"]);
    assert_eq!((second.code, second.stderr.as_str()), (0, ""));
    assert_eq!(
        second.stdout,
        "new.issue Example-Org/App: 이미 표시되어 있습니다 (기준 번호 10)\n"
    );
    assert_eq!(home.code(&["run", "intake"]), 0);
    assert_eq!(home.urls(APP), [url(APP, 11)]);
}

#[test]
fn a_baseline_tells_how_many_open_issues_it_marked() {
    let closed = |number| {
        let mut issue = issue(APP, number);
        issue["state"] = "CLOSED".into();
        issue
    };
    let mixed = |count| -> Vec<_> {
        let numbers = (1..=count).rev();
        numbers
            .map(|n| {
                if n % 10 == 0 {
                    issue(APP, n)
                } else {
                    closed(n)
                }
            })
            .collect()
    };
    for (listed, told) in [
        (mixed(0), "(기준 번호 0, 열린 이슈 0건)"),
        (mixed(9), "(기준 번호 9, 열린 이슈 0건)"),
        (mixed(999), "(기준 번호 999, 열린 이슈 99건)"),
        (mixed(1000), "(기준 번호 1000, 열린 이슈 100건)"),
        (
            mixed(1001),
            "(기준 번호 1001, 최근 1,001건 가운데 열린 이슈 100건)",
        ),
    ] {
        let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
        home.lists(APP, "all", &listed);
        let baseline = home.run(&["baseline", "intake"]);
        assert_eq!(baseline.code, 0);
        assert!(baseline.stdout.contains(told), "{}", baseline.stdout);
        assert_eq!(home.calls().len(), 1);
    }
}

#[test]
fn a_baseline_warns_of_too_many_open_issues_only_when_it_is_sure() {
    let open = |count| -> Vec<_> { (1..=count).rev().map(|n| issue(APP, n)).collect() };
    let mut one_closed = open(1001);
    one_closed[500]["state"] = "CLOSED".into();
    for (listed, sure) in [(open(1000), false), (one_closed, false), (open(1001), true)] {
        let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
        home.lists(APP, "all", &listed);
        let baseline = home.run(&["baseline", "intake"]);
        assert_eq!(baseline.code, 0);
        assert!(baseline.stdout.contains("표시했습니다"));
        let warning =
            "경고: new.issue example-org/app: 다음 `run`부터 실패합니다 (too_many_issues): ";
        let warned = baseline
            .stderr
            .lines()
            .find(|line| line.starts_with(warning));
        assert_eq!(warned.is_some(), sure, "{}", baseline.stderr);
        assert!(warned.is_none_or(|line| line.contains("| grep -vixF 'example-org/app')`")));
        assert_eq!(home.calls().len(), 1);
        assert_ne!(home.scope(APP)["baseline"], Value::Null);
    }
}

#[test]
fn work_forgotten_with_its_repo_is_told_once() {
    for command in ["run", "baseline"] {
        let home = Home::watching(&["Example-Org/App", OTHER]);
        home.lists(APP, "open", &[issue(APP, 12), issue(APP, 11)]);
        assert_eq!(home.code(&["run", "intake"]), 0);
        let mut ledger = home.ledger();
        let items = ledger["scopes"]["new.issue"][APP]["items"].as_object_mut();
        let taken = items.unwrap().values_mut().next().unwrap();
        taken["state"] = "claimed".into();
        taken["claimed"] = PAST.into();
        home.write_ledger(&ledger);
        home.configure(json!({"schema": 1, "repos": [OTHER]}));

        let quiet = home.run(&["preview", "intake"]);
        assert_eq!((quiet.code, quiet.stderr.as_str()), (1, ""));
        let told = home.run(&[command, "intake"]);
        assert_eq!(told.code, if command == "run" { 1 } else { 0 });
        let line = "new.issue example-org/app (대기 1건, 받아 간 뒤 완료하지 않은 건 1건)";
        assert!(told.stderr.contains(line), "{}", told.stderr);
        assert!(!told.stderr.contains("TITLE"));
        assert_eq!(home.run(&[command, "intake"]).stderr, "");
    }
}

#[test]
fn a_repo_forgotten_without_waiting_work_is_not_told() {
    let home = Home::watching(&[APP, OTHER]);
    home.configure(json!({"schema": 1, "repos": [OTHER]}));
    assert_eq!(home.run(&["run", "intake"]).stderr, "");
}

#[test]
fn a_repo_without_issues_starts_at_0() {
    let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
    home.lists(APP, "all", &[]);
    assert_eq!(home.code(&["baseline", "intake"]), 0);
    home.lists(APP, "open", &[issue(APP, 1)]);
    assert_eq!(home.code(&["run", "intake"]), 0);
    assert_eq!(home.urls(APP), [url(APP, 1)]);
}

#[test]
fn a_repo_added_later_fails_alone_until_its_baseline() {
    let home = Home::watching(&[APP]);
    home.configure(json!({"schema": 1, "repos": [APP, OTHER]}));
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 5);
    assert_eq!(run.stdout, "새 건 0, 대기 0, 실패 1\n");
    assert_eq!(home.scope(APP)["fail"], Value::Null);
    assert_eq!(home.scope(OTHER)["fail"]["code"], "baseline_required");

    home.lists(OTHER, "all", &[issue(OTHER, 3)]);
    assert_eq!(home.code(&["baseline", "intake"]), 0);
    home.lists(OTHER, "open", &[issue(OTHER, 3)]);
    assert_eq!(home.code(&["run", "intake"]), 1);
}

#[test]
fn a_baseline_that_fails_for_one_repo_marks_the_others() {
    let home = Home::with_config(json!({"schema": 1, "repos": [APP, OTHER]}));
    home.fails(APP, "HTTP 401: Bad credentials");
    home.lists(OTHER, "all", &[issue(OTHER, 3)]);
    let baseline = home.run(&["baseline", "intake"]);
    assert_eq!(baseline.code, 5);
    assert!(baseline.stderr.contains("new.issue example-org/app (auth)"));
    assert!(baseline.stderr.contains("`gh auth login`"));
    assert!(baseline.stdout.starts_with("new.issue example-org/other: "));
    assert_eq!(home.scope(OTHER)["memo"], json!({"floor": "3"}));
    assert_eq!(home.scope(APP)["baseline"], Value::Null);

    home.recovers(APP);
    home.lists(APP, "all", &[issue(APP, 10)]);
    assert_eq!(home.code(&["baseline", "intake"]), 0);
    assert_eq!(home.scope(APP)["memo"], json!({"floor": "10"}));
}

#[test]
fn a_failing_repo_does_not_hide_a_new_issue_in_another() {
    let home = Home::watching(&[APP, OTHER]);
    home.fails(OTHER, "HTTP 502: Bad Gateway");
    home.lists(APP, "open", &[issue(APP, 11)]);
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 0);
    assert_eq!(run.stdout, "새 건 1, 대기 1, 실패 1\n");
    assert!(run
        .stderr
        .contains("new.issue example-org/other (server_error)"));
    assert_eq!(home.scope(OTHER)["fail"]["code"], "server_error");
}

#[test]
fn a_failing_repo_without_waiting_items_is_a_failure_and_with_them_keeps_them() {
    let home = Home::watching(&[APP, OTHER]);
    home.fails(OTHER, "HTTP 502: Bad Gateway");
    assert_eq!(home.code(&["run", "intake"]), 5);

    home.recovers(OTHER);
    home.lists(OTHER, "open", &[issue(OTHER, 11)]);
    assert_eq!(home.code(&["run", "intake"]), 0);
    home.fails(OTHER, "HTTP 502: Bad Gateway");
    assert_eq!(home.code(&["run", "intake"]), 0);
    assert_eq!(home.urls(OTHER), [url(OTHER, 11)]);
}

#[test]
fn a_list_that_is_too_long_or_misses_a_field_is_a_failure() {
    let mut incomplete = issue(APP, 11);
    incomplete.as_object_mut().unwrap().remove("author");
    let many: Vec<_> = (0..1001).map(|index| issue(APP, 2000 - index)).collect();
    for (listed, code) in [
        (vec![incomplete], "unexpected_format"),
        (many, "too_many_issues"),
    ] {
        let home = Home::watching(&[APP]);
        home.lists(APP, "open", &listed);
        let run = home.run(&["run", "intake"]);
        assert_eq!(run.code, 5, "{code}");
        assert!(run.stderr.contains(code), "{}", run.stderr);
        assert_eq!(home.scope(APP)["items"], json!({}));
    }
}

#[test]
fn a_repo_with_1000_open_issues_can_be_watched() {
    let listed: Vec<_> = (0..1000).map(|index| issue(APP, 5000 - index)).collect();
    let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
    home.lists(APP, "all", &listed);
    home.lists(APP, "open", &listed);
    assert_eq!(home.code(&["baseline", "intake"]), 0);
    assert_eq!(home.code(&["run", "intake"]), 1);
}

#[test]
fn a_repo_with_more_than_1000_open_issues_fails_alone_and_can_be_left_out() {
    let many = |repo| (0..1001).map(|index| issue(repo, 5000 - index)).collect();
    let home = Home::watching(&["Example-Org/Big", APP, "example-org/big-too"]);
    home.lists("example-org/big", "open", &[issue("example-org/big", 11)]);
    assert_eq!(home.code(&["run", "intake"]), 0);
    let before = home.scope("example-org/big");
    for repo in ["example-org/big", "example-org/big-too"] {
        let many: Vec<_> = many(repo);
        home.lists(repo, "open", &many);
    }
    home.lists(APP, "open", &[issue(APP, 11)]);

    let run = home.run(&["run", "intake"]);
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (0, "새 건 1, 대기 2, 실패 2\n")
    );
    assert_eq!(home.urls(APP), [url(APP, 11)]);
    let after = home.scope("example-org/big");
    for name in ["items", "memo", "baseline"] {
        assert_eq!(after[name], before[name], "{name}");
    }
    assert_eq!(
        (&after["fail"]["code"], &after["fail"]["class"]),
        (&json!("too_many_issues"), &json!("fix"))
    );

    let told = run
        .stderr
        .lines()
        .filter(|line| line.contains("too_many_issues"));
    let told: Vec<_> = told.collect();
    assert_eq!(told.len(), 2, "{}", run.stderr);
    let atelier = Path::new(env!("CARGO_BIN_EXE_atelier")).parent().unwrap();
    let path = format!("{}:/usr/bin:/bin", atelier.display());
    let follow = |line: &str, advice: usize| {
        let command = line.split('`').nth(2 * advice + 1).unwrap();
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", command]).env("HOME", home.at(""));
        let ran = shell.env("PATH", &path).output().unwrap();
        assert!(ran.status.success(), "{command}");
    };
    for (line, repo) in told.iter().zip(["Example-Org/Big", "example-org/big-too"]) {
        assert!(line.contains(repo) && line.contains("1,000건"), "{line}");
        assert!(line.contains("1.0에서는 지원하지 않습니다"), "{line}");
        follow(line, 0);
    }
    let repos = || {
        let config = fs::read(home.at(".atelier/config.json")).unwrap();
        serde_json::from_slice::<Value>(&config).unwrap()["repos"].take()
    };
    assert_eq!(repos(), json!([APP]));
    follow(told[0], 1);
    assert_eq!(repos(), Value::Null);
}

#[test]
fn a_renamed_repo_is_named_as_a_possible_cause() {
    let home = Home::watching(&[APP]);
    home.lists(APP, "open", &[issue("example-org/renamed", 11)]);
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 5);
    assert!(run.stderr.contains("(unexpected_format)"));
    assert!(run.stderr.contains("저장소 이름이 바뀌었는지 확인"));
}

#[test]
fn runs_without_a_handout_keep_one_item() {
    let home = Home::watching(&[APP]);
    home.lists(APP, "open", &[issue(APP, 11)]);
    assert_eq!(home.code(&["run", "intake"]), 0);
    home.configure(json!({"schema": 1, "repos": ["EXAMPLE-org/APP"]}));
    home.lists(APP, "open", &[issue("Example-Org/App", 11)]);
    let again = home.run(&["run", "intake"]);
    assert_eq!(
        (again.code, again.stdout.as_str()),
        (0, "새 건 0, 대기 1, 실패 0\n")
    );
    assert_eq!(home.urls(APP).len(), 1);
}

#[test]
fn settings_that_do_not_say_what_to_check_leave_the_ledger_alone() {
    let checks = |checks: Value| json!({"schema": 1, "repos": [APP], "jobs": {"intake": checks}});
    let configs = [
        "{".to_string(),
        String::new(),
        json!({"schema": 2, "repos": [APP]}).to_string(),
        json!({"schema": 1, "repos": "text"}).to_string(),
        json!({"schema": 1}).to_string(),
        json!({"schema": 1, "repos": []}).to_string(),
        checks(json!({"checks": []})).to_string(),
        checks(json!({"checks": ["new.discord"]})).to_string(),
        checks(json!({"checks": ["new", "health"]})).to_string(),
    ];
    let home = Home::watching(&[APP]);
    let before = fs::read(home.ledger_path()).unwrap();
    let calls = home.calls();
    for config in configs {
        home.configure(&config);
        for command in ["run", "baseline", "preview"] {
            let ended = home.run(&[command, "intake"]);
            assert_eq!(ended.code, 3, "{command} {config}");
            assert!(ended.stderr.contains("오류: "), "{command} {config}");
        }
    }
    fs::remove_file(home.at(".atelier/config.json")).unwrap();
    assert_eq!(home.code(&["run", "intake"]), 3);
    home.configure(json!({"schema": 1, "repos": [APP]}));
    assert_eq!(home.code(&["run", "nope"]), 3);
    assert_eq!(fs::read(home.ledger_path()).unwrap(), before);
    assert_eq!(home.calls(), calls);

    let empty = Home::new();
    for command in ["run", "baseline", "preview"] {
        assert_eq!(empty.code(&[command, "intake"]), 3);
    }
    assert!(!empty.at(".atelier").exists());
}

#[test]
fn two_jobs_with_the_same_check_are_a_settings_error() {
    let home = Home::with_config(json!({"schema": 1, "repos": [APP],
        "jobs": {"health": {"checks": ["new"]}}}));
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 3);
    assert!(run.stderr.contains("new.issue (example-org/app)"));
}

#[test]
fn a_ledger_that_cannot_be_read_is_not_repaired() {
    for content in ["", "{", r#"{"schema": 2}"#, r#"{"schema": 1, "scopes": 3}"#] {
        let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
        home.write_ledger(content);
        for command in ["run", "baseline", "preview"] {
            let ended = home.run(&[command, "intake"]);
            assert_eq!(ended.code, 4, "{command} {content}");
            assert!(ended.stderr.contains("state/intake.json"));
        }
        assert_eq!(fs::read_to_string(home.ledger_path()).unwrap(), content);
        assert_eq!(home.calls(), [""; 0]);
    }
}

#[test]
fn a_ledger_in_another_form_is_told_with_the_record_that_is_wrong() {
    let item = |state: Value| {
        json!({"state": state, "first": PAST, "seen": PAST, "tries": 0,
               "facts": {}, "untrusted": {}})
    };
    let items = |bad: Value| json!({APP: {"items": {"good": item(json!("pending")), "k\u{1b}[2J\u{202e}": bad}}});
    let one = "new.issue: `example-org/app`: ";
    let key = r"new.issue: `example-org/app`: `k\u{1b}[2J\u{202e}`: ";
    let cases = [
        (items(item(json!("claimed"))), key),
        (items(item(json!("gone\u{1b}"))), key),
        (items(json!({})), key),
        (json!({APP: {"fail": {"code": "auth"}}}), one),
        (json!({APP: {"gen": "x"}}), one),
        (
            json!({APP: {}, "Example-Org/App": {}}),
            "new.issue: `example-org/app`",
        ),
        (json!(3), "new.issue: "),
    ];
    for (units, record) in cases {
        let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
        home.write_ledger(json!({"schema": 1, "scopes": {"new.issue": units}}));
        let told = home.run(&["run", "intake"]).stderr;
        assert!(told.contains(&format!("({record}")), "{told}");
        assert!(
            !told.contains("line ") && !told.contains("column "),
            "{told}"
        );
        assert_eq!(told.matches(char::is_control).count(), 1, "{told}");
        assert!(!told.contains('\u{202e}'), "{told}");
    }
}

#[test]
fn a_ledger_that_cannot_be_written_is_not_no_change() {
    let home = Home::watching(&[APP]);
    fs::remove_file(home.at(".atelier/state/intake.json.atelier.lock")).unwrap();
    fs::create_dir(home.at(".atelier/state/intake.json.atelier.lock")).unwrap();
    assert_eq!(home.code(&["run", "intake"]), 4);
    assert_eq!(home.code(&["baseline", "intake"]), 4);
}

#[test]
fn what_a_newer_version_wrote_is_skipped_and_kept() {
    let home = Home::watching(&[APP]);
    let config = json!({"schema": 1, "repos": [APP], "x_future": {"a": 1},
        "jobs": {"intake": {"checks": ["new", "new.discord"], "x_future": 2}}});
    home.configure(&config);
    let mut ledger = home.ledger();
    ledger["x_future"] = json!([1]);
    ledger["scopes"]["new.discord"] = json!({"channel": {"cursor": "7"}});
    ledger["scopes"]["new.issue"][APP]["cursor"] = json!("7");
    home.write_ledger(&ledger);

    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 1);
    for name in ["x_future", "new.discord"] {
        let warned = |line: &str| line.starts_with("경고: ") && line.contains(name);
        assert!(run.stderr.lines().any(warned), "{}", run.stderr);
    }
    home.lists(APP, "open", &[issue(APP, 11)]);
    assert_eq!(home.code(&["run", "intake"]), 0);
    assert_eq!(home.code(&["baseline", "intake"]), 0);
    let after = home.ledger();
    assert_eq!(after["x_future"], ledger["x_future"]);
    assert_eq!(
        after["scopes"]["new.discord"],
        ledger["scopes"]["new.discord"]
    );
    assert_eq!(home.scope(APP)["cursor"], "7");
    let kept = fs::read_to_string(home.at(".atelier/config.json")).unwrap();
    assert_eq!(kept, config.to_string());
}

#[test]
fn a_new_ledger_is_announced_and_a_baseline_says_what_that_can_hide() {
    let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
    home.lists(APP, "all", &[issue(APP, 10)]);
    let announced = format!(
        "새 처리 기록을 만들었습니다: {}\n",
        home.ledger_path().display()
    );
    let hidden = "아직 처리하지 않은 이슈도 확인한 것으로 표시됐습니다";
    let baseline = home.run(&["baseline", "intake"]);
    assert!(
        baseline.stderr.starts_with(&announced),
        "{}",
        baseline.stderr
    );
    assert!(baseline.stderr.contains(hidden));
    assert_eq!(home.run(&["baseline", "intake"]).stderr, "");

    fs::remove_file(home.ledger_path()).unwrap();
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 5);
    assert!(run.stderr.starts_with(&announced));
    assert!(!run.stderr.contains(hidden));
}

#[test]
fn a_preview_tells_what_a_run_would_find_and_changes_nothing() {
    let home = Home::watching(&[APP, OTHER]);
    let done = |repo: &str, number: u64| {
        json!({"state": "done", "done": PAST, "first": PAST, "seen": PAST, "tries": 1,
               "facts": {"url": url(repo, number)}, "untrusted": {}})
    };
    let step = |name: &str, code: i32, stdout: &str| {
        let before = home.snapshot();
        let preview = home.run(&["preview", "intake"]);
        assert_eq!(preview.code, code, "{name}: {}", preview.stderr);
        assert_eq!(preview.stdout, stdout, "{name}");
        assert!(home.snapshot() == before, "{name}");
        assert_eq!(home.code(&["run", "intake"]), code, "{name}");
    };

    step(
        "nothing",
        1,
        "new.issue example-org/app: 대기 0건\nnew.issue example-org/other: 대기 0건\n",
    );
    home.lists(APP, "open", &[issue(APP, 12), issue(APP, 11)]);
    home.fails(OTHER, "HTTP 401: Bad credentials");
    step(
        "new issues and a failure",
        0,
        "new.issue example-org/app: 대기 2건\n  \
         https://github.com/example-org/app/issues/11\n  \
         https://github.com/example-org/app/issues/12\n\
         new.issue example-org/other: 대기 0건, 실패 auth\n",
    );
    let mut ledger = home.ledger();
    let items = ledger["scopes"]["new.issue"][APP]["items"]
        .as_object_mut()
        .unwrap();
    for item in items.values_mut() {
        *item = done(APP, 11);
    }
    home.write_ledger(&ledger);
    step(
        "only a failure",
        5,
        "new.issue example-org/app: 대기 0건\nnew.issue example-org/other: 대기 0건, 실패 auth\n",
    );
}

#[test]
fn a_preview_on_a_new_computer_creates_nothing() {
    let home = Home::with_config(json!({"schema": 1, "repos": [APP]}));
    let before = home.snapshot();
    let preview = home.run(&["preview", "intake"]);
    assert_eq!(preview.code, 5);
    assert!(preview.stdout.contains("baseline_required"));
    assert!(home.snapshot() == before);
}

#[test]
fn no_command_shows_the_text_of_others_or_raw_control_characters() {
    let home = Home::watching(&[APP]);
    home.lists(APP, "open", &[issue(APP, 11)]);
    let mut shown = String::new();
    for command in ["preview", "run", "baseline"] {
        let ended = home.run(&[command, "intake"]);
        shown += &(ended.stdout + &ended.stderr);
    }
    home.fails(APP, "TITLE \u{1b}[2J");
    let mut ledger = home.ledger();
    let items = ledger["scopes"]["new.issue"][APP]["items"]
        .as_object_mut()
        .unwrap();
    for item in items.values_mut() {
        item["facts"]["url"] = json!("https://github.com/\u{1b}[2J");
    }
    home.write_ledger(&ledger);
    let failing = home.run(&["preview", "intake"]);
    assert!(failing.stdout.contains(r"https://github.com/\u{1b}[2J"));
    shown += &(failing.stdout + &failing.stderr);
    let run = home.run(&["run", "intake"]);
    shown += &(run.stdout + &run.stderr);

    for text in ["TITLE", "LABEL", "Octocat", "\u{1b}", "\u{202e}"] {
        assert!(!shown.contains(text), "{text:?} in {shown}");
    }
}

#[test]
fn only_a_run_may_lose_its_output() {
    let home = Home::watching(&[APP]);
    assert_eq!(home.code_unread(&["run", "intake"]), 1);
    assert_eq!(home.code_unread(&["preview", "intake"]), 5);
    assert_eq!(home.code_unread(&["baseline", "intake"]), 5);
    assert_eq!(home.code_unread(&["--help"]), 5);
    home.lists(APP, "open", &[issue(APP, 11)]);
    assert_eq!(home.code_unread(&["preview", "intake"]), 5);
    assert_eq!(home.code_unread(&["run", "intake"]), 0);
    home.write_ledger("{");
    assert_eq!(home.code_unread(&["run", "intake"]), 4);
    assert_eq!(home.code_unread(&["preview", "intake"]), 4);
    assert_eq!(home.code_unread(&["nope"]), 2);
}

#[test]
fn only_a_complete_command_runs() {
    let home = Home::watching(&[APP]);
    for args in [
        &[][..],
        &["nope"],
        &["run"],
        &["run", "intake", "more"],
        &["run", "--now", "1", "intake"],
        &["preview"],
        &["baseline"],
    ] {
        let ended = home.run(args);
        assert_eq!((ended.code, ended.stdout.as_str()), (2, ""), "{args:?}");
        assert!(!ended.stderr.is_empty());
    }
    let help = home.run(&["--help"]);
    assert_eq!((help.code, help.stderr.as_str()), (0, ""));
    for command in ["run", "baseline", "preview"] {
        assert!(help.stdout.contains(command));
    }
    assert!(help.stdout.contains("more than 1000 open issues"));
    assert!(help.stdout.contains("Removing a repo from the settings"));
    assert_eq!(home.code(&["run", "--help"]), 0);
}

#[test]
fn a_configured_gh_is_the_only_one_asked() {
    let home = Home::watching(&[APP]);
    let gh = home.at("elsewhere/gh");
    home.configure(json!({"schema": 1, "repos": [APP], "paths": {"gh": gh}}));
    let run = home.run(&["run", "intake"]);
    assert_eq!(run.code, 5);
    assert!(run.stderr.contains("(gh_not_found)"));
    assert!(run.stderr.contains("paths.gh"));
}
