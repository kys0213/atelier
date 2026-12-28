mod ade_support;

use ade_support::*;
use atelier::ade::core::record::{Field, InstallRecord};
use atelier::config::core::key::Job;
use atelier::sources::orca::{Automation, AutomationBot, Precheck};
use serde_json::{json, Map, Value};

const NAME: &str = "v1:57054523224c76cf3df0dd744aca6242e3d9988250c4f8cc437c02cf538c32dc";
const PROMPT: &str = "v1:c7fe27034c61e7677af63effcd4b50dd918c41c76704a06c717500dbeb56be42";
const PRECHECK: &str = "v1:0910debb9a53877f7610758304bf9af7b9358fe3727f6353d42f3714a6a7b344";
const SCHEDULE: &str = "v1:c8a8595f3373c1bfb4f013d4b95547c794f3e0d91fcf13ae93fb19dc79fab351";
const ON_BOT: &str = "v1:5a2214cfdf7776f9a34e26c1fba3c540e7bbd59428ed2db8f632dda08399a248";
const MODEL: &str = "v1:62ddae2ecaeb99838c9dd8c976aed86cf5a6936c77d4ddeef2695bf4627c2292";
const OTHERS: &str = "v1:b225ed215975f0d214e0b23c876a2edc1a31882fd17db0bea90764f183c7d8c6";
/// Of an empty text.
const ABSENT: &str = "v1:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

fn automation() -> Automation {
    Automation {
        prompt: "한 줄\n둘\"".to_string(),
        precheck: Some(Precheck {
            command: "exit 1".to_string(),
            timeout_seconds: 60,
            others: Map::new(),
        }),
        bot: Some(AutomationBot {
            id: BOT.to_string(),
            agent_setup: Some(json!({"launch": {"options": {}, "model": "m"}, "agent": "claude"})),
            others: Map::new(),
        }),
        others: Map::new(),
        ..stored(Job::Intake)
    }
}

fn saved(record: InstallRecord) -> Value {
    Value::Object(record.into_document())
}

#[test]
fn a_registration_is_saved_in_the_documented_form() {
    let written = json!({"name": NAME, "prompt": PROMPT, "precheck": PRECHECK,
                         "schedule": SCHEDULE, "bot": ON_BOT, "model": MODEL, "others": OTHERS});
    let entry = json!({"claimed_at": AT, "id": "auto-intake", "written": written,
                       "armed_at": AT + 50});
    let expected = json!({"schema": 1, "jobs": {"intake": entry}});
    assert_eq!(saved(armed(Job::Intake, &automation())), expected);

    let claimed = saved(claimed(Job::Health));
    let expected = json!({"schema": 1, "jobs": {"health": {"claimed_at": AT}}});
    assert_eq!(claimed, expected);
}

#[test]
fn work_that_has_begun_is_saved_until_its_end_is_known() {
    let mut record = registered(Job::Intake, &automation());
    let before = saved(record.clone());
    let sent = Automation {
        prompt: "a new prompt".to_string(),
        ..automation()
    };
    let entry = record.entry_mut(Job::Intake).unwrap();
    let registration = entry.registration_mut().unwrap();
    registration.begin_replacing(Field::Prompt, &sent);
    registration.begin_arming(AT);
    assert!(registration.is_replacing(Field::Prompt) && registration.is_arming());
    // Either text is from this program.
    assert_eq!(registration.changed(&automation()), []);
    assert_eq!(registration.changed(&sent), []);

    let during = saved(record.clone());
    let digest = &saved(registered(Job::Intake, &sent))["jobs"]["intake"]["written"]["prompt"];
    let entry = &during["jobs"]["intake"];
    assert_eq!(entry["replacing"], json!({"prompt": digest}));
    assert_eq!(entry["arming_at"], AT);
    let read = InstallRecord::from_document(document(during)).unwrap();
    assert_eq!(read, record);

    let entry = record.entry_mut(Job::Intake).unwrap();
    entry.registration_mut().unwrap().leave_to_user(AT + 1);
    let during = saved(record.clone());
    let entry = &during["jobs"]["intake"];
    assert_eq!(
        (&entry["arming_at"], &entry["told_at"]),
        (&AT.into(), &(AT + 1).into())
    );
    let read = InstallRecord::from_document(document(during)).unwrap();
    assert_eq!(read, record);

    let entry = record.entry_mut(Job::Intake).unwrap();
    let registration = entry.registration_mut().unwrap();
    assert!(registration.is_left_to_user() && !registration.is_armed());
    registration.end_replacing(Field::Prompt);
    registration.disarm();
    assert_eq!(registration.changed(&sent), [Field::Prompt]);
    assert_eq!(saved(record), before);
}

#[test]
fn what_an_automation_lacks_is_recorded_as_nothing() {
    let bare = Automation {
        precheck: None,
        rrule: None,
        bot: None,
        ..automation()
    };
    let written = saved(registered(Job::Intake, &bare))["jobs"]["intake"]["written"].clone();
    for field in ["precheck", "schedule", "bot", "model"] {
        assert_eq!(written[field], ABSENT, "{field}");
    }
}

#[test]
fn the_order_of_keys_does_not_change_a_digest() {
    let mut other = automation();
    other.bot.as_mut().unwrap().agent_setup =
        Some(json!({"agent": "claude", "launch": {"model": "m", "options": {}}}));
    let mut record = registered(Job::Intake, &automation());
    let entry = record.entry_mut(Job::Intake).unwrap();
    let registration = entry.registration_mut().unwrap();
    assert_eq!(registration.changed(&other), []);
}

type Change = fn(&mut Automation);

const CHANGES: [(Field, Change); 9] = [
    (Field::Name, |a| a.name += "!"),
    (Field::Prompt, |a| a.prompt += "\n"),
    (Field::Precheck, |a| {
        a.precheck.as_mut().unwrap().command += " "
    }),
    (Field::Precheck, |a| {
        a.precheck.as_mut().unwrap().timeout_seconds = 30
    }),
    (Field::Schedule, |a| {
        a.rrule = Some("FREQ=DAILY".to_string())
    }),
    (Field::Bot, |a| a.bot.as_mut().unwrap().id += "2"),
    (Field::Model, |a| {
        a.bot.as_mut().unwrap().agent_setup = Some(json!({"agent": "codex"}))
    }),
    (Field::Model, |a| a.bot.as_mut().unwrap().agent_setup = None),
    (Field::Others, |a| {
        let others = &mut a.bot.as_mut().unwrap().others;
        others.insert("resultsTo".to_string(), json!("channel"));
    }),
];

#[test]
fn each_value_that_the_user_changes_is_found() {
    let mut record = registered(Job::Intake, &automation());
    let entry = record.entry_mut(Job::Intake).unwrap();
    let registration = entry.registration_mut().unwrap();
    let mut enabled = automation();
    enabled.enabled = true;
    assert_eq!(registration.changed(&enabled), []);
    let mut all = automation();
    for (field, change) in CHANGES {
        let mut changed = automation();
        change(&mut changed);
        change(&mut all);
        assert_eq!(registration.changed(&changed), [field]);
    }
    assert_eq!(registration.changed(&all), Field::ALL);
}

/// An automation as Orca lists it. The values are made up.
fn listed() -> Value {
    json!({
        "id": "auto-1", "name": "atelier/intake", "prompt": "a\nb\n",
        "precheck": {"command": "exit 1", "timeoutSeconds": 60, "x_future": 1},
        "agentId": "claude", "createdAt": 1, "dtstart": 1, "timezone": "Asia/Seoul",
        "on": [{"event": "push", "in": "a"}, {"in": "b", "event": "push"}],
        "bot": {"botId": "bot-1", "runsIn": "new", "resultsTo": "chat", "letBotReact": false,
                "home": "here"},
        "rrule": "FREQ=HOURLY", "missedRunGraceMinutes": 720, "enabled": false,
        "launchSetup": {}, "workspaceId": "folder", "runContext": null, "updatedAt": 2,
    })
}

fn read(listed: &Value) -> Automation {
    serde_json::from_value(listed.clone()).unwrap()
}

/// What differs once `change` was made to what is listed.
fn differs(listed: &Value, change: impl FnOnce(&mut Value)) -> Vec<Field> {
    let record = registered(Job::Intake, &read(listed));
    let mut now = listed.clone();
    change(&mut now);
    let now = read(&now);
    let registration = record.entry(Job::Intake).unwrap().registration().unwrap();
    let changed = registration.changed(&now);
    assert_eq!(registration.is_untouched(&now), changed.is_empty());
    changed
}

fn put(at: &str, name: &str, value: Value) -> impl FnOnce(&mut Value) {
    let (at, name) = (at.to_string(), name.to_string());
    move |now| now.pointer_mut(&at).unwrap()[name] = value
}

fn take(at: &str, name: &str) -> impl FnOnce(&mut Value) {
    let (at, name) = (at.to_string(), name.to_string());
    move |now| {
        let object = now.pointer_mut(&at).unwrap().as_object_mut().unwrap();
        object.shift_remove(&name);
    }
}

/// Written out here, so that a change of the list in the code is found.
#[test]
fn a_value_that_orca_changes_by_itself_is_not_compared() {
    for (at, name) in [
        ("", "lastRunAt"),
        ("", "nextRunAt"),
        ("", "updatedAt"),
        ("", "enabled"),
        ("", "agentId"),
        ("", "launchSetup"),
        ("", "workspaceId"),
        ("", "runContext"),
        ("", "sourceContext"),
        ("", "executionTargetType"),
        ("", "executionTargetId"),
        ("", "executionTargetGeneration"),
        ("", "schedulerOwner"),
        ("", "createdBy"),
        ("/bot", "home"),
    ] {
        let value = match name {
            "enabled" => json!(true),
            _ => json!({"another": 3}),
        };
        assert_eq!(differs(&listed(), put(at, name, value)), [], "{name}");
        if name != "enabled" {
            assert_eq!(differs(&listed(), put(at, name, Value::Null)), [], "{name}");
            assert_eq!(differs(&listed(), take(at, name)), [], "{name}");
        }
    }
}

#[test]
fn a_value_that_the_user_can_change_is_compared() {
    use Field::{Bot, Model, Name, Others, Precheck, Prompt, Schedule};
    for (at, name, value, field) in [
        ("", "name", json!("x"), Name),
        ("", "prompt", json!("x"), Prompt),
        ("/precheck", "command", json!("x"), Precheck),
        ("/precheck", "timeoutSeconds", json!(5), Precheck),
        ("", "rrule", json!("FREQ=DAILY"), Schedule),
        ("", "dtstart", json!(2), Others),
        ("", "timezone", json!("UTC"), Others),
        ("", "timezoneExplicit", json!(true), Others),
        ("", "missedRunGraceMinutes", json!(5), Others),
        ("", "on", json!([]), Others),
        ("", "once", json!(true), Others),
        ("", "surface", json!("terminal"), Others),
        ("", "launchPreferences", json!({"model": "m"}), Others),
        ("", "agentArgs", json!("--x"), Others),
        ("", "extraAgentArgs", json!("--x"), Others),
        ("/bot", "botId", json!("bot-2"), Bot),
        ("/bot", "runsIn", json!("same"), Others),
        ("/bot", "chat", json!({"id": "c"}), Others),
        ("/bot", "resultsTo", json!({"channel": "c"}), Others),
        ("/bot", "letBotReact", json!(true), Others),
        ("/bot", "agentSetup", json!({"agent": "codex"}), Model),
        ("", "x_future", json!(1), Others),
        ("/bot", "x_future", json!(1), Others),
        ("/precheck", "x_future", json!(2), Others),
        ("", "home", json!("x"), Others),
        ("/bot", "agentId", json!("x"), Others),
    ] {
        let found = differs(&listed(), put(at, name, value));
        assert_eq!(found, [field], "{at} {name}");
    }
}

#[test]
fn the_order_counts_in_a_list_but_not_among_keys() {
    let sorted = |now: &mut Value| now.sort_all_objects();
    assert_eq!(differs(&listed(), sorted), []);
    let turned = |now: &mut Value| now["on"].as_array_mut().unwrap().reverse();
    assert_eq!(differs(&listed(), turned), [Field::Others]);
}

#[test]
fn a_null_is_another_value_than_a_missing_one() {
    for (at, name, field) in [
        ("", "agentArgs", Field::Others),
        ("/bot", "chat", Field::Others),
        ("/precheck", "x_other", Field::Others),
        ("/bot", "agentSetup", Field::Model),
    ] {
        let null = put(at, name, Value::Null);
        assert_eq!(differs(&listed(), null), [field], "{name}");
        let mut nulls = listed();
        put(at, name, Value::Null)(&mut nulls);
        assert_eq!(differs(&nulls, take(at, name)), [field], "{name}");
    }
}

#[test]
fn a_part_that_is_missing_is_not_an_empty_one() {
    let mut plain = listed();
    plain["bot"] = json!({"botId": "bot-1"});
    plain["precheck"] = json!({"command": "", "timeoutSeconds": 0});
    let without_bot = differs(&plain, take("", "bot"));
    assert_eq!(without_bot, [Field::Bot, Field::Others]);
    let without_precheck = differs(&plain, take("", "precheck"));
    assert_eq!(without_precheck, [Field::Precheck, Field::Others]);
    for name in ["bot", "precheck"] {
        let mut empty = listed();
        empty[name] = json!({});
        assert!(serde_json::from_value::<Automation>(empty).is_err());
    }
}

#[test]
fn a_registration_that_was_taken_over_knows_only_its_texts() {
    let mut record = claimed(Job::Intake);
    let entry = record.entry_mut(Job::Intake).unwrap();
    entry.adopt(&automation());
    let registration = entry.registration().unwrap();
    assert_eq!(registration.changed(&automation()), []);
    assert!(!registration.is_untouched(&automation()));
    let written = json!({"prompt": PROMPT, "precheck": PRECHECK});
    assert_eq!(saved(record)["jobs"]["intake"]["written"], written);
}

#[test]
fn a_digest_that_is_missing_or_unreadable_is_never_our_own() {
    let full = saved(registered(Job::Intake, &automation()));
    for field in Field::ALL {
        let digest = full["jobs"]["intake"]["written"][field.name()].as_str();
        let digest = digest.unwrap().strip_prefix("v1:").unwrap();
        for broken in [
            None,
            Some(Value::Null),
            Some(json!(3)),
            Some(json!("x")),
            Some(json!(digest)),
            Some(json!(format!("v2:{digest}"))),
            Some(json!("v1:x")),
        ] {
            let mut document = full.clone();
            let written = document["jobs"]["intake"]["written"].as_object_mut();
            let written = written.unwrap();
            let is_ours = broken == Some(json!("v1:x"));
            match broken {
                None => written.shift_remove(field.name()),
                Some(value) => written.insert(field.name().to_string(), value),
            };
            let record = InstallRecord::from_document(map(document)).unwrap();
            let registration = record.entry(Job::Intake).unwrap().registration().unwrap();
            let told = if is_ours { vec![field] } else { vec![] };
            assert_eq!(registration.changed(&automation()), told);
            assert!(!registration.is_untouched(&automation()));
        }
    }
    let mut document = full;
    let entry = document["jobs"]["intake"].as_object_mut().unwrap();
    entry.shift_remove("written");
    let record = InstallRecord::from_document(map(document)).unwrap();
    let registration = record.entry(Job::Intake).unwrap().registration().unwrap();
    assert_eq!(registration.changed(&automation()), []);
    assert!(!registration.is_untouched(&automation()));
}

fn map(value: Value) -> serde_json::Map<String, Value> {
    document(value)
}

#[test]
fn recording_one_value_keeps_what_the_user_changed_elsewhere() {
    let mut now = automation();
    now.prompt = "new".to_string();
    now.rrule = None;
    let mut record = registered(Job::Intake, &automation());
    let entry = record.entry_mut(Job::Intake).unwrap();
    let registration = entry.registration_mut().unwrap();
    registration.record(Field::Prompt, &now);
    assert_eq!(registration.changed(&now), [Field::Schedule]);
}

#[test]
fn fields_of_a_newer_version_survive_every_change() {
    let written = json!({"name": "x", "x_future": [1.50]});
    let entry = json!({"claimed_at": 1, "id": "auto-1", "written": written, "armed_at": 2,
                       "x_future": 12345678901234567890123u128 as f64});
    let known = json!({"schema": 1, "x_future": {"a": null},
        "jobs": {"intake": entry, "health": {"claimed_at": 1, "x_future": 3}, "x_job": "any"}});
    let mut record = InstallRecord::from_document(document(known.clone())).unwrap();
    assert_eq!(saved(record.clone()), known);

    let intake = record.entry_mut(Job::Intake).unwrap();
    let registration = intake.registration_mut().unwrap();
    registration.record(Field::Name, &automation());
    registration.arm(3);
    record.claim(Job::Health, 4);
    let health = record.entry_mut(Job::Health).unwrap();
    health.register(&automation());
    let after = saved(record.clone());
    assert_eq!(after["x_future"], known["x_future"]);
    assert_eq!(after["jobs"]["x_job"], "any");
    assert_eq!(after["jobs"]["health"]["x_future"], 3);
    assert_eq!(after["jobs"]["health"]["claimed_at"], 4);
    let (now, then) = (&after["jobs"]["intake"], &known["jobs"]["intake"]);
    assert_eq!(now["x_future"], then["x_future"]);
    assert_eq!(now["written"]["x_future"], then["written"]["x_future"]);
    assert_eq!(
        (&now["written"]["name"], &now["armed_at"]),
        (&json!(NAME), &json!(3))
    );

    record.forget(Job::Intake);
    let after = saved(record);
    let jobs: Vec<_> = after["jobs"].as_object().unwrap().keys().collect();
    assert_eq!(jobs, ["x_job", "health"]);
}

#[test]
fn a_record_in_another_form_is_not_read() {
    for jobs in [
        json!(3),
        json!(null),
        json!({"intake": null}),
        json!({"intake": {}}),
        json!({"intake": {"id": "auto-1"}}),
        json!({"intake": {"claimed_at": "1"}}),
        json!({"intake": {"claimed_at": 1, "id": 3}}),
        json!({"intake": {"claimed_at": 1, "id": ""}}),
        json!({"intake": {"claimed_at": 1, "armed_at": 2}}),
        json!({"intake": {"claimed_at": 1, "written": {}}}),
        json!({"intake": {"claimed_at": 1, "arming_at": 2}}),
        json!({"intake": {"claimed_at": 1, "told_at": 2}}),
        json!({"intake": {"claimed_at": 1, "replacing": {"prompt": "x"}}}),
        json!({"intake": {"claimed_at": 1, "id": "auto-1", "replacing": 3}}),
        json!({"intake": {"claimed_at": 1, "id": "auto-1", "written": 3}}),
        json!({"intake": {"claimed_at": 1, "id": "auto-1", "armed_at": -1}}),
    ] {
        let read = InstallRecord::from_document(document(json!({"schema": 1, "jobs": jobs})));
        assert!(read.is_err(), "{jobs}");
    }
}
