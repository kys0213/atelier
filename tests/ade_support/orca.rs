//! Orca, the installed program and GitHub in memory.

use atelier::ade::core::facts::{Files, RECORD_SCHEMA};
use atelier::ade::core::outside::{Accounts, Action, End, Outside, Program};
use atelier::config::core::key::Job;
use atelier::shared::clock::Clock;
use atelier::shared::store::AtelierHome;
use atelier::sources::gh::GhError;
use atelier::sources::orca::{
    Automation, AutomationBot, Bot, ContentChange, NewAutomation, Orca, OrcaError, Precheck,
    Refusal, Run, Runtime,
};
use serde_json::Value;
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

pub fn until_killed<T>(command: impl FnOnce() -> T) {
    if let Err(cause) = catch_unwind(AssertUnwindSafe(command)) {
        if !cause.is::<Killed>() {
            resume_unwind(cause);
        }
    }
}

/// Fails one call, counted over all programs.
#[derive(Default)]
struct Calls {
    seen: RefCell<Vec<String>>,
    fault: Cell<Option<(usize, Fault)>>,
}

impl Calls {
    fn count(&self, name: String) -> Option<Fault> {
        let mut seen = self.seen.borrow_mut();
        seen.push(name);
        let fault = self.fault.get();
        fault.filter(|(at, _)| *at == seen.len()).map(|(_, f)| f)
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

pub struct World {
    pub home: TempDir,
    calls: Calls,
    pub automations: RefCell<Vec<Automation>>,
    pub bots: RefCell<Vec<Bot>>,
    pub running: Cell<bool>,
    pub login: RefCell<Result<String, GhError>>,
    /// Changes what is stored when an automation is created or edited.
    pub stores: Cell<fn(&mut Automation)>,
    /// How the baseline and the trial end.
    pub ends: RefCell<Box<dyn Fn(Action, Job) -> End>>,
    pub installed: Cell<bool>,
    pub now: Cell<u64>,
    made: Cell<u32>,
}

pub fn exited(code: i32) -> End {
    End::Exited {
        code: Some(code),
        stderr: String::new(),
    }
}

pub fn bot(number: u32, name: &str) -> Bot {
    Bot {
        id: format!("bot-{number}"),
        name: name.to_string(),
        paused: false,
    }
}

impl World {
    pub fn new() -> Self {
        World {
            home: TempDir::new().unwrap(),
            calls: Calls::default(),
            automations: RefCell::default(),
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
            made: Cell::new(0),
        }
    }

    pub fn fail(&self, call: usize, fault: Fault) {
        self.calls.seen.borrow_mut().clear();
        self.calls.fault.set(Some((call, fault)));
    }

    pub fn recover(&self) {
        self.calls.fault.set(None);
    }

    /// The calls since the last time, without the ones that only read.
    pub fn changes(&self) -> Vec<String> {
        let seen = self.calls.seen.take().into_iter();
        seen.filter(|call| !call.starts_with("read ")).collect()
    }

    pub fn calls(&self) -> usize {
        self.calls.seen.borrow().len()
    }

    pub fn files(&self) -> Files {
        let home = AtelierHome::new(Some(self.home.path().into())).unwrap();
        Files {
            config: home.document("config.json", 1),
            record: home.document("install.json", RECORD_SCHEMA),
        }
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
            app_version: "1.4.323".to_string(),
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
            let bot = bots.iter().find(|bot| bot.name == new.bot).unwrap();
            let mut automation = Automation {
                id: format!("auto-{}", self.made.get()),
                name: new.name.to_string(),
                prompt: new.prompt.to_string(),
                precheck: Some(Precheck {
                    command: new.precheck.to_string(),
                    timeout_seconds: 60,
                }),
                rrule: Some(format!("RRULE {}", new.schedule)),
                enabled: false,
                bot: Some(AutomationBot {
                    id: bot.id.clone(),
                    agent_setup: None,
                }),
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
        let act = || self.edit(id, |automation| automation.enabled = enabled);
        self.calls.orca(format!("{state} {id}"), act)
    }

    fn remove(&self, id: &str) -> Result<(), OrcaError> {
        let act = || self.automations.borrow_mut().retain(|a| a.id != id);
        self.calls.orca(format!("remove {id}"), act)
    }

    fn runs(&self, _: &str) -> Result<Vec<Run>, OrcaError> {
        panic!("an install does not read runs")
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
        match self.calls.count(name) {
            None => self.ends.borrow()(action, job),
            Some(Fault::KilledBefore | Fault::KilledAfter) => panic_any(Killed),
            Some(_) => End::TimedOut,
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
