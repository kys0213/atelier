use super::outside::Outside;
use super::plan::RecordFile;
use crate::check::core::engine::Ledger;
use crate::check::core::rules::new_issue::has_baseline;
use crate::config::core::draft::Draft;
use crate::config::core::key::{Job, Key};
use crate::config::core::settings::{Problem, Settings, SCHEMA as CONFIG_SCHEMA};
use crate::shared::store::{AtelierHome, Document, StoreError};
use crate::sources::gh::GhError;
use crate::sources::orca::{Automation, Bot, Orca, OrcaError, Runtime};

const RECORD_SCHEMA: u64 = 1;

pub struct Files {
    pub config: Document,
    pub record: Document,
    pub ledgers: [(Job, Document); Job::ALL.len()],
}

impl Files {
    pub fn of(home: &AtelierHome) -> Self {
        Files {
            config: home.document("config.json", CONFIG_SCHEMA),
            record: home.document("install.json", RECORD_SCHEMA),
            ledgers: Job::ALL.map(|job| (job, Ledger::file(home, job))),
        }
    }
}

/// What an install is planned from.
pub struct Facts {
    pub runtime: Runtime,
    pub bots: Vec<Bot>,
    pub automations: Vec<Automation>,
    pub login: Result<String, GhError>,
    pub config: Draft,
    pub record: RecordFile,
    /// The ones that can be read.
    ledgers: Vec<(Job, Ledger)>,
}

/// Why nothing can be planned.
#[derive(Debug)]
pub enum Unready {
    NotInstalled,
    Orca(OrcaError),
    OrcaOff,
    Config(StoreError),
    Settings(Vec<Problem>),
    /// The install record. Holds the line for the user, unless only the form of
    /// an entry is wrong.
    Record(Option<String>),
}

impl Facts {
    pub fn read(outside: &Outside, files: &Files) -> Result<Self, Unready> {
        let config = files.config.read().map_err(Unready::Config)?;
        let config = Draft::new(config).map_err(Unready::Settings)?;
        let record = read_record(&files.record)?;
        if !outside.program.is_installed() {
            return Err(Unready::NotInstalled);
        }
        Ok(Facts {
            runtime: read_runtime(outside.orca)?,
            bots: outside.orca.bots().map_err(Unready::Orca)?,
            automations: outside.orca.automations().map_err(Unready::Orca)?,
            login: outside.accounts.login(),
            config,
            record,
            ledgers: files.ledgers.iter().filter_map(read_ledger).collect(),
        })
    }

    /// Whether a repo of the settings has no baseline for the job.
    pub fn lacks_baseline(&self, job: Job, settings: &Settings) -> bool {
        let mut ledgers = self.ledgers.iter();
        let ledger = ledgers.find(|(own, _)| *own == job);
        lacks_baseline(ledger.map(|(_, ledger)| ledger), settings)
    }
}

pub fn lacks_baseline(ledger: Option<&Ledger>, settings: &Settings) -> bool {
    let marked = |repo: &String| ledger.is_some_and(|ledger| has_baseline(ledger, repo));
    !settings.values(Key::Repos).iter().all(marked)
}

fn read_ledger((job, document): &(Job, Document)) -> Option<(Job, Ledger)> {
    let read = document.read().ok()??;
    Some((*job, Ledger::from_document(read, u64::MAX).ok()?))
}

pub fn read_runtime(orca: &dyn Orca) -> Result<Runtime, Unready> {
    let runtime = orca.runtime().map_err(Unready::Orca)?;
    if runtime.app_running && runtime.reachable {
        Ok(runtime)
    } else {
        Err(Unready::OrcaOff)
    }
}

pub fn read_record(document: &Document) -> Result<RecordFile, Unready> {
    let read = document.read();
    let line = read.as_ref().err().map(StoreError::line);
    match RecordFile::from_read(read) {
        RecordFile::Broken | RecordFile::Newer => Err(Unready::Record(line)),
        read => Ok(read),
    }
}
