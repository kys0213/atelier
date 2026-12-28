//! Automations and install records, for tests of the registration in Orca.
//! `#![allow(dead_code)]` because each test binary uses only a subset.
#![allow(dead_code)]

pub mod dialog;
pub mod orca;

use atelier::ade::core::plan::RecordFile;
use atelier::ade::core::record::InstallRecord;
use atelier::ade::core::texts::texts;
use atelier::config::core::key::Job;
use atelier::sources::orca::{Automation, AutomationBot, Precheck};
use serde_json::{json, Map, Value};

pub const BOT: &str = "bot-1";
pub const AT: u64 = 1_798_370_000;

/// Values that Orca chose and the user can change.
pub fn others() -> Map<String, Value> {
    document(
        json!({"agentId": "claude", "timezone": "Asia/Seoul", "on": null,
                    "missedRunGraceMinutes": 720}),
    )
}

pub fn others_of_bot() -> Map<String, Value> {
    document(json!({"runsIn": "new", "resultsTo": "chat", "letBotReact": false}))
}

/// What Orca stores when it changes nothing.
pub fn stored(job: Job) -> Automation {
    let texts = texts(job);
    Automation {
        id: format!("auto-{}", job.name()),
        name: texts.name.to_string(),
        prompt: texts.prompt.to_string(),
        precheck: Some(Precheck {
            command: texts.precheck.to_string(),
            timeout_seconds: 60,
            others: Map::new(),
        }),
        rrule: Some("FREQ=HOURLY".to_string()),
        enabled: false,
        bot: Some(AutomationBot {
            id: BOT.to_string(),
            agent_setup: None,
            others: others_of_bot(),
        }),
        others: others(),
    }
}

/// An automation of the user that has nothing to do with this program.
pub fn unrelated() -> Automation {
    Automation {
        id: "auto-other".to_string(),
        name: "my review".to_string(),
        prompt: "mentions [atelier:intake] and [atelier:health]\nand goes on".to_string(),
        ..stored(Job::Intake)
    }
}

pub fn document(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

pub fn nothing() -> InstallRecord {
    InstallRecord::from_document(document(json!({"schema": 1}))).unwrap()
}

pub fn claimed(job: Job) -> InstallRecord {
    let mut record = nothing();
    record.claim(job, AT);
    record
}

pub fn registered(job: Job, automation: &Automation) -> InstallRecord {
    let mut record = claimed(job);
    record.entry_mut(job).unwrap().register(automation);
    record
}

pub fn armed(job: Job, automation: &Automation) -> InstallRecord {
    let mut record = registered(job, automation);
    let entry = record.entry_mut(job).unwrap();
    entry.registration_mut().unwrap().arm(AT + 50);
    record
}

pub fn file(record: InstallRecord) -> RecordFile {
    RecordFile::Read(record)
}
