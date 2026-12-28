//! Decides from what was read, and changes nothing.

use super::record::{Field, InstallRecord, Registration};
use super::texts::{is_marked, texts, Difference};
use crate::config::core::key::Job;
use crate::shared::store::{StoreError, Unusable};
use crate::sources::orca::Automation;
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq)]
pub enum RecordFile {
    Read(InstallRecord),
    Broken,
    /// A newer version of this program wrote it.
    Newer,
}

impl RecordFile {
    /// `read` is what reading the document gave.
    pub fn from_read(read: Result<Option<Map<String, Value>>, StoreError>) -> Self {
        match read {
            Ok(document) => InstallRecord::from_document(document.unwrap_or_default())
                .map_or(RecordFile::Broken, RecordFile::Read),
            Err(StoreError::Unusable {
                reason: Unusable::NewerSchema { .. },
                ..
            }) => RecordFile::Newer,
            Err(_) => RecordFile::Broken,
        }
    }
}

/// Why nothing is done for a job. The user has to act first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// It carries the mark, but nothing shows that this program made it as it is.
    NotOurs(String),
    /// More than one carries the mark.
    Several(Vec<String>),
    /// They have the name without the mark.
    SameName(Vec<String>),
    BrokenRecord,
    NewerRecord,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Install<'a> {
    /// Claim it in the record first.
    Create,
    Continue(Continue<'a>),
    /// The user removed the automation with this ID.
    Gone(String),
    Stop(Stop),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Continue<'a> {
    pub automation: &'a Automation,
    /// It is not in the record yet.
    pub adopted: bool,
    pub prompt: TextStep,
    pub precheck: TextStep,
    /// After the texts.
    pub next: Next,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextStep {
    Keep,
    /// It is the current text, but the record does not say so.
    Record,
    Replace,
    /// The user changed it.
    Edited,
    /// It is neither the text before nor the one that was being written when an
    /// install was cut. Orca or the user changed it.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Take the baseline, try it, turn it on and record that.
    Arm,
    /// It is on, but nothing shows that it was tried. Take the baseline, try it
    /// and record that.
    Try,
    LeaveOn,
    /// The user turned it off.
    LeaveOff,
    /// It is off, and the user was told so after `LeaveCut` or a start without
    /// an answer. Nothing shows whether the user turned it off since.
    LeaveTold,
    /// It is off after an install that was turning it on was cut. The user may
    /// have turned it off since.
    LeaveCut,
    /// Leave it off although it was never on.
    Hold(Hold),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    TextEdited,
    /// Turn it off if it is on, for `TextStep::Unknown`.
    TextUnknown,
    /// Orca stored another text than it was sent.
    StoredDifferently,
    OtherBot,
}

impl Install<'_> {
    pub fn needs_user(&self) -> bool {
        match self {
            Install::Create | Install::Gone(_) => false,
            Install::Continue(found) => matches!(found.next, Next::Hold(_)),
            Install::Stop(_) => true,
        }
    }

    /// Whether the automation there belongs to another bot than `requested`.
    pub fn has_other_bot(&self, requested: &str) -> bool {
        match self {
            Install::Continue(found) => !belongs_to(found.automation, Some(requested)),
            _ => false,
        }
    }
}

/// `chosen` is the ID of the bot, when one could be chosen.
pub fn install<'a>(
    job: Job,
    record: &RecordFile,
    listed: &'a [Automation],
    chosen: Option<&str>,
) -> Install<'a> {
    let record = match record {
        RecordFile::Read(record) => record,
        RecordFile::Broken => return Install::Stop(Stop::BrokenRecord),
        RecordFile::Newer => return Install::Stop(Stop::NewerRecord),
    };
    let entry = record.entry(job);
    if let Some(registration) = entry.and_then(|entry| entry.registration()) {
        return match with_id(listed, registration.id()) {
            Some(automation) => Install::Continue(go_on(job, automation, registration, chosen)),
            None => Install::Gone(registration.id().to_string()),
        };
    }
    match Unregistered::find(job, listed) {
        Unregistered::Nowhere => Install::Create,
        Unregistered::SameName(ids) => Install::Stop(Stop::SameName(ids)),
        Unregistered::Several(ids) => Install::Stop(Stop::Several(ids)),
        Unregistered::Marked(automation) => {
            if entry.is_none() || difference(job, automation) == Difference::Changed {
                return Install::Stop(Stop::NotOurs(automation.id.clone()));
            }
            Install::Continue(Continue {
                automation,
                adopted: true,
                prompt: TextStep::Keep,
                precheck: TextStep::Keep,
                next: first_arming(automation, chosen),
            })
        }
    }
}

/// The other automations that carry the mark of a job whose own one is known.
/// The user made them.
pub fn copies<'a>(job: Job, record: &RecordFile, listed: &'a [Automation]) -> Vec<&'a Automation> {
    let RecordFile::Read(record) = record else {
        return Vec::new();
    };
    let Some(own) = record.entry(job).and_then(|entry| entry.registration()) else {
        return Vec::new();
    };
    let others = listed.iter().filter(|found| found.id != own.id());
    others
        .filter(|found| is_marked(&found.prompt, job))
        .collect()
}

fn go_on<'a>(
    job: Job,
    automation: &'a Automation,
    registration: &Registration,
    chosen: Option<&str>,
) -> Continue<'a> {
    let step = |field, difference| {
        let holds = registration.holds(field, automation);
        let replacing = registration.is_replacing(field);
        match (difference, holds, replacing) {
            (Difference::Changed, true, _) => TextStep::Replace,
            (Difference::Changed, false, true) => TextStep::Unknown,
            (Difference::Changed, false, false) => TextStep::Edited,
            (_, true, false) => TextStep::Keep,
            (_, _, _) => TextStep::Record,
        }
    };
    let texts = texts(job);
    let prompt = step(Field::Prompt, texts.prompt_difference(&automation.prompt));
    let precheck = step(
        Field::Precheck,
        texts.precheck_difference(automation.precheck.as_ref()),
    );
    let edited = [prompt, precheck].contains(&TextStep::Edited);
    let unknown = [prompt, precheck].contains(&TextStep::Unknown);
    let next = match (registration.is_armed(), automation.enabled) {
        _ if unknown => Next::Hold(Hold::TextUnknown),
        (true, true) => Next::LeaveOn,
        (true, false) => Next::LeaveOff,
        (false, false) if registration.is_left_to_user() => Next::LeaveTold,
        (false, false) if registration.is_arming() => Next::LeaveCut,
        (false, false) if edited => Next::Hold(Hold::TextEdited),
        (false, _) => first_arming(automation, chosen),
    };
    Continue {
        automation,
        adopted: false,
        prompt,
        precheck,
        next,
    }
}

fn first_arming(automation: &Automation, chosen: Option<&str>) -> Next {
    if automation.enabled {
        Next::Try
    } else if belongs_to(automation, chosen) {
        Next::Arm
    } else {
        Next::Hold(Hold::OtherBot)
    }
}

fn belongs_to(automation: &Automation, chosen: Option<&str>) -> bool {
    let bot = automation.bot.as_ref().map(|bot| bot.id.as_str());
    chosen.is_some() && bot == chosen
}

/// How the stored texts differ from the current ones.
pub fn difference(job: Job, automation: &Automation) -> Difference {
    let texts = texts(job);
    let prompt = texts.prompt_difference(&automation.prompt);
    prompt.max(texts.precheck_difference(automation.precheck.as_ref()))
}

/// What the list shows after a call to create the automation of a job, which
/// was not there before.
#[derive(Debug, Clone, PartialEq)]
pub enum Created<'a> {
    /// To be recorded, also when `hold` tells why it cannot be armed.
    Stored {
        automation: &'a Automation,
        difference: Difference,
        hold: Option<Hold>,
    },
    /// It was sent as disabled.
    AlreadyOn(&'a Automation),
    Missing,
    /// They have the name, but Orca did not store the mark.
    MarkLost(Vec<String>),
    Several(Vec<String>),
}

pub fn created<'a>(job: Job, listed: &'a [Automation], chosen: Option<&str>) -> Created<'a> {
    match Unregistered::find(job, listed) {
        Unregistered::Nowhere => Created::Missing,
        Unregistered::SameName(ids) => Created::MarkLost(ids),
        Unregistered::Several(ids) => Created::Several(ids),
        Unregistered::Marked(automation) if automation.enabled => Created::AlreadyOn(automation),
        Unregistered::Marked(automation) => {
            let difference = difference(job, automation);
            let hold = if difference == Difference::Changed {
                Some(Hold::StoredDifferently)
            } else {
                (!belongs_to(automation, chosen)).then_some(Hold::OtherBot)
            };
            Created::Stored {
                automation,
                difference,
                hold,
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uninstall {
    pub step: UninstallStep,
    /// The entry leaves the record after the step.
    pub forgets: bool,
    pub needs_user: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UninstallStep {
    Nothing,
    Remove {
        id: String,
    },
    TurnOff {
        id: String,
        why: Why,
    },
    /// It is off already.
    LeaveOff {
        id: String,
        why: Why,
    },
    /// They have the name without the mark.
    LeaveSameName(Vec<String>),
    Stop(Stop),
}

/// Why an automation is not removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// The record does not show whether the user changed it.
    Unrecorded,
    Changed(Vec<Field>),
}

pub fn uninstall(job: Job, record: &RecordFile, listed: &[Automation]) -> Uninstall {
    let (record, broken) = match record {
        RecordFile::Read(record) => (Some(record), false),
        RecordFile::Broken => (None, true),
        RecordFile::Newer => return Uninstall::stopped(Stop::NewerRecord),
    };
    let entry = record.and_then(|record| record.entry(job));
    let step = match entry.and_then(|entry| entry.registration()) {
        Some(registration) => match with_id(listed, registration.id()) {
            None => UninstallStep::Nothing,
            Some(automation) if registration.is_untouched(automation) => UninstallStep::Remove {
                id: automation.id.clone(),
            },
            Some(automation) => match registration.changed(automation) {
                changed if changed.is_empty() => keep_off(automation, Why::Unrecorded),
                changed => keep_off(automation, Why::Changed(changed)),
            },
        },
        None => match Unregistered::find(job, listed) {
            Unregistered::Nowhere => UninstallStep::Nothing,
            Unregistered::SameName(ids) => UninstallStep::LeaveSameName(ids),
            Unregistered::Several(ids) => return Uninstall::stopped(Stop::Several(ids)),
            Unregistered::Marked(automation) => keep_off(automation, Why::Unrecorded),
        },
    };
    Uninstall {
        step,
        forgets: entry.is_some(),
        needs_user: broken,
    }
}

impl Uninstall {
    fn stopped(stop: Stop) -> Self {
        Uninstall {
            step: UninstallStep::Stop(stop),
            forgets: false,
            needs_user: true,
        }
    }
}

fn keep_off(automation: &Automation, why: Why) -> UninstallStep {
    let id = automation.id.clone();
    if automation.enabled {
        UninstallStep::TurnOff { id, why }
    } else {
        UninstallStep::LeaveOff { id, why }
    }
}

fn with_id<'a>(listed: &'a [Automation], id: &str) -> Option<&'a Automation> {
    listed.iter().find(|automation| automation.id == id)
}

/// What the list shows for a job without a known ID.
enum Unregistered<'a> {
    Nowhere,
    Marked(&'a Automation),
    Several(Vec<String>),
    SameName(Vec<String>),
}

impl<'a> Unregistered<'a> {
    fn find(job: Job, listed: &'a [Automation]) -> Self {
        let ids = |found: &[&Automation]| found.iter().map(|found| found.id.clone()).collect();
        let marked: Vec<_> = listed
            .iter()
            .filter(|automation| is_marked(&automation.prompt, job))
            .collect();
        match marked.as_slice() {
            [] => {}
            [one] => return Unregistered::Marked(one),
            several => return Unregistered::Several(ids(several)),
        }
        let named: Vec<_> = listed
            .iter()
            .filter(|automation| automation.name == texts(job).name)
            .collect();
        if named.is_empty() {
            Unregistered::Nowhere
        } else {
            Unregistered::SameName(ids(&named))
        }
    }
}
