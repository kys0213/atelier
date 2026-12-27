//! Reads how the automations in Orca are doing. Changes nothing.

use crate::ade::core::facts::{lacks_baseline, read_record, read_runtime, Files, Unready};
use crate::ade::core::plan::{install, Continue, Install, Next, RecordFile, Stop, TextStep};
use crate::ade::core::record::{Field, InstallRecord};
use crate::check::core::engine::{LastCheck, Ledger};
use crate::config::core::checks::Rule;
use crate::config::core::draft::Draft;
use crate::config::core::key::{Job, Key};
use crate::config::core::settings::Settings;
use crate::shared::clock::Clock;
use crate::shared::store::Document;
use crate::sources::orca::{Automation, Orca, OrcaError};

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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// The settings, the record or Orca could not be read.
    Unknown,
    NotRegistered,
    /// The user removed the one with this ID.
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
    pub skipped: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    Repos,
    Baseline,
    Account,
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
                State::Found { id, .. } => Some(orca.runs(id).map(|runs| {
                    let skipped = runs.iter().filter(|run| run.status.starts_with("skipped"));
                    let skipped = skipped.count();
                    Runs {
                        started: runs.len() - skipped,
                        skipped,
                    }
                })),
                _ => None,
            };
            let missing = match (&state, &read.settings) {
                (State::Found { .. }, Ok(settings)) => missing(job, settings, ledger.as_ref()),
                _ => Vec::new(),
            };
            read.jobs.push(JobStatus {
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

fn missing(job: Job, settings: &Settings, ledger: Option<&Ledger>) -> Vec<Missing> {
    if !settings.rules(job).contains(&Rule::NewIssue) {
        return Vec::new();
    }
    let mut missing = Vec::new();
    if settings.values(Key::Repos).is_empty() {
        missing.push(Missing::Repos);
    } else if lacks_baseline(ledger, settings) {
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
        Next::LeaveCut => notes.push(Note::TurnOn),
        Next::Hold(_) if texts.contains(&TextStep::Edited) => notes.push(Note::TurnOn),
        Next::Arm | Next::Try | Next::Hold(_) => notes.push(Note::Unfinished),
        Next::LeaveOn if unrecorded => notes.push(Note::Unfinished),
        Next::LeaveOn => {}
    }
    notes
}
