pub mod cli;

use crate::config::core::key::Key;
use crate::config::core::settings::{assign, remove, Settings};
use crate::shared::store::{Document, StoreError};
use std::fmt;
use std::time::Duration;

const LOCK_WAIT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum ConfigError {
    Store(StoreError),
    Invalid(String),
}

impl From<StoreError> for ConfigError {
    fn from(error: StoreError) -> Self {
        ConfigError::Store(error)
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Store(error) => error.fmt(f),
            ConfigError::Invalid(message) => f.write_str(message),
        }
    }
}

pub struct ConfigService {
    document: Document,
}

impl ConfigService {
    pub fn new(document: Document) -> Self {
        ConfigService { document }
    }

    pub fn settings(&self) -> Result<Settings, ConfigError> {
        let document = self.document.read()?.unwrap_or_default();
        Settings::from_document(&document).map_err(ConfigError::Invalid)
    }

    /// Empty `values` removes the key.
    pub fn set(&self, key: Key, values: &[String]) -> Result<(), ConfigError> {
        let updated = self.document.update(LOCK_WAIT, |document| {
            if values.is_empty() {
                remove(document, key)
            } else {
                assign(document, key, values)
            }
            .and_then(|()| Settings::from_document(document))
            .map(|_| ())
            .map_err(ConfigError::Invalid)
        });
        updated.map(|_| ())
    }
}
