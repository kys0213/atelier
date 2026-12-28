//! An automation keeps the text it was registered with when only the program is
//! updated, so every text that a release registered has to go on working.

use atelier::ade::core::texts::texts;
use atelier::config::core::key::Job;
use atelier::shared::exec;
use std::fs;
use std::os::unix::fs::symlink;
use std::process::Command;
use std::time::Duration;
use tempfile::TempDir;

struct Registered {
    /// The first release that registers it.
    since: &'static str,
    job: Job,
    precheck: &'static str,
    prompt: &'static str,
}

/// Oldest first. An entry stays as it is once its release is out. A new text is
/// a new entry at the end.
const REGISTERED: [Registered; 2] = [
    Registered {
        since: "1.0.0",
        job: Job::Intake,
        precheck: r#""$HOME/.local/bin/atelier" check run intake"#,
        prompt: r#""$HOME/.local/bin/atelier" check guide intake 를 실행하고, 나온 절차대로 처리하세요.
명령을 실행할 수 없으면 다른 일을 하지 말고 이유를 주인에게 알리세요.
[atelier:intake]"#,
    },
    Registered {
        since: "1.0.0",
        job: Job::Health,
        precheck: r#"set +e; A="$HOME/.local/bin/atelier"; "$A" check run health --wake-on-failure; c=$?; case $c in 0|1|3|4|5) exit $c;; esac; S="$HOME/.atelier/wake/cli"; mkdir -p "${S%/*}"; touch "$S.now"; [ -n "$(find "$S" -mmin -50 ! -newer "$S.now" 2>/dev/null)" ] && exit $c; touch "$S"; exit 0"#,
        prompt: r#""$HOME/.local/bin/atelier" check guide health 를 실행하고, 나온 절차대로 처리하세요.
명령이 없거나 실패하면 자동화 점검이 멈춘 것입니다. 종료 코드와 오류를 주인에게 알리고,
다시 설치하는 명령을 함께 적으세요: curl -fsSL https://github.com/kys0213/atelier/releases/latest/download/install.sh | sh
직접 설치하거나 설정을 고치지 마세요.
[atelier:health]"#,
    },
];

fn home_with_the_real_program() -> TempDir {
    let home = TempDir::new().unwrap();
    fs::create_dir_all(home.path().join(".local/bin")).unwrap();
    let program = home.path().join(".local/bin/atelier");
    symlink(env!("CARGO_BIN_EXE_atelier"), program).unwrap();
    fs::create_dir(home.path().join(".atelier")).unwrap();
    fs::write(home.path().join(".atelier/config.json"), r#"{"schema": 1}"#).unwrap();
    home
}

/// The exit code in the environment of an automation, and stderr.
fn shell(home: &TempDir, line: &str) -> (i32, String) {
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", line]).env_clear();
    shell.env("HOME", home.path()).env("PATH", "/usr/bin:/bin");
    let ended = exec::run(&mut shell, home.path(), Duration::from_secs(60)).unwrap();
    let stderr = String::from_utf8_lossy(&ended.stderr).into_owned();
    (ended.code.unwrap(), stderr)
}

#[test]
fn a_new_text_is_added_after_the_ones_that_automations_already_have() {
    for job in Job::ALL {
        let mut entries = REGISTERED.iter().rev();
        let last = entries.find(|entry| entry.job == job).unwrap();
        let now = texts(job);
        assert!(
            (now.precheck, now.prompt) == (last.precheck, last.prompt),
            "the text of {} is not the last one in REGISTERED. Automations keep the text of {} \
             until `install` runs again: leave that entry, and add the new text as a new one",
            job.name(),
            last.since
        );
    }
}

#[test]
fn the_program_still_accepts_every_check_that_was_registered() {
    for entry in &REGISTERED {
        let home = home_with_the_real_program();
        let (code, stderr) = shell(&home, entry.precheck);
        // The shell of `health` turns a refusal into 0 and leaves this file.
        let refused = home.path().join(".atelier/wake/cli").exists();
        assert!(
            ![2, 126, 127].contains(&code) && !refused,
            "automations registered since {} stop when the program refuses: {}\n{stderr}",
            entry.since,
            entry.precheck
        );
    }
}

#[test]
fn the_program_still_gives_the_guide_that_every_prompt_asks_for() {
    for entry in &REGISTERED {
        let home = home_with_the_real_program();
        let (command, _) = entry.prompt.split_once(" 를 실행하고").unwrap();
        let guide = format!("check guide {}", entry.job.name());
        assert!(command.ends_with(&guide), "{command}");
        let (code, stderr) = shell(&home, command);
        assert_eq!(code, 0, "{} of {}: {stderr}", command, entry.since);
    }
}
