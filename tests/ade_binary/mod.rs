//! The binary with a fake `orca` and a fake `gh`, in a temporary HOME.
//! `#![allow(dead_code)]` because each test binary uses only a subset.
#![allow(dead_code)]

use crate::ade_support::orca::{bot, World};
use crate::check_home::{issue, Home, Outcome, APP};
use crate::fake_command::add_command;
use crate::orca_inside::assert_command_inside;
use atelier::shared::exec;
use atelier::sources::orca::{Automation, ContentChange, NewAutomation, Orca as _};
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{Read as _, Write as _};
use std::os::fd::{FromRawFd as _, OwnedFd};
use std::os::unix::fs::symlink;
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Seconds after which a program under test is ended.
const LIMIT: u32 = 120;
const FAKE: &str = "ATELIER_TEST_FAKE_ORCA";

pub struct Ade(pub Home);

impl Ade {
    pub fn new() -> Self {
        let ade = Ade(Home::new());
        let test = std::env::current_exe().unwrap();
        let body = format!(
            "printf '%s\\0' \"$@\" > \"$0.args\"\n\
             env > \"$0.env\"\n\
             pwd -P >> \"$0.folders\"\n\
             rm -f \"$0.answer\"\n\
             {FAKE}=\"$0\" '{}' --exact answer_as_orca > /dev/null 2>&1\n\
             cat \"$0.answer\"\n",
            test.display()
        );
        add_command(&ade.at("bin/orca"), &body);
        ade.login("octocat");
        ade.0.lists(APP, "all", &[issue(APP, 10)]);
        ade.0.lists(APP, "open", &[issue(APP, 10)]);
        fs::create_dir_all(ade.at(".local/bin")).unwrap();
        let program = env!("CARGO_BIN_EXE_atelier");
        symlink(program, ade.at(".local/bin/atelier")).unwrap();
        ade
    }

    pub fn at(&self, name: &str) -> PathBuf {
        self.0.at(name)
    }

    pub fn login(&self, login: &str) {
        fs::write(self.at("bin/gh.answers/login"), format!("{login}\n")).unwrap();
    }

    pub fn command(&self, args: &[&str]) -> Command {
        self.atelier(&[&["ade"], args].concat())
    }

    pub fn atelier(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_atelier"));
        command.args(args).env_clear();
        command.env("HOME", self.at("")).current_dir(self.at(""));
        let path = format!("{}:/usr/bin:/bin", self.at("bin").display());
        command.env("PATH", path);
        let limit = || {
            // SAFETY: the call has no preconditions, also between fork and exec.
            unsafe { libc::alarm(LIMIT) };
            Ok(())
        };
        // SAFETY: `limit` only makes a call that is safe in a signal handler.
        unsafe { command.pre_exec(limit) };
        assert_command_inside(&self.at(""), &command);
        command
    }

    pub fn run(&self, command: &mut Command) -> Outcome {
        assert_command_inside(&self.at(""), command);
        let limit = Duration::from_secs(LIMIT.into());
        let ended = exec::run(command, &self.at(""), limit).unwrap();
        Outcome {
            code: ended.code.unwrap(),
            stdout: String::from_utf8(ended.stdout).unwrap(),
            stderr: String::from_utf8(ended.stderr).unwrap(),
        }
    }

    pub fn automations(&self) -> Vec<Value> {
        let stored = fs::read(self.at("bin/orca.stored")).unwrap_or_else(|_| b"[]".to_vec());
        serde_json::from_slice(&stored).unwrap()
    }

    pub fn orca_was_called(&self) -> bool {
        self.at("bin/orca.args").exists()
    }
}

#[track_caller]
pub fn assert_ends(outcome: &Outcome, code: i32, parts: &[&str]) {
    let all = format!("{}{}", outcome.stdout, outcome.stderr);
    assert_eq!(outcome.code, code, "{all}");
    for part in parts {
        assert!(all.contains(part), "no {part:?} in\n{all}");
    }
}

fn to_json(automation: &Automation) -> Value {
    let precheck = automation.precheck.as_ref().unwrap();
    json!({
        "id": automation.id, "name": automation.name, "prompt": automation.prompt,
        "precheck": {"command": precheck.command, "timeoutSeconds": precheck.timeout_seconds},
        "rrule": automation.rrule, "enabled": automation.enabled,
        "bot": {"botId": automation.bot.as_ref().unwrap().id},
        "timezone": automation.others.get("timezone"),
    })
}

/// How the source of Orca 1.4.324 tidies what it is given. It trims texts, so
/// one that is longer than what was sent stands for any other form.
fn tidied(automation: &mut Automation) {
    let name = automation.name.trim().to_string();
    automation.name = name;
    let command = &mut automation.precheck.as_mut().unwrap().command;
    *command = format!("{}\n", command.trim());
    automation.rrule = Some("RRULE:FREQ=HOURLY;INTERVAL=1".to_string());
}

/// The times are other ones in each answer, as if the automation ran.
fn listed(automation: &Automation, agent: &str) -> Value {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let mut listed = to_json(automation);
    for name in ["lastRunAt", "nextRunAt", "updatedAt"] {
        listed[name] = json!(now.as_nanos() as u64);
    }
    listed["agentId"] = json!(agent);
    listed["launchSetup"] = json!({"agent": agent});
    listed
}

/// The body of the test `answer_as_orca`, which the fake `orca` runs to get its
/// answer. Every test file with an [`Ade`] has it.
pub fn answer() {
    let Some(fake) = std::env::var_os(FAKE) else {
        return;
    };
    let beside = |kind: &str| PathBuf::from(format!("{}.{kind}", fake.to_str().unwrap()));
    let args = fs::read_to_string(beside("args")).unwrap();
    let args: Vec<_> = args.strip_suffix('\0').unwrap().split('\0').collect();
    let world = World::new();
    if beside("bots").exists() {
        world.bots.borrow_mut().push(bot(2, "helper"));
    }
    if beside("tidies").exists() {
        world.stores.set(tidied);
    }
    let stored = fs::read(beside("stored")).unwrap_or_else(|_| b"[]".to_vec());
    let stored: Vec<Automation> = serde_json::from_slice(&stored).unwrap();
    let after = |flag: &str| {
        let at = args.iter().position(|arg| *arg == flag);
        at.map(|at| args[at + 1])
    };
    let made = stored.len();
    *world.automations.borrow_mut() = stored;
    let result = match args[..] {
        // As the source of Orca 1.4.324 answers for an app that is not running.
        ["status", "--json"] if beside("off").exists() => json!({
            "app": {"running": false, "pid": null},
            "runtime": {"state": "not_running", "reachable": false, "runtimeId": null},
        }),
        ["status", "--json"] => json!({
            "app": {"running": true},
            "runtime": {"reachable": true, "appVersion": "1.4.323"},
        }),
        ["bot", "list", "--json"] => {
            let bots = world.bots.borrow();
            let bots = bots.iter();
            let bots = bots.map(|b| json!({"id": b.id, "name": b.name, "paused": b.paused}));
            json!({"bots": bots.collect::<Vec<_>>()})
        }
        ["automations", "list", "--json"] => {
            let automations = world.automations.borrow();
            let agent = fs::read_to_string(beside("agent"));
            let agent = agent.unwrap_or_else(|_| "claude".to_string());
            let listed = automations.iter().map(|a| listed(a, &agent));
            json!({"automations": listed.collect::<Vec<_>>()})
        }
        ["automations", "runs", "--id", _, "--limit", "100", "--json"] => json!({"runs": [
            {"status": "completed", "startedAt": 1},
            {"status": "skipped_precheck", "startedAt": null},
        ]}),
        ["automations", "create", ..] => {
            assert!(args.contains(&"--disabled"));
            let new = NewAutomation {
                name: after("--name").unwrap(),
                schedule: after("--trigger").unwrap(),
                prompt: after("--prompt").unwrap(),
                bot: after("--bot").unwrap(),
                precheck: after("--precheck").unwrap(),
            };
            world.create(&new).unwrap();
            let mut automations = world.automations.borrow_mut();
            automations.last_mut().unwrap().id = format!("auto-{}", made + 1);
            json!({})
        }
        ["automations", "edit", id, "--enabled", "--json"] => {
            world.set_enabled(id, true).unwrap();
            json!({})
        }
        ["automations", "edit", id, "--disabled", "--json"] => {
            world.set_enabled(id, false).unwrap();
            json!({})
        }
        ["automations", "remove", id, "--json"] => {
            world.remove(id).unwrap();
            json!({})
        }
        ["automations", "edit", id, "--precheck", precheck, "--json"] => {
            world
                .set_content(id, ContentChange::Precheck(precheck))
                .unwrap();
            json!({})
        }
        _ => panic!("{args:?}"),
    };
    let automations = world.automations.borrow();
    let automations: Vec<_> = automations.iter().map(to_json).collect();
    fs::write(beside("stored"), json!(automations).to_string()).unwrap();
    let answer = json!({"ok": true, "result": result});
    fs::write(beside("answer"), answer.to_string()).unwrap();
}

fn terminal() -> (File, OwnedFd) {
    let (mut ours, mut theirs) = (0, 0);
    let null = std::ptr::null_mut();
    // SAFETY: both descriptors are written before they are read, and the other
    // arguments may be null.
    let opened = unsafe { libc::openpty(&mut ours, &mut theirs, null, null as _, null as _) };
    assert_eq!(opened, 0);
    // SAFETY: `openpty` succeeded, and nothing else owns the descriptors.
    unsafe { (File::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs)) }
}

/// What a command shows in a terminal in which `answer` is typed.
pub fn in_terminal(mut command: Command, answer: &str) -> (Option<i32>, String) {
    let (mut ours, theirs) = terminal();
    command.stdin(theirs.try_clone().unwrap());
    command.stdout(theirs.try_clone().unwrap()).stderr(theirs);
    let mut child = command.spawn().unwrap();
    drop(command);
    ours.write_all(answer.as_bytes()).unwrap();
    let mut shown = Vec::new();
    let mut chunk = [0; 4096];
    // Linux ends the reading with an error once the other side is closed.
    while let Ok(count @ 1..) = ours.read(&mut chunk) {
        shown.extend_from_slice(&chunk[..count]);
        assert!(shown.len() < 1 << 20);
    }
    let shown = String::from_utf8_lossy(&shown).into_owned();
    (child.wait().unwrap().code(), shown)
}
