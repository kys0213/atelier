use super::code::Class;
use crate::check::core::rules;
use crate::config::core::checks::Rule;
use crate::config::core::key::Job;
use crate::shared::store::{AtelierHome, Document};
use crate::shared::text::{cut, without_value};
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const SCHEMA: u64 = 1;

/// What one job has found and handed out. Fields this version does not know
/// are kept in every record's `extra`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ledger {
    #[serde(default)]
    pub(super) gen: u64,
    #[serde(default, deserialize_with = "read_runs")]
    pub(super) runs: Runs,
    #[serde(default)]
    pub(super) scopes: Scopes,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ScopeId {
    rule: Rule,
    unit: String,
}

impl ScopeId {
    pub fn new(rule: Rule, name: &str) -> Self {
        ScopeId {
            rule,
            unit: rule.unit_id(name),
        }
    }

    pub fn rule(&self) -> Rule {
        self.rule
    }

    /// The rule's id for the unit, which may differ from the name in the settings.
    pub fn unit(&self) -> &str {
        &self.unit
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Runs {
    #[serde(default)]
    pub open: BTreeMap<u64, OpenRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<DoneRun>,
    #[serde(default)]
    pub unclaimed: u64,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct OpenRun {
    pub at: u64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct DoneRun {
    pub gen: u64,
    pub at: u64,
    pub end: u64,
    pub exit: u8,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(try_from = "Map<String, Value>", into = "Map<String, Value>")]
pub(super) struct Scopes {
    pub known: BTreeMap<ScopeId, Scope>,
    foreign: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Scope {
    /// The round whose result was applied last; 0 before the first.
    #[serde(default)]
    pub gen: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<Baseline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memo: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fail: Option<Fail>,
    #[serde(default, deserialize_with = "read_items")]
    pub items: BTreeMap<String, Item>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Baseline {
    pub at: u64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Fail {
    pub code: String,
    /// The class of `code`.
    pub class: RecordedClass,
    pub since: u64,
    pub count: u64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum RecordedClass {
    Known(Class),
    Other(String),
}

impl RecordedClass {
    /// A class this version does not know has to be fixed.
    pub fn known(&self) -> Class {
        match self {
            RecordedClass::Known(class) => *class,
            RecordedClass::Other(_) => Class::Fix,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(try_from = "RawItem", into = "RawItem")]
pub(super) struct Item {
    pub state: State,
    pub first: u64,
    pub seen: u64,
    pub tries: u32,
    pub content: Content,
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum State {
    Pending,
    Claimed { at: u64 },
    Done { at: u64, result: Option<AckResult> },
}

/// `facts` holds values this program verified; `untrusted` holds text other
/// people wrote. `truncated` names the shortened fields.
#[derive(Debug, Clone, Default)]
pub(super) struct Content {
    pub facts: Map<String, Value>,
    pub untrusted: Map<String, Value>,
    pub truncated: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AckResult {
    Acted,
    Checked,
    #[serde(untagged)]
    Other(String),
}

impl AckResult {
    pub fn name(&self) -> &str {
        match self {
            AckResult::Acted => "acted",
            AckResult::Checked => "checked",
            AckResult::Other(name) => name,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StateName {
    Pending,
    Claimed,
    Done,
}

#[derive(Serialize, Deserialize)]
struct RawItem {
    state: StateName,
    first: u64,
    seen: u64,
    tries: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claimed: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    done: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    result: Option<AckResult>,
    facts: Map<String, Value>,
    untrusted: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    truncated: Vec<String>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Where a waiting item stands in the line. The lowest is handed out first.
pub(super) type Turn<'a> = (u64, rules::Age, &'a str);

impl Item {
    pub fn turn<'a>(&self, scope: &ScopeId, key: &'a str) -> Turn<'a> {
        let age = rules::age(scope.rule(), &self.content.facts);
        (self.first, age, key)
    }

    pub fn pending(content: Content, now: u64) -> Self {
        Item {
            state: State::Pending,
            first: now,
            seen: now,
            tries: 0,
            content,
            extra: Map::new(),
        }
    }
}

impl TryFrom<RawItem> for Item {
    type Error = &'static str;

    fn try_from(raw: RawItem) -> Result<Self, Self::Error> {
        let state = match (raw.state, raw.claimed, raw.done, raw.result) {
            (StateName::Pending, None, None, None) => State::Pending,
            (StateName::Claimed, Some(at), None, None) => State::Claimed { at },
            (StateName::Done, None, Some(at), result) => State::Done { at, result },
            _ => return Err("`claimed`, `done` or `result` does not fit the state of an item"),
        };
        Ok(Item {
            state,
            first: raw.first,
            seen: raw.seen,
            tries: raw.tries,
            content: Content {
                facts: raw.facts,
                untrusted: raw.untrusted,
                truncated: raw.truncated,
            },
            extra: raw.extra,
        })
    }
}

impl From<Item> for RawItem {
    fn from(item: Item) -> Self {
        let (state, claimed, done, result) = match item.state {
            State::Pending => (StateName::Pending, None, None, None),
            State::Claimed { at } => (StateName::Claimed, Some(at), None, None),
            State::Done { at, result } => (StateName::Done, None, Some(at), result),
        };
        RawItem {
            state,
            first: item.first,
            seen: item.seen,
            tries: item.tries,
            claimed,
            done,
            result,
            facts: item.content.facts,
            untrusted: item.content.untrusted,
            truncated: item.content.truncated,
            extra: item.extra,
        }
    }
}

impl TryFrom<Map<String, Value>> for Scopes {
    type Error = String;

    fn try_from(rules: Map<String, Value>) -> Result<Self, Self::Error> {
        let mut scopes = Scopes::default();
        for (name, units) in rules {
            let Some(rule) = Rule::parse(&name) else {
                scopes.foreign.insert(name, units);
                continue;
            };
            let units = from_json(&units).and_then(read_records::<Scope>);
            for (unit, scope) in units.map_err(|e| format!("{name}: {e}"))? {
                let id = ScopeId::new(rule, &unit);
                if scopes.known.contains_key(&id) {
                    return Err(format!("{name}: {} is recorded twice", shown(&id.unit)));
                }
                scopes.known.insert(id, scope);
            }
        }
        Ok(scopes)
    }
}

impl From<Scopes> for Map<String, Value> {
    fn from(scopes: Scopes) -> Self {
        let mut rules = scopes.foreign;
        for (id, scope) in scopes.known {
            let units = rules
                .entry(id.rule.name())
                .or_insert_with(|| Value::Object(Map::new()));
            units[id.unit] = to_json(&scope);
        }
        rules
    }
}

/// With `arbitrary_precision`, serde_json's `from_value` rejects integers beyond
/// `u64` in a struct with a flattened map. `from_str` keeps their digits.
///
/// serde_json ends its message with the position in the text it read. That text
/// is not the file, so the position is left out.
fn parse<T: DeserializeOwned>(value: &Value) -> Result<T, String> {
    serde_json::from_str(&value.to_string()).map_err(|error| {
        let position = format!(" at line {} column {}", error.line(), error.column());
        let message = error.to_string();
        without_value(message.strip_suffix(&position).unwrap_or(&message))
    })
}

/// The part of a longer name that an error shows.
const MAX_NAME: usize = 100;

/// How serde begins an error that does not name the field.
const PLACELESS: [&str; 5] = [
    "expected value",
    "invalid type",
    "invalid value",
    "unknown variant",
    "data did not match any variant",
];

/// Reads a record. The error names the field that is wrong, but not its value.
fn from_json<T: DeserializeOwned>(value: &Value) -> Result<T, String> {
    parse(value).map_err(|error| {
        let says_no_place = PLACELESS.iter().any(|start| error.starts_with(start));
        let field = value.as_object().filter(|_| says_no_place);
        let field = field.and_then(|fields| wrong_field::<T>(fields, &error));
        match field {
            Some(name) => format!("`{name}`: {error}"),
            None => error,
        }
    })
}

/// The field that alone gives the same error as the whole record.
fn wrong_field<'a, T: DeserializeOwned>(
    fields: &'a Map<String, Value>,
    error: &str,
) -> Option<&'a str> {
    let mut fields = fields.iter();
    let wrong = fields.find(|(name, value)| {
        let alone = Map::from_iter([(name.to_string(), (*value).clone())]);
        parse::<T>(&Value::Object(alone)).is_err_and(|alone| alone == error)
    });
    wrong.map(|(name, _)| name.as_str())
}

fn shown(name: &str) -> String {
    match cut(name, MAX_NAME) {
        Some(start) => format!("`{start}…`"),
        None => format!("`{name}`"),
    }
}

/// An error starts with the name of the record.
fn read_records<T: DeserializeOwned>(
    records: Map<String, Value>,
) -> Result<BTreeMap<String, T>, String> {
    let records = records.into_iter().map(|(name, record)| {
        let record = from_json(&record).map_err(|error| format!("{}: {error}", shown(&name)))?;
        Ok((name, record))
    });
    records.collect()
}

fn read_runs<'de, D: Deserializer<'de>>(runs: D) -> Result<Runs, D::Error> {
    let runs = from_json(&Value::deserialize(runs)?);
    runs.map_err(|error| D::Error::custom(format_args!("`runs`: {error}")))
}

fn read_items<'de, D: Deserializer<'de>>(items: D) -> Result<BTreeMap<String, Item>, D::Error> {
    read_records(Map::deserialize(items)?).map_err(D::Error::custom)
}

fn to_json(record: &impl Serialize) -> Value {
    serde_json::to_value(record).expect("records have string or integer keys")
}

impl Ledger {
    pub fn file(home: &AtelierHome, job: Job) -> Document {
        home.document(&format!("state/{}.json", job.name()), SCHEMA)
    }

    /// The memo of a scope that has a baseline.
    pub fn marked(&self, id: &ScopeId) -> Option<Option<&Value>> {
        let scope = self.scopes.known.get(id)?;
        scope.baseline.as_ref().map(|_| scope.memo.as_ref())
    }

    /// Times later than `now` are read as `now`, so that a clock set back
    /// cannot leave an item that never expires.
    pub fn from_document(document: Map<String, Value>, now: u64) -> Result<Self, String> {
        let mut ledger: Ledger = from_json(&Value::Object(document))?;
        ledger.check_rounds()?;
        ledger.limit_times(now);
        Ok(ledger)
    }

    /// Results of rounds with too low a number would be dropped as outdated.
    fn check_rounds(&self) -> Result<(), String> {
        let open = self.runs.open.keys().copied();
        let done = self.runs.done.iter().map(|done| done.gen);
        let applied = self.scopes.known.values().map(|scope| scope.gen);
        let used = open.chain(done).chain(applied).max().unwrap_or(0);
        if self.gen < used {
            return Err(format!("`gen` {} is below the used {used}", self.gen));
        }
        if self.gen == u64::MAX {
            return Err("`gen` leaves no number for another round".to_string());
        }
        Ok(())
    }

    pub fn to_document(&self) -> Map<String, Value> {
        match to_json(self) {
            Value::Object(document) => document,
            _ => unreachable!("a struct serializes to an object"),
        }
    }

    fn limit_times(&mut self, now: u64) {
        let limit = |time: &mut u64| *time = now.min(*time);
        self.runs
            .open
            .values_mut()
            .for_each(|run| limit(&mut run.at));
        if let Some(done) = &mut self.runs.done {
            limit(&mut done.at);
            limit(&mut done.end);
        }
        for scope in self.scopes.known.values_mut() {
            if let Some(fail) = &mut scope.fail {
                limit(&mut fail.since);
            }
            for item in scope.items.values_mut() {
                limit(&mut item.first);
                limit(&mut item.seen);
                match &mut item.state {
                    State::Pending => {}
                    State::Claimed { at } | State::Done { at, .. } => limit(at),
                }
            }
        }
    }
}
