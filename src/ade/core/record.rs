use crate::config::core::key::Job;
use crate::shared::store::{Document, StoreError};
use crate::sources::orca::Automation;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::time::Duration;

/// Before each digest. Another way to make one, or other values in it, needs
/// another version.
const DIGEST_VERSION: &str = "v1:";

/// Which automations this program registered. Fields and jobs this version does
/// not know are kept.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InstallRecord {
    entries: Vec<(Job, Entry)>,
    foreign_jobs: Map<String, Value>,
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadRecord;

/// A job for which this program began to create an automation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawEntry", into = "RawEntry")]
pub struct Entry {
    claimed_at: u64,
    registration: Option<Registration>,
    extra: Map<String, Value>,
}

/// An automation whose ID is known.
#[derive(Debug, Clone, PartialEq)]
pub struct Registration {
    id: String,
    /// Digests under the names of their fields. One that is missing or in
    /// another form is equal to none.
    written: Map<String, Value>,
    /// Digests of texts that were sent, when nothing shows what became of them.
    replacing: Map<String, Value>,
    /// Since when it may be on without a record of a finished test.
    arming_at: Option<u64>,
    /// When the user was told that it may be off since `arming_at`.
    told_at: Option<u64>,
    /// Since when it is on after a test.
    armed_at: Option<u64>,
}

#[derive(Serialize, Deserialize)]
struct RawEntry {
    claimed_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    written: Option<Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    replacing: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    arming_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    told_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    armed_at: Option<u64>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl TryFrom<RawEntry> for Entry {
    type Error = &'static str;

    fn try_from(raw: RawEntry) -> Result<Self, Self::Error> {
        let times = [raw.arming_at, raw.told_at, raw.armed_at];
        let registration = match raw.id {
            None if raw.written.is_none() && raw.replacing.is_empty() && times == [None; 3] => None,
            Some(id) if !id.is_empty() => Some(Registration {
                id,
                written: raw.written.unwrap_or_default(),
                replacing: raw.replacing,
                arming_at: raw.arming_at,
                told_at: raw.told_at,
                armed_at: raw.armed_at,
            }),
            _ => return Err("a registration without an ID"),
        };
        Ok(Entry {
            claimed_at: raw.claimed_at,
            registration,
            extra: raw.extra,
        })
    }
}

impl From<Entry> for RawEntry {
    fn from(entry: Entry) -> Self {
        let mut raw = RawEntry {
            claimed_at: entry.claimed_at,
            id: None,
            written: None,
            replacing: Map::new(),
            arming_at: None,
            told_at: None,
            armed_at: None,
            extra: entry.extra,
        };
        if let Some(registration) = entry.registration {
            raw.id = Some(registration.id);
            raw.written = Some(registration.written);
            raw.replacing = registration.replacing;
            raw.arming_at = registration.arming_at;
            raw.told_at = registration.told_at;
            raw.armed_at = registration.armed_at;
        }
        raw
    }
}

impl InstallRecord {
    pub fn from_document(mut document: Map<String, Value>) -> Result<Self, BadRecord> {
        let mut jobs = match document.shift_remove("jobs") {
            None => Map::new(),
            Some(Value::Object(jobs)) => jobs,
            Some(_) => return Err(BadRecord),
        };
        let mut entries = Vec::new();
        for job in Job::ALL {
            if let Some(entry) = jobs.shift_remove(job.name()) {
                let entry = serde_json::from_value(entry).map_err(|_| BadRecord)?;
                entries.push((job, entry));
            }
        }
        Ok(InstallRecord {
            entries,
            foreign_jobs: jobs,
            extra: document,
        })
    }

    /// Changes the record in `document` under its lock.
    pub fn update(
        document: &Document,
        wait: Duration,
        change: impl FnOnce(&mut InstallRecord),
    ) -> Result<(), StoreError> {
        let updated = document.update(wait, |fields| {
            let read = InstallRecord::from_document(std::mem::take(fields));
            let mut record = read.map_err(|_| StoreError::FileChanged {
                path: document.path().to_path_buf(),
            })?;
            change(&mut record);
            *fields = record.into_document();
            Ok(())
        });
        updated.map(|_| ())
    }

    pub fn into_document(self) -> Map<String, Value> {
        let mut jobs = self.foreign_jobs;
        for (job, entry) in self.entries {
            jobs.insert(job.name().to_string(), json!(entry));
        }
        let mut document = self.extra;
        document.insert("jobs".to_string(), Value::Object(jobs));
        document
    }

    pub fn entry(&self, job: Job) -> Option<&Entry> {
        let mut entries = self.entries.iter();
        entries.find(|(own, _)| *own == job).map(|(_, entry)| entry)
    }

    pub fn entry_mut(&mut self, job: Job) -> Option<&mut Entry> {
        let mut entries = self.entries.iter_mut();
        entries.find(|(own, _)| *own == job).map(|(_, entry)| entry)
    }

    /// Before the automation is created, and again before it is tried again.
    pub fn claim(&mut self, job: Job, at: u64) {
        match self.entry_mut(job) {
            Some(entry) => entry.claimed_at = at,
            None => {
                let entry = Entry {
                    claimed_at: at,
                    registration: None,
                    extra: Map::new(),
                };
                self.entries.push((job, entry));
            }
        }
    }

    pub fn forget(&mut self, job: Job) {
        self.entries.retain(|(own, _)| *own != job);
    }
}

impl Entry {
    pub fn registration(&self) -> Option<&Registration> {
        self.registration.as_ref()
    }

    pub fn registration_mut(&mut self) -> Option<&mut Registration> {
        self.registration.as_mut()
    }

    /// `stored` is what the list shows right after this program created it, not
    /// what was sent.
    pub fn register(&mut self, stored: &Automation) {
        self.know(stored, &Field::ALL);
    }

    /// `stored` was found with the texts of this program after it may have been
    /// changed, so nothing shows who chose the rest.
    pub fn adopt(&mut self, stored: &Automation) {
        self.know(stored, &[Field::Prompt, Field::Precheck]);
    }

    fn know(&mut self, stored: &Automation, written: &[Field]) {
        let mut registration = Registration {
            id: stored.id.clone(),
            written: Map::new(),
            replacing: Map::new(),
            arming_at: None,
            told_at: None,
            armed_at: None,
        };
        for field in written {
            registration.record(*field, stored);
        }
        self.registration = Some(registration);
    }
}

impl Registration {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn is_armed(&self) -> bool {
        self.armed_at.is_some()
    }

    /// Since when it can be on, when this program turned it on or found it on.
    pub fn on_since(&self) -> Option<u64> {
        self.armed_at.or(self.arming_at)
    }

    /// Whether it may have been turned on without a record of it.
    pub fn is_arming(&self) -> bool {
        self.arming_at.is_some() && !self.is_armed()
    }

    /// Whether the user decides about a start that nothing shows the end of.
    pub fn is_left_to_user(&self) -> bool {
        self.is_arming() && self.told_at.is_some()
    }

    /// Before it is turned on, or tested while it is on.
    pub fn begin_arming(&mut self, at: u64) {
        self.arming_at = Some(at);
        self.told_at = None;
    }

    pub fn arm(&mut self, at: u64) {
        self.disarm();
        self.armed_at = Some(at);
    }

    /// The user knows that it may be off, and decides about that from now on.
    pub fn leave_to_user(&mut self, at: u64) {
        if self.is_arming() {
            self.told_at = Some(at);
        }
    }

    /// Lets a later install arm it again.
    pub fn disarm(&mut self) {
        self.arming_at = None;
        self.told_at = None;
        self.armed_at = None;
    }

    pub fn is_replacing(&self, field: Field) -> bool {
        self.replacing.contains_key(field.name())
    }

    /// Before `sent` is written.
    pub fn begin_replacing(&mut self, field: Field, sent: &Automation) {
        let digest = Value::String(field.digest(sent));
        self.replacing.insert(field.name().to_string(), digest);
    }

    /// What is stored now is not from the text that was being written.
    pub fn end_replacing(&mut self, field: Field) {
        self.replacing.shift_remove(field.name());
    }

    /// Only for a field that this program has just written: recording one that
    /// the user changed would make it look like this program's own.
    pub fn record(&mut self, field: Field, stored: &Automation) {
        let digest = Value::String(field.digest(stored));
        self.written.insert(field.name().to_string(), digest);
        self.end_replacing(field);
    }

    /// Whether nothing but this program wrote what is stored.
    pub fn is_untouched(&self, stored: &Automation) -> bool {
        Field::ALL.iter().all(|field| self.holds(*field, stored))
    }

    /// The fields that no longer hold what this program wrote. One without a
    /// digest of a known version is not among them, but keeps the automation
    /// from being untouched.
    pub fn changed(&self, stored: &Automation) -> Vec<Field> {
        let is_known = |field: &Field| {
            let digest = self.written.get(field.name());
            let digest = digest.and_then(Value::as_str);
            digest.is_some_and(|digest| digest.starts_with(DIGEST_VERSION))
        };
        let known = Field::ALL.into_iter().filter(is_known);
        known.filter(|field| !self.holds(*field, stored)).collect()
    }

    pub fn holds(&self, field: Field, stored: &Automation) -> bool {
        let digest = field.digest(stored);
        let ours = [&self.written, &self.replacing].into_iter();
        ours.filter_map(|digests| digests.get(field.name())?.as_str())
            .any(|own| own == digest)
    }
}

/// A value whose change makes an automation the user's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Prompt,
    Precheck,
    Schedule,
    Bot,
    Model,
    /// Every value that has no field of its own.
    Others,
}

impl Field {
    pub const ALL: [Field; 7] = [
        Field::Name,
        Field::Prompt,
        Field::Precheck,
        Field::Schedule,
        Field::Bot,
        Field::Model,
        Field::Others,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Field::Name => "name",
            Field::Prompt => "prompt",
            Field::Precheck => "precheck",
            Field::Schedule => "schedule",
            Field::Bot => "bot",
            Field::Model => "model",
            Field::Others => "others",
        }
    }

    pub fn is_same(self, one: &Automation, other: &Automation) -> bool {
        self.digest(one) == self.digest(other)
    }

    fn digest(self, stored: &Automation) -> String {
        let bot = stored.bot.as_ref();
        let precheck = stored.precheck.as_ref();
        let value = match self {
            Field::Name => Some(json!(stored.name)),
            Field::Prompt => Some(json!(stored.prompt)),
            Field::Precheck => precheck.map(|precheck| {
                json!({
                    "command": precheck.command,
                    "timeoutSeconds": precheck.timeout_seconds,
                })
            }),
            Field::Schedule => stored.rrule.as_ref().map(|rrule| json!(rrule)),
            Field::Bot => bot.map(|bot| json!(bot.id)),
            Field::Model => bot.and_then(|bot| bot.agent_setup.clone()),
            Field::Others => Some(json!({
                "automation": stored.others,
                "bot": bot.map(|bot| &bot.others),
                "precheck": precheck.map(|precheck| &precheck.others),
            })),
        };
        let text = value.map(|value| with_sorted_keys(value).to_string());
        let digest = Sha256::digest(text.unwrap_or_default());
        format!("{DIGEST_VERSION}{digest:x}")
    }
}

fn with_sorted_keys(value: Value) -> Value {
    match value {
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields.into_iter().collect();
            fields.sort_by(|(one, _), (other, _)| one.cmp(other));
            let fields = fields.into_iter();
            Value::Object(fields.map(|(k, v)| (k, with_sorted_keys(v))).collect())
        }
        Value::Array(items) => items.into_iter().map(with_sorted_keys).collect(),
        other => other,
    }
}
