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
    document(json!({"dtstart": 1, "timezone": "Asia/Seoul", "on": null,
                    "missedRunGraceMinutes": 720}))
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

/// Automations of the user that look like ours in every way but the ones that
/// count: the mark at the end, the exact name and the recorded ID.
pub fn lookalikes() -> Vec<Automation> {
    let prompt = unrelated().prompt;
    let named = |id: &str, name: &str| Automation {
        id: id.to_string(),
        name: name.to_string(),
        prompt: prompt.clone(),
        enabled: true,
        ..stored(Job::Intake)
    };
    vec![
        Automation {
            enabled: true,
            ..unrelated()
        },
        named("auto-1-copy", "atelier/intake copy"),
        named("AUTO-INTAKE", "Atelier/Health"),
        named("other", ""),
    ]
}

/// The user edits, removes and adds automations that are not ours.
pub fn change_lookalikes(world: &orca::World) {
    let mut automations = world.automations.borrow_mut();
    automations.retain(|a| a.id != "other");
    let theirs = automations.iter_mut().filter(|a| {
        let lookalikes = lookalikes();
        lookalikes.iter().any(|known| known.id == a.id)
    });
    for automation in theirs {
        automation.prompt.push_str("\nedited");
        automation.enabled = !automation.enabled;
        automation.rrule = None;
    }
    automations.push(Automation {
        id: "added".to_string(),
        ..unrelated()
    });
}

/// The automations of the user, as they are now.
pub fn theirs(world: &orca::World) -> Vec<Automation> {
    let known = lookalikes();
    let automations = world.automations.borrow();
    let theirs = automations
        .iter()
        .filter(|a| a.id == "added" || known.iter().any(|known| known.id == a.id));
    theirs.cloned().collect()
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
