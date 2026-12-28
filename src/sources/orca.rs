//! The edge to the `orca` executable.

use crate::shared::exec::{self, Stopped};
use crate::shared::executable::{resolve_command, LookupError, ResolvedCommand};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

pub const CALL_LIMIT: Duration = Duration::from_secs(20);
/// For a report that should not keep its reader waiting.
pub const STATUS_CALL_LIMIT: Duration = Duration::from_secs(5);
pub const PRECHECK_TIMEOUT_SECONDS: u64 = 60;
/// The command inside the macOS app.
pub const APP_PATH: &str = "/Applications/Orca.app/Contents/Resources/bin/orca";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrcaError {
    PathUnusable,
    NotFound,
    TimedOut,
    OutputTooLarge,
    /// Orca answered that it did not do it, with the reason when it can be read.
    Refused(Option<Refusal>),
    /// It ended without a refusal. `None` when a signal ended it.
    Failed(Option<i32>),
    UnexpectedFormat,
    Io(ErrorKind),
}

/// Text that Orca wrote.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Refusal {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runtime {
    pub app_running: bool,
    pub reachable: bool,
    /// Orca leaves it out when it is off, and may do so when it is on.
    pub app_version: Option<String>,
}

/// `name` is text that the user wrote.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Bot {
    pub id: String,
    pub name: String,
    pub paused: bool,
    /// The other computer that it is on. `None` for a bot of this one.
    pub server: Option<Value>,
}

/// The values that Orca sets, and that a user cannot change for an automation
/// of a bot, as its source at 1.4.324 shows. Another one that it changes looks
/// like a change by the user.
const SET_BY_ORCA: [&str; 13] = [
    "lastRunAt",
    "nextRunAt",
    "updatedAt",
    "agentId",
    "launchSetup",
    "workspaceId",
    "runContext",
    "sourceContext",
    "executionTargetType",
    "executionTargetId",
    "executionTargetGeneration",
    "schedulerOwner",
    "createdBy",
];
/// The same for what is inside `bot`.
const SET_BY_ORCA_IN_BOT: [&str; 1] = ["home"];

/// The values as Orca stores them, which can differ from the ones it was given.
/// `others` holds the ones without a field here.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Automation {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub precheck: Option<Precheck>,
    pub rrule: Option<String>,
    pub enabled: bool,
    pub bot: Option<AutomationBot>,
    /// Without [`SET_BY_ORCA`].
    #[serde(flatten, deserialize_with = "read_others")]
    pub others: Map<String, Value>,
}

fn read_others<'de, D: Deserializer<'de>>(others: D) -> Result<Map<String, Value>, D::Error> {
    read_without(&SET_BY_ORCA, others)
}

fn read_others_of_bot<'de, D: Deserializer<'de>>(
    others: D,
) -> Result<Map<String, Value>, D::Error> {
    read_without(&SET_BY_ORCA_IN_BOT, others)
}

fn read_without<'de, D: Deserializer<'de>>(
    names: &[&str],
    others: D,
) -> Result<Map<String, Value>, D::Error> {
    let mut others = Map::deserialize(others)?;
    others.retain(|name, _| !names.contains(&name.as_str()));
    Ok(others)
}

fn read_present<'de, D: Deserializer<'de>>(value: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(value).map(Some)
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Precheck {
    pub command: String,
    #[serde(rename = "timeoutSeconds")]
    pub timeout_seconds: u64,
    #[serde(flatten)]
    pub others: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AutomationBot {
    #[serde(rename = "botId")]
    pub id: String,
    /// Agent, model and effort. `None` when it is missing, which follows the bot.
    #[serde(rename = "agentSetup", default, deserialize_with = "read_present")]
    pub agent_setup: Option<Value>,
    /// Without [`SET_BY_ORCA_IN_BOT`].
    #[serde(flatten, deserialize_with = "read_others_of_bot")]
    pub others: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Run {
    pub status: String,
    /// In milliseconds. Orca adds a skip with the same reason to the newest
    /// record by this time, and keeps the time.
    #[serde(rename = "createdAt")]
    pub created_at: u64,
}

pub struct NewAutomation<'a> {
    pub name: &'a str,
    pub schedule: &'a str,
    pub prompt: &'a str,
    /// The ID of the bot. Orca also takes a name, and looks for an ID first.
    pub bot: &'a str,
    pub precheck: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentChange<'a> {
    Prompt(&'a str),
    Precheck(&'a str),
    Both { prompt: &'a str, precheck: &'a str },
}

/// A change that ends in an error other than `Refused` may have been made, and
/// one that succeeds may have stored other text: read `automations` again.
pub trait Orca {
    fn runtime(&self) -> Result<Runtime, OrcaError>;
    fn bots(&self) -> Result<Vec<Bot>, OrcaError>;
    fn automations(&self) -> Result<Vec<Automation>, OrcaError>;
    /// The new automation is disabled.
    fn create(&self, new: &NewAutomation) -> Result<(), OrcaError>;
    fn set_content(&self, id: &str, change: ContentChange) -> Result<(), OrcaError>;
    fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), OrcaError>;
    /// Orca also removes the run history.
    fn remove(&self, id: &str) -> Result<(), OrcaError>;
    /// At most the last 100, newest first.
    fn runs(&self, id: &str) -> Result<Vec<Run>, OrcaError>;
}

pub struct OrcaCli {
    /// The path in the settings, and the only one used when it is there.
    pub configured: Option<String>,
    /// The PATH value.
    pub path: Option<OsString>,
    /// Used when PATH has no `orca`; [`APP_PATH`] outside tests.
    pub app: String,
    /// An existing folder, where `orca` runs and its output passes through.
    pub folder: PathBuf,
    /// For each call.
    pub limit: Duration,
}

impl OrcaCli {
    fn read<T: DeserializeOwned>(&self, args: &[&str]) -> Result<T, OrcaError> {
        let mut answer = self.ask(args)?;
        let result = answer.get_mut("result").map(Value::take);
        serde_json::from_value(result.unwrap_or_default()).map_err(|_| OrcaError::UnexpectedFormat)
    }

    fn change(&self, args: &[&str]) -> Result<(), OrcaError> {
        self.ask(args).map(drop)
    }

    /// The whole answer, once it says that it is one.
    fn ask(&self, args: &[&str]) -> Result<Value, OrcaError> {
        let mut command = self.command()?;
        command.args(args).arg("--json");
        let finished =
            exec::run(&mut command, &self.folder, self.limit).map_err(|stopped| match stopped {
                Stopped::NotStarted(e) => match e.kind() {
                    ErrorKind::NotFound | ErrorKind::PermissionDenied => OrcaError::NotFound,
                    kind => OrcaError::Io(kind),
                },
                Stopped::TimedOut => OrcaError::TimedOut,
                Stopped::TooMuchOutput => OrcaError::OutputTooLarge,
                Stopped::Io(e) => OrcaError::Io(e.kind()),
            })?;
        let answer: Value = serde_json::from_slice(&finished.stdout).unwrap_or_default();
        match (answer.get("ok").and_then(Value::as_bool), finished.code) {
            (Some(false), _) => Err(OrcaError::Refused(refusal(&answer))),
            (Some(true), Some(0)) => Ok(answer),
            (None, Some(0)) => Err(OrcaError::UnexpectedFormat),
            (_, code) => Err(OrcaError::Failed(code)),
        }
    }

    /// The path of the program that every call starts.
    pub fn program(&self) -> Result<PathBuf, OrcaError> {
        self.resolve().map(|resolved| resolved.program)
    }

    fn resolve(&self) -> Result<ResolvedCommand, OrcaError> {
        let path = self.path.as_deref();
        let resolved = match &self.configured {
            Some(configured) => resolve_command(configured, path),
            None => resolve_command("orca", path).or_else(|error| match error {
                LookupError::NotFound => resolve_command(&self.app, path),
                LookupError::NoAbsoluteEntry => Err(error),
            }),
        };
        resolved.map_err(|error| match error {
            LookupError::NoAbsoluteEntry => OrcaError::PathUnusable,
            LookupError::NotFound => OrcaError::NotFound,
        })
    }

    fn command(&self) -> Result<Command, OrcaError> {
        let resolved = self.resolve()?;
        let mut command = Command::new(resolved.program);
        command.current_dir(&self.folder).env("PATH", resolved.path);
        // `ORCA_ENVIRONMENT` and `ORCA_PAIRING_CODE` point `orca` at another
        // computer.
        for (name, _) in std::env::vars_os() {
            if name.as_encoded_bytes().starts_with(b"ORCA_") {
                command.env_remove(name);
            }
        }
        Ok(command)
    }
}

fn refusal(answer: &Value) -> Option<Refusal> {
    Refusal::deserialize(answer.get("error")?).ok()
}

#[derive(Deserialize)]
struct RawStatus {
    app: RawApp,
    runtime: RawRuntime,
}

#[derive(Deserialize)]
struct RawApp {
    running: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRuntime {
    reachable: bool,
    app_version: Option<String>,
}

#[derive(Deserialize)]
struct RawBots {
    bots: Vec<Bot>,
}

#[derive(Deserialize)]
struct RawAutomations {
    automations: Vec<Automation>,
}

#[derive(Deserialize)]
struct RawRuns {
    runs: Vec<Run>,
}

impl Orca for OrcaCli {
    fn runtime(&self) -> Result<Runtime, OrcaError> {
        let RawStatus { app, runtime } = self.read(&["status"])?;
        Ok(Runtime {
            app_running: app.running,
            reachable: runtime.reachable,
            app_version: runtime.app_version,
        })
    }

    fn bots(&self) -> Result<Vec<Bot>, OrcaError> {
        let listed: RawBots = self.read(&["bot", "list"])?;
        Ok(listed.bots)
    }

    fn automations(&self) -> Result<Vec<Automation>, OrcaError> {
        let listed: RawAutomations = self.read(&["automations", "list"])?;
        Ok(listed.automations)
    }

    fn create(&self, new: &NewAutomation) -> Result<(), OrcaError> {
        self.change(&[
            "automations",
            "create",
            "--name",
            new.name,
            "--trigger",
            new.schedule,
            "--prompt",
            new.prompt,
            "--bot",
            new.bot,
            "--runs-in",
            "new",
            "--precheck",
            new.precheck,
            "--precheck-timeout",
            &PRECHECK_TIMEOUT_SECONDS.to_string(),
            "--disabled",
        ])
    }

    fn set_content(&self, id: &str, change: ContentChange) -> Result<(), OrcaError> {
        let mut args = vec!["automations", "edit", id];
        match change {
            ContentChange::Prompt(prompt) => args.extend(["--prompt", prompt]),
            ContentChange::Precheck(precheck) => args.extend(["--precheck", precheck]),
            ContentChange::Both { prompt, precheck } => {
                args.extend(["--prompt", prompt, "--precheck", precheck]);
            }
        }
        self.change(&args)
    }

    fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), OrcaError> {
        let state = if enabled { "--enabled" } else { "--disabled" };
        self.change(&["automations", "edit", id, state])
    }

    fn remove(&self, id: &str) -> Result<(), OrcaError> {
        self.change(&["automations", "remove", id])
    }

    fn runs(&self, id: &str) -> Result<Vec<Run>, OrcaError> {
        let args = ["automations", "runs", "--id", id, "--limit", "100"];
        let listed: RawRuns = self.read(&args)?;
        Ok(listed.runs)
    }
}
