//! Orca, the installed program and GitHub in memory.

use atelier::ade::core::facts::Files;
use atelier::ade::core::outside::{Accounts, Action, End, Outside, Program};
use atelier::config::core::key::Job;
use atelier::shared::clock::Clock;
use atelier::shared::store::AtelierHome;
use atelier::sources::gh::GhError;
use atelier::sources::orca::{
    Automation, AutomationBot, Bot, ContentChange, NewAutomation, Orca, OrcaError, Precheck,
    Refusal, Run, Runtime,
};
use serde_json::{json, Map, Value};
use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, panic_any, resume_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::time::Instant;
use tempfile::TempDir;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// The call fails and does nothing.
    Refused,
    NotDone,
    /// The call does its work, and its answer is lost.
    AnswerLost,
    /// The process ends before the call, or after it.
    KilledBefore,
    KilledAfter,
}

pub const FAULTS: [Fault; 5] = [
    Fault::Refused,
    Fault::NotDone,
    Fault::AnswerLost,
    Fault::KilledBefore,
    Fault::KilledAfter,
];

/// The payload of a panic that stands for the end of the process.
struct Killed;

/// `None` when the process was ended.
pub fn until_killed<T>(command: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(command)) {
        Ok(ended) => Some(ended),
        Err(cause) if cause.is::<Killed>() => None,
        Err(cause) => resume_unwind(cause),
    }
}

/// Fails one call, counted over all programs.
#[derive(Default)]
struct Calls {
    seen: RefCell<Vec<String>>,
    fault: Cell<Option<(usize, Fault)>>,
    /// Fails every call with this name.
    named: Cell<Option<(&'static str, Fault)>>,
}

impl Calls {
    fn count(&self, name: String) -> Option<Fault> {
        let named = self.named.get().filter(|(own, _)| *own == name);
        let mut seen = self.seen.borrow_mut();
        seen.push(name);
        let counted = self.fault.get().filter(|(at, _)| *at == seen.len());
        named.map(|(_, f)| f).or(counted.map(|(_, f)| f))
    }

    fn orca<T>(&self, name: String, act: impl FnOnce() -> T) -> Result<T, OrcaError> {
        match self.count(name) {
            None => Ok(act()),
            Some(Fault::Refused) => Err(OrcaError::Refused(Some(Refusal {
                code: "no".to_string(),
                message: "not now".to_string(),
            }))),
            Some(Fault::NotDone) => Err(OrcaError::TimedOut),
            Some(Fault::AnswerLost) => {
                act();
                Err(OrcaError::TimedOut)
            }
            Some(Fault::KilledBefore) => panic_any(Killed),
            Some(Fault::KilledAfter) => {
                act();
                panic_any(Killed)
            }
        }
    }
}

pub type Meanwhile = fn(&World);

pub struct World {
    pub home: TempDir,
    calls: Calls,
    pub automations: RefCell<Vec<Automation>>,
    pub bots: RefCell<Vec<Bot>>,
    /// Of every automation.
    pub runs: RefCell<Vec<Run>>,
    pub running: Cell<bool>,
    pub login: RefCell<Result<String, GhError>>,
    /// Changes what is stored when an automation is created or edited.
    pub stores: Cell<fn(&mut Automation)>,
    /// How the baseline and the trial end.
    pub ends: RefCell<Box<dyn Fn(Action, Job) -> End>>,
    pub installed: Cell<bool>,
    pub now: Cell<u64>,
    /// What somebody else does right after the call with this name.
    pub after: Cell<Option<(&'static str, Meanwhile)>>,
    made: Cell<u32>,
}

pub fn exited(code: i32) -> End {
    End::Exited {
        code: Some(code),
        stdout: String::new(),
        stderr: String::new(),
    }
}

pub fn bot(number: u32, name: &str) -> Bot {
    Bot {
        id: format!("bot-{number}"),
        name: name.to_string(),
        paused: false,
        server: None,
    }
}

impl World {
    pub fn new() -> Self {
        World {
            home: TempDir::new().unwrap(),
            calls: Calls::default(),
            automations: RefCell::default(),
            runs: RefCell::default(),
            bots: RefCell::new(vec![bot(1, "assistant")]),
            running: Cell::new(true),
            login: RefCell::new(Ok("octocat".to_string())),
            stores: Cell::new(|_| {}),
            ends: RefCell::new(Box::new(|action, _| match action {
                Action::Baseline => exited(0),
                Action::Run => exited(1),
            })),
            installed: Cell::new(true),
            now: Cell::new(super::AT),
            after: Cell::new(None),
            made: Cell::new(0),
        }
    }

    pub fn fail(&self, call: usize, fault: Fault) {
        self.calls.seen.borrow_mut().clear();
        self.calls.fault.set(Some((call, fault)));
    }

    pub fn fail_on(&self, name: &'static str, fault: Fault) {
        self.calls.named.set(Some((name, fault)));
    }

    pub fn recover(&self) {
        self.calls.fault.set(None);
        self.calls.named.set(None);
    }

    fn end_of(&self, name: &str) {
        if let Some((_, act)) = self.after.get().filter(|(own, _)| *own == name) {
            self.after.set(None);
            act(self);
        }
    }

    /// The repos of the settings get a baseline in the ledger of the job.
    fn mark_issues(&self, job: Job) {
        let repos = self.json("config.json")["repos"].clone();
        let repos = repos.as_array().cloned().unwrap_or_default();
        let marked = json!({"gen": 1, "baseline": {"at": super::AT}, "memo": {"floor": "7"}});
        let marked = repos.iter().map(|repo| {
            let repo = repo.as_str().unwrap().to_ascii_lowercase();
            (repo, marked.clone())
        });
        let scopes = json!({"new.issue": Value::Object(marked.collect())});
        std::fs::create_dir_all(self.path("state")).unwrap();
        let ledger = json!({"schema": 1, "gen": 1, "scopes": scopes});
        self.write(&format!("state/{}.json", job.name()), ledger);
    }

    /// The calls since the last time, without the ones that only read.
    pub fn changes(&self) -> Vec<String> {
        let seen = self.calls.seen.take().into_iter();
        seen.filter(|call| !call.starts_with("read ")).collect()
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.seen.borrow().clone()
    }

    pub fn files(&self) -> Files {
        Files::of(&AtelierHome::new(Some(self.home.path().into())).unwrap())
    }

    pub fn outside(&self) -> Outside<'_> {
        Outside {
            orca: self,
            accounts: self,
            program: self,
            clock: self,
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.home.path().join(".atelier").join(name)
    }

    pub fn json(&self, name: &str) -> Value {
        let content = std::fs::read(self.path(name)).unwrap_or_default();
        serde_json::from_slice(&content).unwrap_or_default()
    }

    pub fn write(&self, name: &str, content: impl ToString) {
        std::fs::create_dir_all(self.path("")).unwrap();
        std::fs::write(self.path(name), content.to_string()).unwrap();
    }

    pub fn change(&self, job: Job, change: impl FnOnce(&mut Automation)) {
        let mut automations = self.automations.borrow_mut();
        let name = format!("atelier/{}", job.name());
        change(automations.iter_mut().find(|a| a.name == name).unwrap());
    }

    fn edit(&self, id: &str, change: impl FnOnce(&mut Automation)) {
        let mut automations = self.automations.borrow_mut();
        if let Some(found) = automations.iter_mut().find(|a| a.id == id) {
            change(found);
        }
    }
}

impl Orca for World {
    fn runtime(&self) -> Result<Runtime, OrcaError> {
        self.calls.orca("read status".to_string(), || Runtime {
            app_running: self.running.get(),
            reachable: self.running.get(),
            app_version: Some("1.4.323".to_string()),
        })
    }

    fn bots(&self) -> Result<Vec<Bot>, OrcaError> {
        let read = || self.bots.borrow().clone();
        self.calls.orca("read bots".to_string(), read)
    }

    fn automations(&self) -> Result<Vec<Automation>, OrcaError> {
        let read = || self.automations.borrow().clone();
        self.calls.orca("read automations".to_string(), read)
    }

    fn create(&self, new: &NewAutomation) -> Result<(), OrcaError> {
        self.calls.orca(format!("create {}", new.name), || {
            self.made.set(self.made.get() + 1);
            let bots = self.bots.borrow();
            let bot = bots.iter().find(|bot| bot.id == new.bot).unwrap();
            let mut automation = Automation {
                id: format!("auto-{}", self.made.get()),
                name: new.name.to_string(),
                prompt: new.prompt.to_string(),
                precheck: Some(Precheck {
                    command: new.precheck.to_string(),
                    timeout_seconds: 60,
                    others: Map::new(),
                }),
                rrule: Some(format!("RRULE {}", new.schedule)),
                enabled: false,
                bot: Some(AutomationBot {
                    id: bot.id.clone(),
                    agent_setup: None,
                    others: super::others_of_bot(),
                }),
                others: super::others(),
            };
            self.stores.get()(&mut automation);
            self.automations.borrow_mut().push(automation);
        })
    }

    fn set_content(&self, id: &str, change: ContentChange) -> Result<(), OrcaError> {
        let (prompt, precheck) = match change {
            ContentChange::Prompt(prompt) => (Some(prompt), None),
            ContentChange::Precheck(precheck) => (None, Some(precheck)),
            ContentChange::Both { prompt, precheck } => (Some(prompt), Some(precheck)),
        };
        let fields = [prompt.map(|_| "prompt"), precheck.map(|_| "precheck")];
        let fields: Vec<_> = fields.into_iter().flatten().collect();
        let name = format!("edit {id} {}", fields.join("+"));
        self.calls.orca(name, || {
            self.edit(id, |automation| {
                if let Some(prompt) = prompt {
                    automation.prompt = prompt.to_string();
                }
                if let Some(command) = precheck {
                    let command = command.to_string();
                    automation.precheck.as_mut().unwrap().command = command;
                }
                self.stores.get()(automation);
            })
        })
    }

    fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), OrcaError> {
        let state = if enabled { "on" } else { "off" };
        let name = format!("{state} {id}");
        let act = || {
            self.edit(id, |automation| automation.enabled = enabled);
            self.end_of(&name);
        };
        self.calls.orca(name.clone(), act)
    }

    fn remove(&self, id: &str) -> Result<(), OrcaError> {
        let name = format!("remove {id}");
        let act = || {
            self.automations.borrow_mut().retain(|a| a.id != id);
            self.end_of(&name);
        };
        self.calls.orca(name.clone(), act)
    }

    fn runs(&self, id: &str) -> Result<Vec<Run>, OrcaError> {
        let read = || self.runs.borrow().clone();
        self.calls.orca(format!("read runs {id}"), read)
    }
}

impl Accounts for World {
    fn login(&self) -> Result<String, GhError> {
        self.login.borrow().clone()
    }
}

impl Program for World {
    fn is_installed(&self) -> bool {
        self.installed.get()
    }

    fn check(&self, action: Action, job: Job) -> End {
        let name = format!("{} {}", action.name(), job.name());
        let act = || {
            let end = self.ends.borrow()(action, job);
            if action == Action::Baseline && end == exited(0) {
                self.mark_issues(job);
            }
            self.end_of(&name);
            end
        };
        match self.calls.count(name.clone()) {
            None => act(),
            Some(Fault::Refused | Fault::NotDone) => End::TimedOut,
            Some(Fault::AnswerLost) => {
                act();
                End::TimedOut
            }
            Some(Fault::KilledBefore) => panic_any(Killed),
            Some(Fault::KilledAfter) => {
                act();
                panic_any(Killed)
            }
        }
    }
}

impl Clock for World {
    fn now(&self) -> u64 {
        self.now.get()
    }

    fn instant(&self) -> Instant {
        Instant::now()
    }
}
