//! Plans an install from what was read, and does what was approved.

use super::bots::Bots;
use super::facts::{Facts, Files};
use super::outside::{Action, End, Outside};
use super::plan::{
    copies, created, install, Continue, Created, Hold, Install, Next, RecordFile, TextStep,
};
use super::record::{Entry, Field, InstallRecord, Registration};
use super::report::{Blocked, Event, JobReport};
use super::texts::{is_marked, texts, Difference};
use crate::config::core::checks::Rule;
use crate::config::core::draft::Draft;
use crate::config::core::key::{Job, Key};
use crate::config::core::settings::{Problem, Refusal, Settings};
use crate::shared::store::{StoreError, LOCK_WAIT};
use crate::sources::orca::{
    Automation, Bot, ContentChange, NewAutomation, OrcaError, Precheck, PRECHECK_TIMEOUT_SECONDS,
};
use serde_json::Map;
use std::path::PathBuf;

/// What the user said, and where the programs were found.
#[derive(Default)]
pub struct Choices<'a> {
    /// From the arguments. It is compared with the bots of all automations.
    pub requested: Option<&'a Bot>,
    /// The answer to a question, for the jobs without a settled bot.
    pub answered: Option<&'a Bot>,
    pub repos: Vec<String>,
    pub gh: Option<PathBuf>,
    pub orca: Option<PathBuf>,
}

pub struct Plan<'a> {
    facts: &'a Facts,
    config: Draft,
    settings: Settings,
    changes: Vec<(Key, Vec<String>)>,
    jobs: Vec<JobPlan<'a>>,
}

pub struct JobPlan<'a> {
    pub job: Job,
    pub install: Install<'a>,
    /// `None` when none is needed or none could be chosen.
    pub bot: Option<&'a Bot>,
    pub undecided: bool,
    pub blocked: Option<Blocked>,
    other_bot: bool,
    reads_issues: bool,
    lacks_baseline: bool,
    /// Marks the issues of repos without a baseline for an automation that is
    /// not turned on here, which would mark them too.
    baseline: bool,
    copies: Vec<&'a Automation>,
    paused_bot: Option<&'a Bot>,
}

/// Why no plan could be made from the choices.
#[derive(Debug)]
pub enum Unplannable {
    Settings(Vec<Problem>),
    Refused(Refusal),
}

impl From<Vec<Problem>> for Unplannable {
    fn from(problems: Vec<Problem>) -> Self {
        Unplannable::Settings(problems)
    }
}

impl From<Refusal> for Unplannable {
    fn from(refusal: Refusal) -> Self {
        Unplannable::Refused(refusal)
    }
}

/// Whether an automation of the job is still to be turned on, by a bot that has
/// to be chosen.
fn needs_bot(install: &Install) -> bool {
    match install {
        Install::Create => true,
        Install::Continue(found) => {
            matches!(found.next, Next::Arm | Next::Hold(Hold::OtherBot))
        }
        Install::Gone(_) | Install::Stop(_) => false,
    }
}

/// The bot of an automation that the user did not turn off, if it is paused.
fn paused_bot<'a>(facts: &'a Facts, install: &Install, chosen: Option<&Bot>) -> Option<&'a Bot> {
    let id = match install {
        Install::Create => &chosen?.id,
        Install::Continue(found) if !matches!(found.next, Next::LeaveOff | Next::LeaveTold) => {
            &found.automation.bot.as_ref()?.id
        }
        Install::Continue(_) | Install::Gone(_) | Install::Stop(_) => return None,
    };
    let mut paused = facts.bots.iter().filter(|bot| bot.paused);
    paused.find(|bot| bot.id == *id)
}

impl Facts {
    /// The jobs that wait for a bot which neither `requested` nor the settings
    /// give.
    pub fn undecided(&self, requested: Option<&Bot>) -> Result<Vec<Job>, Vec<Problem>> {
        let settings = self.config.settings()?;
        let jobs = Job::ALL.into_iter().filter(|job| {
            let found = install(*job, &self.record, &self.automations, None);
            needs_bot(&found) && self.settled(*job, &settings, requested).is_none()
        });
        Ok(jobs.collect())
    }

    /// Whether an automation waits for a repo to be chosen.
    pub fn needs_repos(&self) -> Result<bool, Vec<Problem>> {
        let settings = self.config.settings()?;
        let waits = |job| {
            let found = install(job, &self.record, &self.automations, None);
            needs_bot(&found) && settings.rules(job).contains(&Rule::NewIssue)
        };
        Ok(settings.values(Key::Repos).is_empty() && Job::ALL.into_iter().any(waits))
    }

    fn settled<'a>(
        &'a self,
        job: Job,
        settings: &Settings,
        requested: Option<&'a Bot>,
    ) -> Option<&'a Bot> {
        let configured = settings.values(Key::Bot(job));
        Bots(&self.bots).settled(requested, configured.first().map(String::as_str))
    }

    /// The names of the enabled automations that this program does not know.
    pub fn others(&self) -> Vec<&str> {
        let RecordFile::Read(record) = &self.record else {
            return Vec::new();
        };
        let ours = |automation: &Automation| {
            Job::ALL.into_iter().any(|job| {
                let registration = record.entry(job).and_then(|entry| entry.registration());
                is_marked(&automation.prompt, job)
                    || registration.is_some_and(|known| known.id() == automation.id)
            })
        };
        let enabled = self.automations.iter().filter(|found| found.enabled);
        enabled
            .filter(|found| !ours(found))
            .map(|found| found.name.as_str())
            .collect()
    }
}

impl<'a> Plan<'a> {
    pub fn make(facts: &'a Facts, choices: Choices<'a>) -> Result<Self, Unplannable> {
        let before = facts.config.settings()?;
        let mut changes = Vec::new();

        let mut repos = before.values(Key::Repos);
        let had = repos.len();
        for repo in choices.repos {
            if !repos.iter().any(|known| known.eq_ignore_ascii_case(&repo)) {
                repos.push(repo);
            }
        }
        if repos.len() > had {
            changes.push((Key::Repos, repos));
        }
        let account = facts.login.as_ref().ok().cloned();
        let found = |path: Option<PathBuf>| path?.into_os_string().into_string().ok();
        for (key, value) in [
            (Key::Account, account),
            (Key::GhPath, found(choices.gh)),
            (Key::OrcaPath, found(choices.orca)),
        ] {
            let value = value.map(|value| vec![value]);
            let value = value.filter(|value| key.validate(value).is_ok());
            if let (Some(value), None) = (value, before.get(key)) {
                changes.push((key, value));
            }
        }

        let mut config = facts.config.clone();
        for (key, values) in &changes {
            config.set(*key, values)?;
        }
        let with_repos = config.settings()?;
        let mut jobs = Vec::new();
        for job in Job::ALL {
            let bot = facts.settled(job, &before, choices.requested);
            let bot = bot.or(choices.answered);
            let plan = JobPlan::make(facts, job, bot, &choices.requested, &with_repos);
            if let (Install::Create, Some(bot)) = (&plan.install, plan.bot) {
                let id = vec![bot.id.clone()];
                if before.values(Key::Bot(job)) != id {
                    config.set(Key::Bot(job), &id)?;
                    changes.push((Key::Bot(job), id));
                }
            }
            jobs.push(plan);
        }
        Ok(Plan {
            facts,
            settings: config.settings()?,
            config,
            changes,
            jobs,
        })
    }

    pub fn facts(&self) -> &'a Facts {
        self.facts
    }

    /// The settings after the change.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn changes(&self) -> &[(Key, Vec<String>)] {
        &self.changes
    }

    pub fn jobs(&self) -> &[JobPlan<'a>] {
        &self.jobs
    }

    pub fn has_changes(&self) -> bool {
        !self.changes.is_empty() || self.jobs.iter().any(JobPlan::has_changes)
    }

    /// What there is to tell without changing anything.
    pub fn standing(&self) -> Vec<JobReport> {
        self.jobs.iter().map(JobPlan::standing).collect()
    }
}

impl<'a> JobPlan<'a> {
    fn make(
        facts: &'a Facts,
        job: Job,
        bot: Option<&'a Bot>,
        requested: &Option<&Bot>,
        settings: &Settings,
    ) -> Self {
        let id = bot.map(|bot| bot.id.as_str());
        let install = install(job, &facts.record, &facts.automations, id);
        let needs_bot = needs_bot(&install);
        let reads_issues = settings.rules(job).contains(&Rule::NewIssue);
        let blocked = match &facts.login {
            _ if !(needs_bot && reads_issues) => None,
            _ if settings.values(Key::Repos).is_empty() => Some(Blocked::NoRepos),
            Err(error) => Some(Blocked::GitHub(error.clone())),
            Ok(_) => None,
        };
        let lacks_baseline = facts.lacks_baseline(job, settings);
        JobPlan {
            job,
            bot: bot.filter(|_| needs_bot),
            undecided: needs_bot && bot.is_none(),
            blocked,
            other_bot: requested.is_some_and(|bot| install.has_other_bot(&bot.id)),
            reads_issues,
            baseline: reads_issues
                && !needs_bot
                && !matches!(install, Install::Gone(_))
                && lacks_baseline,
            lacks_baseline,
            paused_bot: paused_bot(facts, &install, bot),
            install,
            copies: copies(job, &facts.record, &facts.automations),
        }
    }

    pub fn arms(&self) -> bool {
        let waits = match &self.install {
            Install::Create => true,
            Install::Continue(found) => found.next == Next::Arm,
            _ => false,
        };
        waits && !self.undecided && self.blocked.is_none()
    }

    /// Whether an automation that is on is tested.
    pub fn tries(&self) -> bool {
        matches!(&self.install, Install::Continue(found) if found.next == Next::Try)
    }

    /// Whether issues that are there now are marked as seen. A baseline is also
    /// taken when every repo has one, and then marks none.
    pub fn marks_issues(&self) -> bool {
        self.lacks_baseline && (self.baseline || self.arms() && self.reads_issues)
    }

    pub fn has_changes(&self) -> bool {
        let found = match &self.install {
            Install::Create => true,
            Install::Continue(found) => {
                let kept = |step| matches!(step, TextStep::Keep | TextStep::Edited);
                found.adopted || !kept(found.prompt) || !kept(found.precheck)
            }
            Install::Gone(_) | Install::Stop(_) => false,
        };
        found || self.arms() || self.tries() || self.baseline
    }

    pub fn standing(&self) -> JobReport {
        let mut events = Vec::new();
        let mut enabled = None;
        match &self.install {
            Install::Create => {}
            Install::Gone(id) => events.push(Event::Gone(id.clone())),
            Install::Stop(stop) => events.push(Event::Stopped(stop.clone())),
            Install::Continue(found) => {
                enabled = Some(found.automation.enabled);
                let edited = [found.prompt, found.precheck].contains(&TextStep::Edited);
                if edited && found.next != Next::Hold(Hold::TextEdited) {
                    events.push(Event::TextEdited);
                }
                match found.next {
                    Next::LeaveOff => events.push(Event::LeftOff),
                    Next::LeaveTold => events.push(Event::LeftTold),
                    Next::LeaveCut => events.push(Event::LeftCut(found.automation.id.clone())),
                    Next::Hold(Hold::TextEdited) => events.push(Event::HeldForText),
                    Next::Hold(Hold::OtherBot) if !self.undecided => {
                        events.push(Event::OtherBot { held: true });
                    }
                    _ => {}
                }
                if self.other_bot && found.next != Next::Hold(Hold::OtherBot) {
                    events.push(Event::OtherBot { held: false });
                }
            }
        }
        events.extend(self.blocked.clone().map(Event::Blocked));
        events.extend(self.paused_bot.cloned().map(Event::BotPaused));
        events.extend(self.copies.iter().map(|copy| Event::Copy {
            id: copy.id.clone(),
            name: copy.name.clone(),
            enabled: copy.enabled,
        }));
        JobReport {
            job: self.job,
            enabled,
            events,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
}

/// Something the user agreed to.
///
/// ```compile_fail
/// use atelier::ade::core::install::Approved;
/// let approved = Approved(1);
/// ```
pub struct Approved<T>(T);

impl<T> Approved<T> {
    pub fn by(answer: Answer, shown: T) -> Option<Self> {
        (answer == Answer::Yes).then_some(Approved(shown))
    }

    pub(super) fn into_inner(self) -> T {
        self.0
    }
}

/// Why nothing was changed.
#[derive(Debug)]
pub enum Halted {
    Orca(OrcaError),
    /// The automations are not the ones that the plan was made from.
    Changed,
    Config(StoreError),
}

#[derive(Debug)]
pub struct Applied {
    pub jobs: Vec<JobReport>,
    /// Why the settings, already in place, may not outlast a power failure.
    pub unsynced: Option<std::io::Error>,
}

pub struct Installer<'a> {
    pub outside: &'a Outside<'a>,
    pub files: &'a Files,
}

impl Installer<'_> {
    pub fn apply(&self, plan: Approved<Plan>) -> Result<Applied, Halted> {
        let plan = plan.into_inner();
        let now = self.outside.orca.automations().map_err(Halted::Orca)?;
        if !same_automations(&now, &plan.facts.automations) {
            return Err(Halted::Changed);
        }
        let config = &self.files.config;
        plan.config.check(config).map_err(Halted::Config)?;
        let mut unsynced = None;
        if plan.config.is_changed() {
            let saved = plan.config.save(config);
            unsynced = saved.map_err(Halted::Config)?.unsynced;
        }
        let jobs = plan.jobs.iter().map(|job| {
            let mut work = Work {
                installer: self,
                plan: job,
                report: job.standing(),
            };
            let _ = work.run();
            work.report
        });
        Ok(Applied {
            jobs: jobs.collect(),
            unsynced,
        })
    }

    /// Records what the user has read in `reports`.
    pub fn told(&self, reports: &[JobReport]) -> Result<(), StoreError> {
        let left = reports.iter().filter(|report| {
            let mut events = report.events.iter();
            events.any(Event::leaves_to_user)
        });
        let at = self.outside.clock.now();
        for report in left {
            InstallRecord::update(&self.files.record, LOCK_WAIT, |record| {
                let entry = record.entry_mut(report.job);
                if let Some(registration) = entry.and_then(|entry| entry.registration_mut()) {
                    registration.leave_to_user(at);
                }
            })?;
        }
        Ok(())
    }
}

/// Whether nothing was changed in between. The order does not matter.
pub(super) fn same_automations(one: &[Automation], other: &[Automation]) -> bool {
    sorted(one) == sorted(other)
}

/// What this program compares again before it changes an automation.
fn is_as(expected: &Automation, now: &Automation) -> bool {
    let fields = [Field::Prompt, Field::Precheck, Field::Bot];
    expected.enabled == now.enabled && fields.iter().all(|field| field.is_same(expected, now))
}

fn sorted(automations: &[Automation]) -> Vec<&Automation> {
    let mut sorted: Vec<_> = automations.iter().collect();
    sorted.sort_by(|one, other| one.id.cmp(&other.id));
    sorted
}

/// The work on one job is over, and the report says why.
struct Ended;

struct Work<'a> {
    installer: &'a Installer<'a>,
    plan: &'a JobPlan<'a>,
    report: JobReport,
}

impl Work<'_> {
    fn run(&mut self) -> Result<(), Ended> {
        let marked = !self.plan.baseline || self.baseline().is_ok();
        match (&self.plan.install, self.plan.bot) {
            (Install::Create, Some(bot)) => self.create(bot),
            (Install::Continue(found), _) => self.go_on(found, marked),
            (Install::Create, None) | (Install::Gone(_) | Install::Stop(_), _) => Ok(()),
        }
    }

    fn tell(&mut self, event: Event) {
        self.report.events.push(event);
    }

    fn end<T>(&mut self, event: Event) -> Result<T, Ended> {
        self.tell(event);
        Err(Ended)
    }

    fn record(&mut self, change: impl FnOnce(&mut InstallRecord)) -> Result<(), Ended> {
        let updated = InstallRecord::update(&self.installer.files.record, LOCK_WAIT, change);
        updated.or_else(|error| self.end(Event::Unrecorded(error.to_string())))
    }

    fn registered(&mut self, change: impl FnOnce(&mut Registration)) -> Result<(), Ended> {
        self.entry(|entry| {
            if let Some(registration) = entry.registration_mut() {
                change(registration);
            }
        })
    }

    fn entry(&mut self, change: impl FnOnce(&mut Entry)) -> Result<(), Ended> {
        let job = self.plan.job;
        self.record(|record| {
            if let Some(entry) = record.entry_mut(job) {
                change(entry);
            }
        })
    }

    fn register(&mut self, stored: &Automation) -> Result<(), Ended> {
        self.entry(|entry| entry.register(stored))
    }

    fn adopt(&mut self, stored: &Automation) -> Result<(), Ended> {
        self.entry(|entry| entry.adopt(stored))
    }

    fn create(&mut self, bot: &Bot) -> Result<(), Ended> {
        let job = self.plan.job;
        let orca = self.installer.outside.orca;
        let at = self.installer.outside.clock.now();
        self.record(|record| record.claim(job, at))?;

        let texts = texts(job);
        let new = NewAutomation {
            name: texts.name,
            schedule: texts.schedule,
            prompt: texts.prompt,
            bot: &bot.id,
            precheck: texts.precheck,
        };
        let lost = match orca.create(&new) {
            Ok(()) => None,
            Err(OrcaError::Refused(reason)) => {
                let bot = bot.id.clone();
                return self.end(Event::CreateRefused { reason, bot });
            }
            Err(error) => Some(error),
        };
        let listed = match orca.automations() {
            Ok(listed) => listed,
            Err(error) => return self.end(Event::CreateUnknown(error)),
        };
        match created(job, &listed, Some(&bot.id)) {
            Created::Missing => self.end(Event::NotCreated(lost)),
            Created::MarkLost(ids) => self.end(Event::MarkLost(ids)),
            Created::Several(ids) => self.end(Event::SeveralCreated(ids)),
            Created::AlreadyOn(stored) => {
                self.report.enabled = Some(true);
                self.tell(Event::CreatedOn);
                let recorded = self.register(stored);
                self.turn_off(&stored.id)?;
                recorded
            }
            Created::Stored {
                automation,
                difference,
                hold,
            } => {
                self.report.enabled = Some(false);
                self.tell(Event::Created);
                self.register(automation)?;
                if difference == Difference::Tolerated {
                    self.tell(Event::Tidied);
                }
                match hold {
                    Some(Hold::OtherBot) => self.end(Event::OtherBot { held: true }),
                    Some(_) => self.end(Event::StoredDifferently(automation.id.clone())),
                    None if self.plan.arms() => self.arm(automation),
                    None => Ok(()),
                }
            }
        }
    }

    /// `marked` is false when a baseline is still missing.
    fn go_on(&mut self, found: &Continue, marked: bool) -> Result<(), Ended> {
        let automation = found.automation;
        if found.adopted {
            self.adopt(automation)?;
        }
        let steps = [
            (Field::Prompt, found.prompt),
            (Field::Precheck, found.precheck),
        ];
        let with = |wanted| {
            let fields = steps.into_iter().filter(move |(_, step)| *step == wanted);
            fields.map(|(field, _)| field).collect::<Vec<_>>()
        };
        let unknown = with(TextStep::Unknown);
        if !unknown.is_empty() {
            return self.give_up(automation, &unknown);
        }
        let recorded = with(TextStep::Record);
        if !recorded.is_empty() {
            self.registered(|registration| {
                for field in recorded {
                    registration.record(field, automation);
                }
            })?;
        }
        let automation = self.replace(automation, &with(TextStep::Replace))?;
        match found.next {
            Next::Try => {
                self.begin_arming()?;
                if !marked || self.trial().is_err() {
                    return self.end(Event::LeftUntried);
                }
                self.reread(&automation)?;
                self.tell(Event::Tried);
                self.record_armed()
            }
            Next::Arm if self.plan.arms() => self.arm(&automation),
            _ => Ok(()),
        }
    }

    /// The one with the ID of `expected` as it is now, if it is still as
    /// expected.
    fn reread(&mut self, expected: &Automation) -> Result<Automation, Ended> {
        let listed = match self.installer.outside.orca.automations() {
            Ok(listed) => listed,
            Err(error) => return self.end(Event::NotReread(error)),
        };
        let now = self.find(listed, &expected.id)?;
        self.report.enabled = Some(now.enabled);
        if is_as(expected, &now) {
            Ok(now)
        } else {
            self.end(Event::ChangedMeanwhile)
        }
    }

    fn find(&mut self, listed: Vec<Automation>, id: &str) -> Result<Automation, Ended> {
        let found = listed.into_iter().find(|now| now.id == id);
        if let Some(found) = found {
            return Ok(found);
        }
        self.report.enabled = None;
        self.end(Event::Vanished(id.to_string()))
    }

    /// The text may be the user's own, so it stays, and only this once.
    fn give_up(&mut self, planned: &Automation, unknown: &[Field]) -> Result<(), Ended> {
        let was_on = self.reread(planned)?.enabled;
        if was_on {
            self.registered(Registration::disarm)?;
            self.turn_off(&planned.id)?;
        }
        self.registered(|registration| {
            for field in unknown {
                registration.end_replacing(*field);
            }
        })?;
        self.end(Event::TextUnexplained(planned.id.clone()))
    }

    /// Gives what is stored after that. Whether it is on, and its bot, are as
    /// they were planned.
    fn replace(&mut self, planned: &Automation, fields: &[Field]) -> Result<Automation, Ended> {
        let texts = texts(self.plan.job);
        let (prompt, precheck) = (texts.prompt, texts.precheck);
        let change = match fields {
            [] => return Ok(planned.clone()),
            [Field::Prompt] => ContentChange::Prompt(prompt),
            [Field::Precheck] => ContentChange::Precheck(precheck),
            _ => ContentChange::Both { prompt, precheck },
        };
        let before = self.reread(planned)?;
        let sent = Automation {
            prompt: prompt.to_string(),
            precheck: Some(Precheck {
                command: precheck.to_string(),
                timeout_seconds: PRECHECK_TIMEOUT_SECONDS,
                others: Map::new(),
            }),
            ..before.clone()
        };
        self.registered(|registration| {
            for field in fields {
                registration.begin_replacing(*field, &sent);
            }
        })?;
        let orca = self.installer.outside.orca;
        let lost = orca.set_content(&before.id, change).err();
        let listed = match orca.automations() {
            Ok(listed) => listed,
            Err(error) => return self.end(Event::TextUnknown(lost.unwrap_or(error))),
        };
        let now = self.find(listed, &before.id)?;
        self.report.enabled = Some(now.enabled);

        let difference = |field: &Field| match field {
            Field::Prompt => texts.prompt_difference(&now.prompt),
            _ => texts.precheck_difference(now.precheck.as_ref()),
        };
        let (kept, stored): (Vec<Field>, Vec<Field>) = fields
            .iter()
            .partition(|field| field.is_same(&before, &now));
        let (unknown, stored): (Vec<Field>, Vec<Field>) =
            (stored.iter()).partition(|field| difference(field) == Difference::Changed);
        let distorted = !unknown.is_empty();
        // It may still be on its way.
        let late = matches!(&lost, Some(error) if !matches!(error, OrcaError::Refused(_)));
        if !kept.is_empty() {
            self.tell(Event::TextNotReplaced(lost));
        }
        if distorted {
            self.tell(Event::TextUnexplained(now.id.clone()));
            if now.enabled {
                let recorded = self.registered(Registration::disarm);
                self.turn_off(&now.id)?;
                recorded?;
            }
        }
        self.registered(|registration| {
            for field in &stored {
                registration.record(*field, &now);
            }
            for field in kept.iter().filter(|_| !late).chain(&unknown) {
                registration.end_replacing(*field);
            }
        })?;
        if distorted || !kept.is_empty() {
            return Err(Ended);
        }
        self.tell(Event::TextReplaced);
        if stored.iter().map(difference).max() == Some(Difference::Tolerated) {
            self.tell(Event::Tidied);
        }
        Ok(Automation {
            enabled: before.enabled,
            bot: before.bot,
            ..now
        })
    }

    fn turn_off(&mut self, id: &str) -> Result<(), Ended> {
        let orca = self.installer.outside.orca;
        let _ = orca.set_enabled(id, false);
        let listed = orca.automations().unwrap_or_default();
        match listed.iter().find(|now| now.id == id) {
            Some(now) if !now.enabled => {
                self.report.enabled = Some(false);
                Ok(())
            }
            _ => self.end(Event::NotTurnedOff(id.to_string())),
        }
    }

    fn baseline(&mut self) -> Result<(), Ended> {
        let program = self.installer.outside.program;
        match program.check(Action::Baseline, self.plan.job) {
            End::Exited {
                code: Some(0),
                stdout,
                stderr,
            } => {
                if self.plan.marks_issues() {
                    self.tell(Event::Baselined);
                }
                self.pass_on(Action::Baseline, stdout + &stderr);
                Ok(())
            }
            end => self.end(Event::BaselineFailed(end)),
        }
    }

    /// It can tell about work that it dropped with a repo.
    fn pass_on(&mut self, action: Action, said: String) {
        if !said.trim().is_empty() {
            self.tell(Event::CheckSaid(action, said));
        }
    }

    fn trial(&mut self) -> Result<(), Ended> {
        let program = self.installer.outside.program;
        match program.check(Action::Run, self.plan.job) {
            End::Exited {
                code: Some(0 | 1),
                stderr,
                ..
            } => {
                self.pass_on(Action::Run, stderr);
                Ok(())
            }
            end => self.end(Event::TrialFailed(end)),
        }
    }

    fn arm(&mut self, stored: &Automation) -> Result<(), Ended> {
        if self.plan.reads_issues {
            self.baseline()?;
        }
        self.trial()?;
        let off = self.reread(stored)?;
        let outside = self.installer.outside;
        self.begin_arming()?;
        let lost = outside.orca.set_enabled(&off.id, true).err();
        let listed = match outside.orca.automations() {
            Ok(listed) => listed,
            Err(error) => {
                self.report.enabled = None;
                return self.end(Event::TurnOnUnknown(lost.unwrap_or(error)));
            }
        };
        let now = self.find(listed, &off.id)?;
        self.report.enabled = Some(now.enabled);
        if !now.enabled {
            if !matches!(lost, Some(OrcaError::Refused(_))) {
                let id = off.id;
                return self.end(Event::StartUnanswered { id, error: lost });
            }
            self.tell(Event::NotTurnedOn(lost));
            self.registered(Registration::disarm)?;
            return Err(Ended);
        }
        let on = Automation {
            enabled: true,
            ..off
        };
        if !is_as(&on, &now) {
            return self.end(Event::ChangedMeanwhile);
        }
        self.tell(Event::TurnedOn);
        self.record_armed()
    }

    fn begin_arming(&mut self) -> Result<(), Ended> {
        let at = self.installer.outside.clock.now();
        self.registered(|registration| registration.begin_arming(at))
    }

    fn record_armed(&mut self) -> Result<(), Ended> {
        let at = self.installer.outside.clock.now();
        self.registered(|registration| registration.arm(at))
    }
}
