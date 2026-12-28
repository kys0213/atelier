//! Reads how the automations in Orca are doing. Changes nothing.

use crate::ade::core::facts::{lacks_baseline, read_record, read_runtime, Files, Unready};
use crate::ade::core::plan::{
    copies, install, Continue, Install, Next, RecordFile, Stop, TextStep,
};
use crate::ade::core::record::{Entry, Field, InstallRecord};
use crate::check::core::engine::{Condition, FailingUnit, LastCheck, Ledger};
use crate::check::core::rules::health_check::{needing_help, unclaimed_since, WatchedUnit};
use crate::config::core::checks::Rule;
use crate::config::core::draft::Draft;
use crate::config::core::key::{Job, Key};
use crate::config::core::settings::Settings;
use crate::shared::clock::Clock;
use crate::shared::store::Document;
use crate::sources::orca::{Automation, Orca, OrcaError, Run};

/// A computer that sleeps through a night leaves no longer gap.
const QUIET_LIMIT: u64 = 24 * 60 * 60;

pub struct Registration {
    pub settings: Result<Settings, Unready>,
    pub record: Result<(), Unready>,
    /// Why Orca could not be read. `None` also when it was not asked.
    pub orca: Option<Unready>,
    /// Empty when nothing is registered.
    pub jobs: Vec<JobStatus>,
}

pub struct JobStatus {
    pub job: Job,
    pub state: State,
    pub checked: Checked,
    pub runs: Option<Result<Runs, OrcaError>>,
    /// Values that the settings lack, for a job that is registered.
    pub missing: Vec<Missing>,
    pub failing: Failing,
    pub skipping: Skipping,
    pub unclaimed: Option<Unclaimed>,
    /// It is on, and no check has ended for longer than `QUIET_LIMIT`.
    pub is_quiet: bool,
    /// Automations of the user with the mark of the job.
    pub copies: Vec<Copied>,
}

pub struct Copied {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

/// The checks of a job that this version does not know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Skipping {
    #[default]
    Nothing,
    Some,
    /// No check is left, so the job does not run.
    All,
}

/// Nobody takes the work of a job.
pub struct Unclaimed {
    /// When the oldest item was found.
    pub since: u64,
    /// Whether the settings leave the job nothing to check.
    pub cannot_start: bool,
}

/// How the units of the settings failed.
#[derive(Default)]
pub struct Failing {
    /// Each needs the user.
    pub checks: Vec<FailingCheck>,
    /// The others, which may pass on their own.
    pub passing: usize,
}

pub struct FailingCheck {
    pub rule: Rule,
    pub unit: String,
    pub code: String,
    pub since: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// The settings, the record or Orca could not be read.
    Unknown,
    NotRegistered,
    /// Orca does not list the registered one with this ID.
    Gone(String),
    Stopped(Stop),
    Found {
        id: String,
        enabled: bool,
        notes: Vec<Note>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Note {
    /// The user turned it off.
    TurnedOff,
    /// It is off, and nothing tells whether an install or the user left it so.
    LeftOff,
    /// The user changed these values.
    Changed(Vec<Field>),
    /// A text of an older version is left.
    OldText,
    /// An install has more to do.
    Unfinished,
    /// It is off, and only the user can turn it on.
    TurnOn,
}

pub enum Checked {
    Never,
    /// Holds what is wrong with the file, for the user.
    Unreadable(String),
    Ended(LastCheck),
}

/// Among the records that Orca gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Runs {
    pub started: usize,
    /// Orca could not start the agent.
    pub failed: usize,
    pub skipped: usize,
    /// `None` also when Orca gave no record.
    pub last_unstarted: Option<Unstarted>,
}

/// How a round came to nothing in Orca.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unstarted {
    /// Orca did not start the check. A paused bot is one of the reasons.
    Round,
    /// The check found work, and then the agent did not start.
    Agent,
}

impl Unstarted {
    fn of(run: &Run) -> Option<Self> {
        match run.status.as_str() {
            "skipped_unavailable" => Some(Unstarted::Round),
            "dispatch_failed" => Some(Unstarted::Agent),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// The settings name no check.
    Checks,
    Repos,
    Baseline,
    Account,
}

impl Runs {
    fn count(runs: &[Run]) -> Self {
        let count =
            |is_counted: fn(&Run) -> bool| runs.iter().filter(|run| is_counted(run)).count();
        let failed = count(|run| run.status == "dispatch_failed");
        let skipped = count(|run| run.status.starts_with("skipped"));
        let last = runs.iter().max_by_key(|run| run.created_at);
        Runs {
            started: runs.len() - failed - skipped,
            failed,
            skipped,
            last_unstarted: last.and_then(Unstarted::of),
        }
    }
}

impl JobStatus {
    /// How the last round came to nothing. `None` for an automation that is
    /// off: it has no further round that could show an end of it.
    pub fn unstarted(&self) -> Option<Unstarted> {
        match (&self.state, &self.runs) {
            (State::Found { enabled: true, .. }, Some(Ok(runs))) => runs.last_unstarted,
            _ => None,
        }
    }
}

impl State {
    /// Whether the user may expect that the checks go on.
    pub fn is_watched(&self) -> bool {
        match self {
            State::NotRegistered | State::Gone(_) => false,
            State::Found { notes, .. } => !notes
                .iter()
                .any(|note| matches!(note, Note::TurnedOff | Note::LeftOff)),
            State::Unknown | State::Stopped(_) => true,
        }
    }
}

impl Skipping {
    fn find(job: Job, settings: &Settings) -> Self {
        if settings.skipped_checks(job).is_empty() {
            Skipping::Nothing
        } else if settings.rules(job).is_empty() {
            Skipping::All
        } else {
            Skipping::Some
        }
    }
}

impl Failing {
    fn find(units: &[WatchedUnit], condition: &Condition, now: u64) -> Self {
        let needing = needing_help(&condition.failing, units, now);
        let checks = needing.map(|(unit, failing)| FailingCheck {
            rule: unit.scope.rule(),
            unit: unit.name.clone(),
            code: failing.code.clone(),
            since: failing.since,
        });
        let checks: Vec<_> = checks.collect();
        let is_set = |failing: &&FailingUnit| units.iter().any(|unit| unit.scope == failing.scope);
        let failing = condition.failing.iter().filter(is_set).count();
        Failing {
            passing: failing - checks.len(),
            checks,
        }
    }
}

impl Registration {
    pub fn read(files: &Files, orca: &dyn Orca, clock: &dyn Clock) -> Self {
        let settings = read_settings(files);
        let mut read = Registration {
            settings,
            record: Ok(()),
            orca: None,
            jobs: Vec::new(),
        };
        let record = match read_record(&files.record) {
            Ok(RecordFile::Read(record)) => Some(record),
            Ok(_) => None,
            Err(unready) => {
                read.record = Err(unready);
                None
            }
        };
        if let Some(record) = &record {
            if Job::ALL.iter().all(|job| record.entry(*job).is_none()) {
                return read;
            }
        }
        // Mistakes in the settings can hide which `orca` to use.
        let listed = match (&record, &read.settings) {
            (Some(record), Ok(_)) => match list(orca) {
                Ok(listed) => Some((record, listed)),
                Err(unready) => {
                    read.orca = Some(unready);
                    None
                }
            },
            _ => None,
        };
        for (job, document) in &files.ledgers {
            let job = *job;
            let (checked, ledger) = last_check(document, clock.now());
            let state = match &listed {
                Some((record, listed)) => state(job, record, listed),
                None => State::Unknown,
            };
            let runs = match &state {
                State::Found { id, .. } => Some(orca.runs(id).map(|runs| Runs::count(&runs))),
                _ => None,
            };
            let own = record.as_ref().and_then(|record| record.entry(job));
            let is_registered = match &state {
                State::Found { .. } => true,
                State::Unknown => own.is_some_and(|entry| entry.registration().is_some()),
                _ => false,
            };
            let missing = match &read.settings {
                Ok(settings) if is_registered => missing(job, settings, &checked, ledger.as_ref()),
                _ => Vec::new(),
            };
            let condition = ledger.as_ref().map(Ledger::condition);
            let unclaimed = match (&condition, &read.settings) {
                (Some(condition), Ok(settings)) if is_registered && state.is_watched() => {
                    let cannot_start = WatchedUnit::of(job, settings).is_empty();
                    unclaimed_since(condition, clock.now()).map(|since| Unclaimed {
                        since,
                        cannot_start,
                    })
                }
                _ => None,
            };
            let failing = match (&condition, &read.settings) {
                (Some(condition), Ok(settings)) if state.is_watched() => {
                    Failing::find(&WatchedUnit::of(job, settings), condition, clock.now())
                }
                _ => Failing::default(),
            };
            let skipping = match &read.settings {
                Ok(settings) if state.is_watched() => Skipping::find(job, settings),
                _ => Skipping::Nothing,
            };
            let is_quiet = is_quiet(&state, own, &checked, clock.now());
            let copies = listed
                .as_ref()
                .map(|(record, listed)| copied(job, record, listed));
            read.jobs.push(JobStatus {
                failing,
                skipping,
                unclaimed,
                is_quiet,
                copies: copies.unwrap_or_default(),
                job,
                state,
                checked,
                runs,
                missing,
            });
        }
        read
    }
}

fn read_settings(files: &Files) -> Result<Settings, Unready> {
    let document = files.config.read().map_err(Unready::Config)?;
    let draft = Draft::new(document).map_err(Unready::Settings)?;
    draft.settings().map_err(Unready::Settings)
}

fn list(orca: &dyn Orca) -> Result<Vec<Automation>, Unready> {
    read_runtime(orca)?;
    orca.automations().map_err(Unready::Orca)
}

fn last_check(document: &Document, now: u64) -> (Checked, Option<Ledger>) {
    let read = match document.read() {
        Ok(Some(read)) => read,
        Ok(None) => return (Checked::Never, None),
        Err(error) => return (Checked::Unreadable(error.to_string()), None),
    };
    match Ledger::from_document(read, now) {
        Ok(ledger) => {
            let last = ledger.condition().last_check;
            (last.map_or(Checked::Never, Checked::Ended), Some(ledger))
        }
        Err(detail) => {
            let line = format!("{}: {detail}", document.path().display());
            (Checked::Unreadable(line), None)
        }
    }
}

fn is_quiet(state: &State, own: Option<&Entry>, checked: &Checked, now: u64) -> bool {
    let last = match checked {
        Checked::Ended(last) => Some(last.at),
        Checked::Never => own
            .and_then(|entry| entry.registration())
            .and_then(|own| own.on_since()),
        Checked::Unreadable(_) => None,
    };
    matches!(state, State::Found { enabled: true, .. })
        && last.is_some_and(|last| now.saturating_sub(last) > QUIET_LIMIT)
}

fn copied(job: Job, record: &InstallRecord, listed: &[Automation]) -> Vec<Copied> {
    let record = RecordFile::Read(record.clone());
    let copies = copies(job, &record, listed).into_iter();
    let copied = copies.map(|copy| Copied {
        id: copy.id.clone(),
        name: copy.name.clone(),
        enabled: copy.enabled,
    });
    copied.collect()
}

fn missing(
    job: Job,
    settings: &Settings,
    checked: &Checked,
    ledger: Option<&Ledger>,
) -> Vec<Missing> {
    if settings.values(Key::Checks(job)).is_empty() {
        return vec![Missing::Checks];
    }
    if !settings.rules(job).contains(&Rule::NewIssue) {
        return Vec::new();
    }
    let mut missing = Vec::new();
    if settings.values(Key::Repos).is_empty() {
        missing.push(Missing::Repos);
    } else if !matches!(checked, Checked::Unreadable(_)) && lacks_baseline(ledger, settings) {
        missing.push(Missing::Baseline);
    }
    if settings.values(Key::Account).is_empty() {
        missing.push(Missing::Account);
    }
    missing
}

fn state(job: Job, record: &InstallRecord, listed: &[Automation]) -> State {
    let Some(entry) = record.entry(job) else {
        return State::NotRegistered;
    };
    match install(job, &RecordFile::Read(record.clone()), listed, None) {
        Install::Create => State::NotRegistered,
        Install::Gone(id) => State::Gone(id),
        Install::Stop(stop) => State::Stopped(stop),
        Install::Continue(found) => {
            let registration = entry.registration();
            let changed = registration.map(|own| own.changed(found.automation));
            State::Found {
                id: found.automation.id.clone(),
                enabled: found.automation.enabled,
                notes: notes(&found, changed.unwrap_or_default()),
            }
        }
    }
}

/// `changed` also names the texts that an install has only not recorded yet.
fn notes(found: &Continue, mut changed: Vec<Field>) -> Vec<Note> {
    let texts = [found.prompt, found.precheck];
    changed.retain(|field| match field {
        Field::Prompt => found.prompt == TextStep::Edited,
        Field::Precheck => found.precheck == TextStep::Edited,
        _ => true,
    });
    let mut notes = Vec::new();
    if !changed.is_empty() {
        notes.push(Note::Changed(changed));
    }
    if texts.contains(&TextStep::Replace) {
        notes.push(Note::OldText);
    }
    let unrecorded = found.adopted || texts.contains(&TextStep::Record);
    match found.next {
        Next::LeaveOff => notes.push(Note::TurnedOff),
        Next::LeaveTold => notes.push(Note::LeftOff),
        Next::LeaveCut => notes.push(Note::TurnOn),
        Next::Hold(_) if texts.contains(&TextStep::Edited) => notes.push(Note::TurnOn),
        Next::Arm | Next::Try | Next::Hold(_) => notes.push(Note::Unfinished),
        Next::LeaveOn if unrecorded => notes.push(Note::Unfinished),
        Next::LeaveOn => {}
    }
    notes
}
