//! What was chosen and written for Claude Code, in `~/.atelier/install.json`.

use crate::drift::core::types::POLICY_RULES;
use crate::git::core::guard_registration::WrittenHook;
use crate::plugins::core::item::{Item, Items};
use crate::plugins::core::state::State;
use crate::shared::store::{Document, StoreError, LOCK_WAIT};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const AGENTS: &str = "agents";
const CLAUDE_CODE: &str = "claude-code";

/// Fields and items this version does not know are kept.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// The folder with the settings that were changed.
    pub config_dir: String,
    items: Vec<String>,
    /// Nothing is installed any more, but something of `written` is left.
    #[serde(
        default,
        rename = "removed",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub is_removed: bool,
    #[serde(default)]
    pub written: Written,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved: Option<Moved>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// How it was before the skills replaced the old plugin.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Moved {
    /// Until the rules of the old plugin were taken over as well.
    #[serde(
        default,
        rename = "under_way",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub is_under_way: bool,
    /// The record before it, as long as it is under way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Box<Record>>,
    pub version: String,
    /// The option of the old plugin.
    pub agent_teams: bool,
    /// The block and the rules that were there when it started.
    #[serde(default)]
    pub found: BTreeSet<String>,
    /// The file with each block or rule before it was first changed. `None` when
    /// there was nothing to keep.
    #[serde(default)]
    pub backups: BTreeMap<String, Option<PathBuf>>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Written {
    /// The name of the plugin folder that is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The digest of the block in `CLAUDE.md`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
    /// The digest of each policy rule.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rules: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guard: Vec<WrittenHook>,
    /// Only when there was no value before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_teams: bool,
    /// The files and items where the user had something else already.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub kept: BTreeSet<String>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl Record {
    pub fn new(config_dir: String) -> Self {
        Record {
            config_dir,
            ..Record::default()
        }
    }

    pub fn items(&self) -> Items {
        let known = self.items.iter().filter_map(|name| Item::parse(name));
        known.collect()
    }

    pub fn choose(&mut self, items: &Items) {
        self.items.retain(|name| Item::parse(name).is_none());
        let names = items.iter().map(|item| item.name().to_string());
        self.items.extend(names);
    }

    /// Starts replacing the old plugin. What nobody else changed since an
    /// earlier migration stays as that one found it.
    pub fn start_moving(&mut self, before: Option<Record>, state: &State) {
        let mut found: BTreeSet<String> = state.there().into_iter().map(String::from).collect();
        let mut backups = BTreeMap::new();
        if let Some(earlier) = self.moved.take() {
            let as_left = state.as_left();
            let is_left = |name: &str| as_left.contains(name);
            found.retain(|name| !is_left(name));
            let earlier_found = earlier.found.into_iter();
            found.extend(earlier_found.filter(|name| is_left(name)));
            backups = earlier.backups;
            backups.retain(|name, _| is_left(name));
        }
        self.moved = Some(Moved {
            is_under_way: true,
            before: before.map(Box::new),
            found,
            backups,
            ..Moved::default()
        });
    }

    pub fn is_moving(&self) -> bool {
        self.moved.as_ref().is_some_and(|moved| moved.is_under_way)
    }
}

impl Moved {
    /// The plugin folder that was used before it.
    pub fn folder_before(&self) -> Option<&str> {
        self.before.as_ref()?.written.folder.as_deref()
    }

    /// Whether the block or the rule was there and nothing holds it any more.
    pub fn has_lost(&self, name: &str) -> bool {
        self.found.contains(name) && matches!(self.backups.get(name), Some(None))
    }

    /// Whether a change of the block or the rule has to keep it first.
    pub fn needs_backup(&self, name: &str) -> bool {
        !self.backups.contains_key(name) || self.has_lost(name)
    }

    pub fn backup_of(&self, name: &str) -> Option<&Path> {
        self.backups.get(name)?.as_deref()
    }
}

impl Written {
    /// Whether something of `item` outside of the plugin folder was written.
    pub fn has(&self, item: Item) -> bool {
        match item {
            Item::Rules => self.block.is_some() || !self.rules.is_empty(),
            Item::Guard => !self.guard.is_empty(),
            Item::AgentTeams => self.agent_teams,
            Item::Style | Item::PushCheck | Item::ModelCheck => false,
        }
    }

    /// Without the plugin folder.
    pub fn outside(&self) -> Written {
        Written {
            folder: None,
            ..self.clone()
        }
    }

    /// The block, the guard and the rules of this version are known by their
    /// content. Nothing but the record tells the rest from the user's.
    pub fn forget_what_is_known_without(&mut self) {
        self.block = None;
        self.guard.clear();
        self.kept.clear();
        self.rules
            .retain(|name, _| !POLICY_RULES.contains(&name.as_str()));
    }
}

/// `None` when nothing was installed for Claude Code.
pub fn read(document: &Document) -> Result<Option<Record>, String> {
    let fields = document.read().map_err(|error| error.to_string())?;
    let Some(agents) = fields.and_then(|mut fields| fields.shift_remove(AGENTS)) else {
        return Ok(None);
    };
    let wrong = |why: String| format!("{}: `{AGENTS}` {why}", document.path().display());
    let Value::Object(mut agents) = agents else {
        return Err(wrong("가 객체가 아닙니다".to_string()));
    };
    let record = agents.shift_remove(CLAUDE_CODE).map(serde_json::from_value);
    record
        .transpose()
        .map_err(|error| wrong(format!("의 `{CLAUDE_CODE}`를 읽을 수 없습니다 ({error})")))
}

/// Removes the record when it is `None`.
pub fn save(document: &Document, record: Option<&Record>) -> Result<(), StoreError> {
    let saved = document.update(LOCK_WAIT, |fields| {
        let mut agents = match fields.shift_remove(AGENTS) {
            None => Map::new(),
            Some(Value::Object(agents)) => agents,
            Some(_) => {
                return Err(StoreError::FileChanged {
                    path: document.path().to_path_buf(),
                })
            }
        };
        match record {
            Some(record) => {
                let record = serde_json::to_value(record).expect("a record is JSON");
                agents.insert(CLAUDE_CODE.to_string(), record);
            }
            None => {
                agents.shift_remove(CLAUDE_CODE);
            }
        }
        if !agents.is_empty() {
            fields.insert(AGENTS.to_string(), Value::Object(agents));
        }
        Ok(())
    });
    saved.map(|_| ())
}
