//! Plans an uninstall from what was read, and does what was approved.

use super::facts::{read_runtime, Files, Unready};
use super::install::{Approved, Halted};
use super::plan::{has_changed, uninstall, Kept, RecordFile, Uninstall, UninstallStep};
use super::record::InstallRecord;
use crate::config::core::draft::Draft;
use crate::config::core::key::Job;
use crate::shared::store::{StoreError, LOCK_WAIT};
use crate::sources::orca::{Automation, Orca, OrcaError, Runtime};

/// What an uninstall is planned from.
pub struct Registered {
    pub runtime: Runtime,
    automations: Vec<Automation>,
    record: RecordFile,
    /// Why the record cannot be used, when it is broken.
    pub broken: Option<Broken>,
}

/// Holds the line for the user, unless only the form of an entry is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken(pub Option<String>);

pub struct UninstallPlan<'a> {
    registered: &'a Registered,
    jobs: Vec<(Job, Uninstall)>,
}

/// What became of the automation of a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    pub job: Job,
    /// None when no automation was there.
    pub outcomes: Vec<Outcome>,
    /// Whether the job left the record.
    pub forgotten: bool,
    /// The record could not be written. Holds the line for the user.
    pub unrecorded: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Removed {
        id: String,
    },
    TurnedOff(Kept),
    /// It was off already.
    LeftOff(Kept),
    LeftSameName(Vec<String>),
    /// More than one carries the mark.
    Several(Vec<String>),
    /// It is not as it was when the plan was made.
    ChangedMeanwhile {
        id: String,
    },
    /// The list could not be read again before the change.
    NotReread {
        id: String,
        error: OrcaError,
    },
    /// `error` is `None` when Orca said that it was removed.
    NotRemoved {
        id: String,
        error: Option<OrcaError>,
    },
    NotTurnedOff {
        id: String,
        error: Option<OrcaError>,
    },
}

impl Outcome {
    fn is_finished(&self) -> bool {
        match self {
            Outcome::Removed { .. }
            | Outcome::TurnedOff(_)
            | Outcome::LeftOff(_)
            | Outcome::LeftSameName(_) => true,
            Outcome::Several(_)
            | Outcome::ChangedMeanwhile { .. }
            | Outcome::NotReread { .. }
            | Outcome::NotRemoved { .. }
            | Outcome::NotTurnedOff { .. } => false,
        }
    }
}

impl Left {
    pub fn is_finished(&self) -> bool {
        self.unrecorded.is_none() && self.outcomes.iter().all(Outcome::is_finished)
    }
}

impl<'a> UninstallPlan<'a> {
    pub fn make(registered: &'a Registered) -> Self {
        let step = |job| uninstall(job, &registered.record, &registered.automations);
        UninstallPlan {
            registered,
            jobs: Job::ALL.map(|job| (job, step(job))).to_vec(),
        }
    }

    pub fn jobs(&self) -> &[(Job, Uninstall)] {
        &self.jobs
    }

    pub fn has_changes(&self) -> bool {
        self.jobs.iter().any(|(_, planned)| {
            let acts = |step: &UninstallStep| {
                matches!(
                    step,
                    UninstallStep::Remove { .. } | UninstallStep::TurnOff(_)
                )
            };
            planned.forgets || planned.steps.iter().any(acts)
        })
    }

    /// Whether something is left for the user whatever the uninstall does.
    pub fn needs_user(&self) -> bool {
        self.jobs.iter().any(|(_, planned)| planned.needs_user)
    }

    pub fn removes(&self) -> bool {
        let mut steps = self.jobs.iter().flat_map(|(_, planned)| &planned.steps);
        steps.any(|step| matches!(step, UninstallStep::Remove { .. }))
    }
}

pub struct Uninstaller<'a> {
    pub orca: &'a dyn Orca,
    pub files: &'a Files,
}

impl Uninstaller<'_> {
    pub fn read(&self) -> Result<Registered, Unready> {
        // The settings can name the `orca` to use.
        let config = self.files.config.read().map_err(Unready::Config)?;
        Draft::new(config).map_err(Unready::Settings)?;
        let read = self.files.record.read();
        let line = read.as_ref().err().map(StoreError::line);
        let record = RecordFile::from_read(read);
        let broken = match record {
            RecordFile::Newer => return Err(Unready::Record(line)),
            RecordFile::Broken => Some(Broken(line)),
            RecordFile::Read(_) => None,
        };
        Ok(Registered {
            runtime: read_runtime(self.orca)?,
            automations: self.orca.automations().map_err(Unready::Orca)?,
            record,
            broken,
        })
    }

    pub fn apply(&self, plan: Approved<UninstallPlan>) -> Result<Vec<Left>, Halted> {
        let plan = plan.into_inner();
        let now = self.orca.automations().map_err(Halted::Orca)?;
        if has_changed(&plan.registered.record, &plan.registered.automations, &now) {
            return Err(Halted::Changed);
        }
        let before = &plan.registered.automations;
        let jobs = plan.jobs.into_iter();
        Ok(jobs
            .map(|(job, planned)| self.finish(job, planned, before))
            .collect())
    }

    fn finish(&self, job: Job, planned: Uninstall, before: &[Automation]) -> Left {
        let steps = planned.steps.into_iter();
        let outcomes = steps.map(|step| self.act(step, before)).collect();
        let mut left = Left {
            job,
            outcomes: self.still_off(outcomes),
            forgotten: false,
            unrecorded: None,
        };
        if planned.forgets && left.is_finished() {
            match self.forget(job) {
                Ok(()) => left.forgotten = true,
                Err(error) => left.unrecorded = Some(error.to_string()),
            }
        }
        left
    }

    /// Whether the kept automations are still off, before they are forgotten.
    fn still_off(&self, outcomes: Vec<Outcome>) -> Vec<Outcome> {
        let was_off = |outcome: &Outcome| matches!(outcome, Outcome::LeftOff(_));
        if !outcomes.iter().any(was_off) {
            return outcomes;
        }
        let now = self.orca.automations();
        let check = |outcome| match (outcome, &now) {
            (Outcome::LeftOff(kept) | Outcome::TurnedOff(kept), Ok(now))
                if find(now, &kept.id).is_some_and(|found| found.enabled) =>
            {
                Outcome::ChangedMeanwhile { id: kept.id }
            }
            (Outcome::LeftOff(kept), Err(error)) => Outcome::NotReread {
                id: kept.id,
                error: error.clone(),
            },
            (outcome, _) => outcome,
        };
        outcomes.into_iter().map(check).collect()
    }

    fn act(&self, step: UninstallStep, before: &[Automation]) -> Outcome {
        if let UninstallStep::Remove { id } | UninstallStep::TurnOff(Kept { id, .. }) = &step {
            let id = id.clone();
            match self.orca.automations() {
                Ok(now) if find(&now, &id) == find(before, &id) => {}
                Ok(_) => return Outcome::ChangedMeanwhile { id },
                Err(error) => return Outcome::NotReread { id, error },
            }
        }
        match step {
            UninstallStep::LeaveOff(kept) => Outcome::LeftOff(kept),
            UninstallStep::LeaveSameName(ids) => Outcome::LeftSameName(ids),
            UninstallStep::Stop(stop) => Outcome::Several(stop.into_ids()),
            UninstallStep::Remove { id } => {
                let sent = self.orca.remove(&id);
                match self.settled(sent, |listed| find(listed, &id).is_none()) {
                    Ok(()) => Outcome::Removed { id },
                    Err(error) => Outcome::NotRemoved { id, error },
                }
            }
            UninstallStep::TurnOff(kept) => {
                let id = kept.id.clone();
                let sent = self.orca.set_enabled(&id, false);
                let is_off = |listed: &[Automation]| !find(listed, &id).is_some_and(|a| a.enabled);
                match self.settled(sent, is_off) {
                    Ok(()) => Outcome::TurnedOff(kept),
                    Err(error) => Outcome::NotTurnedOff { id, error },
                }
            }
        }
    }

    /// The list tells whether a change was made, unless Orca refused it.
    fn settled(
        &self,
        sent: Result<(), OrcaError>,
        is_done: impl FnOnce(&[Automation]) -> bool,
    ) -> Result<(), Option<OrcaError>> {
        if let Err(refused @ OrcaError::Refused(_)) = sent {
            return Err(Some(refused));
        }
        let listed = self.orca.automations().map_err(Some)?;
        if is_done(&listed) {
            Ok(())
        } else {
            Err(sent.err())
        }
    }

    fn forget(&self, job: Job) -> Result<(), StoreError> {
        InstallRecord::update(&self.files.record, LOCK_WAIT, |record| record.forget(job))
    }
}

fn find<'a>(listed: &'a [Automation], id: &str) -> Option<&'a Automation> {
    listed.iter().find(|automation| automation.id == id)
}
