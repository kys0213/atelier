use crate::config::core::key::Key;
use crate::config::core::settings::{change, Problem, Refusal, Settings, SCHEMA};
use crate::shared::store::{Document, StoreError, Updated, LOCK_WAIT};
use serde_json::{Map, Value};

/// Changes to the settings that can be shown before they are saved together.
#[derive(Debug, Clone)]
pub struct Draft {
    seen: Map<String, Value>,
    wanted: Map<String, Value>,
}

impl Draft {
    /// `read` is the document, when there is one.
    pub fn new(read: Option<Map<String, Value>>) -> Result<Self, Vec<Problem>> {
        let seen = read.unwrap_or_else(no_settings);
        Settings::from_document(&seen)?;
        Ok(Draft {
            wanted: seen.clone(),
            seen,
        })
    }

    pub fn settings(&self) -> Result<Settings, Vec<Problem>> {
        Settings::from_document(&self.wanted)
    }

    /// Nothing is changed after a refusal.
    pub fn set(&mut self, key: Key, values: &[String]) -> Result<(), Refusal> {
        let mut wanted = self.wanted.clone();
        change(&mut wanted, key, values)?;
        self.wanted = wanted;
        Ok(())
    }

    pub fn is_changed(&self) -> bool {
        self.wanted != self.seen
    }

    /// Writes nothing when the document is no longer the one that was read.
    pub fn save(&self, document: &Document) -> Result<Updated<()>, StoreError> {
        document.update(LOCK_WAIT, |now| {
            self.compare(now, document)?;
            *now = self.wanted.clone();
            Ok(())
        })
    }

    /// Fails when the document is no longer the one that was read.
    pub fn check(&self, document: &Document) -> Result<(), StoreError> {
        let now = document.read()?.unwrap_or_else(no_settings);
        self.compare(&now, document)
    }

    fn compare(&self, now: &Map<String, Value>, document: &Document) -> Result<(), StoreError> {
        if *now == self.seen {
            return Ok(());
        }
        Err(StoreError::FileChanged {
            path: document.path().to_path_buf(),
        })
    }
}

fn no_settings() -> Map<String, Value> {
    Map::from_iter([("schema".to_string(), SCHEMA.into())])
}
