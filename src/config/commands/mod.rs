pub mod cli;

use crate::config::core::key::Key;
use crate::config::core::settings::{change, Change, Problem, Refusal, Settings};
use crate::shared::store::{Document, StoreError, Updated};
use std::path::Path;
use std::time::Duration;

const LOCK_WAIT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum ConfigError {
    Store(StoreError),
    /// The settings file has mistakes.
    Invalid(Vec<Problem>),
    Refused(Refusal),
}

impl From<StoreError> for ConfigError {
    fn from(error: StoreError) -> Self {
        ConfigError::Store(error)
    }
}

pub struct ConfigService {
    document: Document,
}

impl ConfigService {
    pub fn new(document: Document) -> Self {
        ConfigService { document }
    }

    pub fn path(&self) -> &Path {
        self.document.path()
    }

    pub fn settings(&self) -> Result<Settings, ConfigError> {
        let document = self.document.read()?.unwrap_or_default();
        Settings::from_document(&document).map_err(ConfigError::Invalid)
    }

    /// Empty `values` removes the key.
    pub fn set(&self, key: Key, values: &[String]) -> Result<Updated<Change>, ConfigError> {
        self.document.update(LOCK_WAIT, |document| {
            change(document, key, values).map_err(ConfigError::Refused)
        })
    }
}
