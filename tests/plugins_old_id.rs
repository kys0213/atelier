//! Settings that name the old plugin, with and without an installation of it.

mod plugins_support;

use atelier::shared::dialog::Mode;
use plugins_support::{Act, Computer, Installed, Ran, OLD, OLD_PLUGIN, SKILLS_ONLY};
use serde_json::json;
use std::fs;

const REPOSITORY: &str = "work/it";

/// Where the old plugin is installed.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Record {
    Nowhere,
    User,
    Here,
    /// In another repository.
    Elsewhere,
}
use Record::*;

/// What a session in the repository loaded.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Session {
    Skills,
    Old,
    Neither,
    /// Claude Code installs the old plugin when the session starts.
    Reinstalled,
    /// The same, and it is turned off afterwards.
    ReinstalledOff,
}
use Session::*;

const ON: Option<bool> = Some(true);
const OFF: Option<bool> = Some(false);

type Row = (Option<bool>, Option<bool>, Record, bool, bool, Session);

/// Measured with Claude Code 2.1.358, and for the first two places also with
/// 2.1.299 and 2.1.330: the value in the
/// settings of the user, the one in the settings of the repository, where the
/// old plugin is installed, whether `claude plugin list` has the skills as
/// loaded outside of the repository, the same inside of it, and the session.
#[rustfmt::skip]
const MEASURED: [Row; 36] = [
    (None, None, Nowhere,   true,  true,  Skills),
    (None, ON,   Nowhere,   true,  false, Skills),
    (None, OFF,  Nowhere,   true,  false, Skills),
    (ON,   None, Nowhere,   false, false, Reinstalled),
    (ON,   ON,   Nowhere,   false, false, Reinstalled),
    (ON,   OFF,  Nowhere,   false, false, ReinstalledOff),
    (OFF,  None, Nowhere,   false, false, Skills),
    (OFF,  ON,   Nowhere,   false, false, Skills),
    (OFF,  OFF,  Nowhere,   false, false, Skills),

    (None, None, User,      true,  true,  Skills),
    (None, ON,   User,      true,  false, Old),
    (None, OFF,  User,      true,  false, Neither),
    (ON,   None, User,      false, false, Old),
    (ON,   ON,   User,      false, false, Old),
    (ON,   OFF,  User,      false, false, Neither),
    (OFF,  None, User,      false, false, Neither),
    (OFF,  ON,   User,      false, false, Old),
    (OFF,  OFF,  User,      false, false, Neither),

    (None, None, Here,      true,  true,  Skills),
    (None, ON,   Here,      true,  false, Old),
    (None, OFF,  Here,      true,  false, Neither),
    (ON,   None, Here,      false, false, Old),
    (ON,   ON,   Here,      false, false, Old),
    (ON,   OFF,  Here,      false, false, Neither),
    (OFF,  None, Here,      false, false, Neither),
    (OFF,  ON,   Here,      false, false, Old),
    (OFF,  OFF,  Here,      false, false, Neither),

    (None, None, Elsewhere, true,  true,  Skills),
    (None, ON,   Elsewhere, true,  false, Skills),
    (None, OFF,  Elsewhere, true,  false, Skills),
    (ON,   None, Elsewhere, false, false, Reinstalled),
    (ON,   ON,   Elsewhere, false, false, Reinstalled),
    (ON,   OFF,  Elsewhere, false, false, ReinstalledOff),
    (OFF,  None, Elsewhere, false, false, Skills),
    (OFF,  ON,   Elsewhere, false, false, Skills),
    (OFF,  OFF,  Elsewhere, false, false, Skills),
];

fn named(is_on: bool) -> String {
    json!({ "enabledPlugins": { OLD_PLUGIN: is_on } }).to_string()
}

fn with_skills() -> Computer {
    let mut computer = Computer::new();
    computer.done(&SKILLS_ONLY);
    computer.write(&format!("{REPOSITORY}/.git/HEAD"), "");
    computer.write(&format!("{REPOSITORY}/src/main.rs"), "");
    computer.folder = "work/it/src";
    computer
}

fn prepared(user: Option<bool>, repository: Option<bool>, record: Record) -> Computer {
    let computer = with_skills();
    let here = computer.path(REPOSITORY).to_str().unwrap().to_string();
    let installed = match record {
        Nowhere => None,
        User => Some(OLD),
        Here => Some(Installed {
            scope: "project",
            folder: Some(here.leak()),
            ..OLD
        }),
        Elsewhere => Some(Installed {
            scope: "project",
            folder: Some("/work/another"),
            ..OLD
        }),
    };
    if let Some(mut plugin) = installed {
        plugin.is_on = user == ON;
        computer.claude.installed.borrow_mut().push(plugin);
    }
    if let Some(is_on) = user {
        computer.write(".claude/settings.json", &named(is_on));
    }
    if let Some(is_on) = repository {
        let path = format!("{REPOSITORY}/.claude/settings.json");
        computer.write(&path, &named(is_on));
    }
    computer
}

const OLD_RUNS: &str = "이 스킬 대신 옛 플러그인이 동작합니다";
const NEITHER_LOADS: &str = "이 스킬도 로드되지 않습니다";
const NOT_INSTALLED: &str =
    "옛 플러그인은 설치되어 있지 않습니다. 이 스킬도 로드되지 않을 수 있습니다";
const COMES_BACK: &str = "옛 플러그인을 다시 설치할 수 있습니다";

fn line<'a>(ran: &'a Ran, start: &str) -> &'a str {
    let line = ran.text.lines().find(|line| line.starts_with(start));
    line.unwrap_or_else(|| panic!("no {start}: {}", ran.text))
}

#[test]
fn what_is_told_follows_what_a_session_loads() {
    for (user, repository, record, is_listed, is_listed_here, session) in MEASURED {
        let case = format!("user {user:?}, repository {repository:?}, installed {record:?}");
        let computer = prepared(user, repository, record);
        let ran = computer.status();
        let told = format!("{case}: {}", ran.text);

        let skills = line(&ran, "claude-code/skills=");
        assert_eq!(skills.contains("=OK "), is_listed, "{told}");
        assert_eq!(ran.code, Some(if is_listed { 0 } else { 1 }), "{told}");
        assert!(!ran.text.contains("already taken"), "{told}");

        let has_line_to_remove = user.is_some() && record != User;
        let way_out = format!("`enabledPlugins`에서 {OLD_PLUGIN} 줄을 지우세요");
        assert_eq!(skills.contains(&way_out), has_line_to_remove, "{told}");
        let is_restored = has_line_to_remove && user == ON;
        assert_eq!(skills.contains(COMES_BACK), is_restored, "{told}");

        let expected = match (repository, record, session) {
            (None, ..) => None,
            (_, User | Here, Old) => Some(OLD_RUNS),
            (_, User | Here, Neither) => Some(NEITHER_LOADS),
            (_, Nowhere | Elsewhere, Skills | Reinstalled | ReinstalledOff) => Some(NOT_INSTALLED),
            _ => panic!("{told}"),
        };
        let summary = computer.summary();
        for sentence in [OLD_RUNS, NEITHER_LOADS, NOT_INSTALLED] {
            let is_told = expected == Some(sentence);
            assert_eq!(ran.text.contains(sentence), is_told, "{sentence}: {told}");
            assert_eq!(summary.contains(sentence), is_told, "{sentence}: {summary}");
        }
        let is_told = !is_listed || expected.is_some();
        assert_eq!(is_told, !is_listed_here, "{told}");
        let path = format!("{REPOSITORY}/.claude/settings.json");
        assert_eq!(ran.text.contains(&path), repository.is_some(), "{told}");
    }
}

#[test]
fn the_value_that_wins_in_the_repository_decides() {
    let computer = prepared(None, ON, Here);
    computer.write(
        &format!("{REPOSITORY}/.claude/settings.local.json"),
        &named(false),
    );
    let ran = computer.status();
    assert!(ran.text.contains(NEITHER_LOADS), "{}", ran.text);
    assert!(!ran.text.contains(OLD_RUNS), "{}", ran.text);
    for file in ["settings.json", "settings.local.json"] {
        let path = format!("{REPOSITORY}/.claude/{file}");
        assert!(ran.text.contains(&path), "{file}: {}", ran.text);
    }
}

#[test]
fn nothing_is_installed_while_the_settings_of_the_user_name_it() {
    let way_out = format!("`enabledPlugins`에서 {OLD_PLUGIN} 줄을 지우세요");
    for is_on in [true, false] {
        let new = Computer::new();
        let installed = with_skills();
        for computer in [&new, &installed] {
            computer.write(".claude/settings.json", &named(is_on));
            let before = computer.files();
            let ran = computer.run(&SKILLS_ONLY);
            assert_eq!(ran.code, Some(1), "{}", ran.text);
            assert!(ran.text.contains(&way_out), "{}", ran.text);
            assert_eq!(computer.files(), before);

            fs::remove_file(computer.path(".claude/settings.json")).unwrap();
            computer.done(&SKILLS_ONLY);
            assert_eq!(computer.status_of("skills"), "OK");
        }
        let ran = installed.run(&Act::Update);
        assert_eq!(ran.code, Some(0), "{}", ran.text);
    }
}

#[test]
fn without_the_marketplace_the_skills_are_placed_and_the_line_is_told() {
    type Break = fn(&mut Computer);
    let broken: [Break; 2] = [
        |computer| computer.claude.has_no_marketplace = true,
        |computer| computer.claude.has_no_marketplace_folder = true,
    ];
    let way_out = format!("`enabledPlugins`에서 {OLD_PLUGIN} 줄을 지우세요");
    for (break_it, is_on) in broken.iter().flat_map(|it| [(it, true), (it, false)]) {
        let mut computer = Computer::new();
        break_it(&mut computer);
        computer.write(".claude/settings.json", &named(is_on));

        let shown = computer.run_in(Mode::Show, &SKILLS_ONLY, "");
        assert_eq!(shown.code, Some(0), "{}", shown.text);
        assert!(shown.text.contains(&way_out), "{}", shown.text);

        let ran = computer.run(&SKILLS_ONLY);
        assert!(computer.has(".claude/skills/atelier/skills/git/SKILL.md"));
        for ran in [ran, computer.status(), computer.run(&Act::Update)] {
            assert_eq!(ran.code, Some(1), "{}", ran.text);
            let skills = line(&ran, "claude-code/skills=");
            assert!(skills.contains("=UNKNOWN "), "{}", ran.text);
            assert!(skills.contains(&way_out), "{}", ran.text);
            assert_eq!(skills.contains(COMES_BACK), is_on, "{}", ran.text);
        }
        let summary = computer.summary();
        assert!(summary.contains("할 일: claude-code/skills="), "{summary}");

        fs::remove_file(computer.path(".claude/settings.json")).unwrap();
        computer.done(&SKILLS_ONLY);
        assert_eq!(computer.status_of("skills"), "OK");
    }
}
