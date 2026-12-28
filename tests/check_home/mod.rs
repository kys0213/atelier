//! A home folder with a fake `gh`, for tests of the `check` commands.
//! `#![allow(dead_code)]` because each test binary uses only a subset.
#![allow(dead_code)]

use crate::fake_command::add_command;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::TempDir;

pub const APP: &str = "example-org/app";
pub const OTHER: &str = "example-org/other";
/// Far enough back that a clock never reads it as the future.
pub const PAST: u64 = 1_700_000_000;

/// Answers with the files that `Home::lists` and `Home::fails` write.
pub const GH: &str = r#"
if [ "$1" = api ]; then
    cat "$0.answers/login" && exit 0
    echo "To get started with GitHub CLI, run: gh auth login" >&2
    exit 4
fi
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

pub struct Home(TempDir);

pub struct Outcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Home {
    pub fn new() -> Self {
        let home = Home(TempDir::new().unwrap());
        fs::create_dir_all(home.at("bin/gh.answers")).unwrap();
        add_command(&home.at("bin/gh"), GH);
        home
    }

    pub fn with_config(config: impl ToString) -> Self {
        let home = Self::new();
        home.configure(config);
        home
    }

    /// `repos` have a baseline at issue 10.
    pub fn watching(repos: &[&str]) -> Self {
        let home = Self::with_config(json!({"schema": 1, "repos": repos}));
        for repo in repos {
            home.lists(repo, "all", &[issue(repo, 10)]);
            home.lists(repo, "open", &[issue(repo, 10)]);
        }
        assert_eq!(home.code(&["baseline", "intake"]), 0);
        home
    }

    pub fn at(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    pub fn configure(&self, config: impl ToString) {
        fs::create_dir_all(self.at(".atelier")).unwrap();
        fs::write(self.at(".atelier/config.json"), config.to_string()).unwrap();
    }

    pub fn answer(&self, repo: &str, kind: &str) -> PathBuf {
        let repo = repo.to_lowercase().replace('/', "_");
        self.at(&format!("bin/gh.answers/{repo}.{kind}"))
    }

    pub fn lists(&self, repo: &str, state: &str, issues: &[Value]) {
        fs::write(self.answer(repo, state), json!(issues).to_string()).unwrap();
    }

    pub fn fails(&self, repo: &str, message: &str) {
        fs::write(self.answer(repo, "fails"), message).unwrap();
    }

    pub fn recovers(&self, repo: &str) {
        fs::remove_file(self.answer(repo, "fails")).unwrap();
    }

    pub fn calls(&self) -> Vec<String> {
        let calls = fs::read_to_string(self.at("bin/gh.calls")).unwrap_or_default();
        calls.lines().map(str::to_string).collect()
    }

    pub fn ledger_path(&self) -> PathBuf {
        self.at(".atelier/state/intake.json")
    }

    pub fn write_ledger(&self, content: impl ToString) {
        fs::create_dir_all(self.at(".atelier/state")).unwrap();
        fs::write(self.ledger_path(), content.to_string()).unwrap();
    }

    pub fn ledger(&self) -> Value {
        serde_json::from_slice(&fs::read(self.ledger_path()).unwrap()).unwrap()
    }

    pub fn scope(&self, repo: &str) -> Value {
        self.ledger()["scopes"]["new.issue"][repo].clone()
    }

    pub fn urls(&self, repo: &str) -> Vec<String> {
        let scope = self.scope(repo);
        let items = scope["items"].as_object().unwrap().values();
        let mut urls: Vec<_> = items
            .map(|item| item["facts"]["url"].as_str().unwrap().to_string())
            .collect();
        urls.sort();
        urls
    }

    /// Every file and folder with what a write would change.
    pub fn snapshot(&self) -> BTreeMap<PathBuf, (u64, u32, i64, i64, Vec<u8>)> {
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

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_atelier"));
        command.arg("check").args(args).env_clear();
        command.env("HOME", self.0.path());
        command.env(
            "PATH",
            format!("{}:/usr/bin:/bin", self.at("bin").display()),
        );
        command.current_dir(self.0.path());
        command
    }

    pub fn run(&self, args: &[&str]) -> Outcome {
        let output = self.command(args).output().unwrap();
        Outcome {
            code: output.status.code().unwrap(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }

    pub fn code(&self, args: &[&str]) -> i32 {
        self.run(args).code
    }

    /// The exit code when nobody reads stdout.
    pub fn code_unread(&self, args: &[&str]) -> i32 {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let mut command = self.command(args);
        command.stdout(writer).stderr(Stdio::null());
        command.status().unwrap().code().unwrap()
    }
}

pub fn url(repo: &str, number: u64) -> String {
    format!("https://github.com/{repo}/issues/{number}")
}

pub fn issue(repo: &str, number: u64) -> Value {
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
