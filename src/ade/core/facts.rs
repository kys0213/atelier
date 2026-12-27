use super::outside::Outside;
use super::plan::RecordFile;
use crate::config::core::draft::Draft;
use crate::config::core::settings::Problem;
use crate::shared::store::{Document, StoreError};
use crate::sources::gh::GhError;
use crate::sources::orca::{Automation, Bot, Orca, OrcaError, Runtime};

pub const RECORD_SCHEMA: u64 = 1;

pub struct Files {
    pub config: Document,
    pub record: Document,
}

/// What an install is planned from.
pub struct Facts {
    pub runtime: Runtime,
    pub bots: Vec<Bot>,
    pub automations: Vec<Automation>,
    pub login: Result<String, GhError>,
    pub config: Draft,
    pub record: RecordFile,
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
        })
    }
}

pub(super) fn read_runtime(orca: &dyn Orca) -> Result<Runtime, Unready> {
    let runtime = orca.runtime().map_err(Unready::Orca)?;
    if runtime.app_running && runtime.reachable {
        Ok(runtime)
    } else {
        Err(Unready::OrcaOff)
    }
}

fn read_record(document: &Document) -> Result<RecordFile, Unready> {
    let read = document.read();
    let line = read.as_ref().err().map(StoreError::line);
    match RecordFile::from_read(read) {
        RecordFile::Broken | RecordFile::Newer => Err(Unready::Record(line)),
        read => Ok(read),
    }
}
