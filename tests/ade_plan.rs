mod ade_support;

use ade_support::*;
use atelier::ade::core::plan::{
    created, install, uninstall, Continue, Created, Hold, Install, Kept, Next, RecordFile, Stop,
    TextStep, Uninstall, UninstallStep, Why,
};
use atelier::ade::core::record::{Field, InstallRecord};
use atelier::ade::core::texts::{texts, Difference};
use atelier::config::core::key::Job;
use atelier::shared::store::{AtelierHome, StoreError};
use atelier::sources::orca::Automation;
use serde_json::json;
use std::fs;
use tempfile::TempDir;

fn on(automation: Automation) -> Automation {
    Automation {
        enabled: true,
        ..automation
    }
}

fn changed(job: Job, change: impl FnOnce(&mut Automation)) -> Automation {
    let mut automation = stored(job);
    change(&mut automation);
    automation
}

/// As an older version of this program wrote it.
fn older(job: Job) -> Automation {
    changed(job, |a| {
        a.prompt = format!("an older prompt\n{}", texts(job).mark);
        a.precheck.as_mut().unwrap().command = "exit 1".to_string();
    })
}

/// Another automation that carries the mark of `job`.
fn copy(job: Job) -> Automation {
    changed(job, |a| {
        a.id = "auto-copy".to_string();
        a.name = "a copy".to_string();
    })
}

/// It has the name, and no mark.
fn namesake(job: Job) -> Automation {
    changed(job, |a| {
        a.id = "auto-namesake".to_string();
        a.prompt = "no mark".to_string();
    })
}

/// What is decided does not depend on what else is in the list.
fn deciding_install(job: Job, record: &RecordFile, own: &[Automation], check: impl Fn(Install)) {
    let others = Job::ALL.into_iter().filter(|other| *other != job);
    let noise: Vec<_> = others
        .map(|job| on(stored(job)))
        .chain([on(unrelated())])
        .collect();
    for listed in [own.to_vec(), [own, &noise].concat(), [&noise, own].concat()] {
        check(install(job, record, &listed, Some(BOT)));
    }
}

fn deciding_uninstall(job: Job, record: &RecordFile, own: &[Automation], expected: &Uninstall) {
    let others = Job::ALL.into_iter().filter(|other| *other != job);
    let noise: Vec<_> = others
        .map(|job| on(stored(job)))
        .chain([on(unrelated())])
        .collect();
    for listed in [own.to_vec(), [own, &noise].concat(), [&noise, own].concat()] {
        assert_eq!(&uninstall(job, record, &listed), expected);
    }
}

fn keeps(automation: &Automation, next: Next) -> Install<'_> {
    Install::Continue(Continue {
        automation,
        adopted: false,
        prompt: TextStep::Keep,
        precheck: TextStep::Keep,
        next,
    })
}

fn assert_installs(job: Job, record: InstallRecord, own: &[Automation], expected: &Install) {
    deciding_install(job, &file(record), own, |found| {
        assert_eq!(&found, expected)
    });
}

fn step(step: UninstallStep, forgets: bool, needs_user: bool) -> Uninstall {
    Uninstall {
        steps: vec![step],
        forgets,
        needs_user,
    }
}

fn no_step(forgets: bool, needs_user: bool) -> Uninstall {
    Uninstall {
        steps: Vec::new(),
        forgets,
        needs_user,
    }
}

fn kept(automation: &Automation, why: Why) -> Kept {
    Kept {
        id: id(automation),
        name: automation.name.clone(),
        why,
    }
}

fn id(automation: &Automation) -> String {
    automation.id.clone()
}

#[test]
fn without_a_record_or_an_automation_there_is_one_to_create_and_none_to_remove() {
    for job in Job::ALL {
        assert_installs(job, nothing(), &[], &Install::Create);
        assert!(!Install::Create.needs_user());
        let none = no_step(false, false);
        deciding_uninstall(job, &file(nothing()), &[], &none);
    }
}

#[test]
fn a_marked_automation_without_a_record_belongs_to_the_user() {
    for job in Job::ALL {
        let stop = Install::Stop(Stop::NotOurs(id(&stored(job))));
        assert!(stop.needs_user());
        for (automation, left) in [(on(stored(job)), false), (stored(job), true)] {
            let own = [automation];
            assert_installs(job, nothing(), &own, &stop);
            let kept = kept(&own[0], Why::Unrecorded);
            let kept = if left {
                UninstallStep::LeaveOff(kept)
            } else {
                UninstallStep::TurnOff(kept)
            };
            deciding_uninstall(job, &file(nothing()), &own, &step(kept, false, false));
        }
    }
}

#[test]
fn a_claim_without_an_automation_is_taken_up_again_or_forgotten() {
    for job in Job::ALL {
        assert_installs(job, claimed(job), &[], &Install::Create);
        let forget = no_step(true, false);
        deciding_uninstall(job, &file(claimed(job)), &[], &forget);
    }
}

#[test]
fn a_claimed_automation_with_our_texts_is_adopted() {
    for job in Job::ALL {
        let line_ends = changed(job, |a| a.prompt = a.prompt.replace('\n', "\r\n") + "\r\n");
        for (automation, next) in [
            (stored(job), Next::Arm),
            (line_ends, Next::Arm),
            (on(stored(job)), Next::Try),
            (
                changed(job, |a| a.bot.as_mut().unwrap().id = "far".to_string()),
                Next::Hold(Hold::OtherBot),
            ),
        ] {
            let own = [automation];
            let adopted = Install::Continue(Continue {
                automation: &own[0],
                adopted: true,
                prompt: TextStep::Keep,
                precheck: TextStep::Keep,
                next,
            });
            assert_installs(job, claimed(job), &own, &adopted);
        }
    }
}

#[test]
fn a_claimed_automation_with_other_texts_belongs_to_the_user() {
    for job in Job::ALL {
        for automation in [
            changed(job, |a| a.prompt.insert(0, 'x')),
            changed(job, |a| a.precheck.as_mut().unwrap().command += "x"),
            changed(job, |a| a.precheck.as_mut().unwrap().timeout_seconds = 5),
            changed(job, |a| a.precheck = None),
        ] {
            let stop = Install::Stop(Stop::NotOurs(id(&automation)));
            assert_installs(job, claimed(job), &[automation], &stop);
        }
    }
}

#[test]
fn a_claimed_automation_is_turned_off_but_never_removed() {
    for job in Job::ALL {
        for automation in [stored(job), changed(job, |a| a.prompt.insert(0, 'x'))] {
            let kept = kept(&automation, Why::Unrecorded);
            let off = UninstallStep::LeaveOff(kept.clone());
            let turn_off = UninstallStep::TurnOff(kept);
            let record = file(claimed(job));
            deciding_uninstall(
                job,
                &record,
                &[on(automation.clone())],
                &step(turn_off, true, false),
            );
            deciding_uninstall(job, &record, &[automation], &step(off, true, false));
        }
    }
}

#[test]
fn several_marked_automations_without_an_id_stop_everything() {
    for job in Job::ALL {
        let own = [stored(job), on(copy(job)), namesake(job)];
        let stop = || Stop::Several(vec![id(&own[0]), id(&own[1])]);
        for record in [nothing(), claimed(job)] {
            assert_installs(job, record.clone(), &own, &Install::Stop(stop()));
            let stopped = step(UninstallStep::Stop(stop()), false, true);
            deciding_uninstall(job, &file(record), &own, &stopped);
        }
    }
}

#[test]
fn an_automation_that_lost_its_mark_prevents_a_second_one() {
    for job in Job::ALL {
        let own = [namesake(job)];
        let ids = vec![id(&own[0])];
        for (record, forgets) in [(nothing(), false), (claimed(job), true)] {
            let stop = Install::Stop(Stop::SameName(ids.clone()));
            assert_installs(job, record.clone(), &own, &stop);
            let left = step(UninstallStep::LeaveSameName(ids.clone()), forgets, false);
            deciding_uninstall(job, &file(record), &own, &left);
        }
    }
}

#[test]
fn an_automation_that_the_user_removed_is_not_made_again() {
    for job in Job::ALL {
        let gone = Install::Gone(id(&stored(job)));
        assert!(!gone.needs_user());
        for record in [registered(job, &stored(job)), armed(job, &stored(job))] {
            let copied = UninstallStep::LeaveOff(kept(&copy(job), Why::Unrecorded));
            let named = UninstallStep::LeaveSameName(vec![id(&namesake(job))]);
            for (own, forget) in [
                (vec![], no_step(true, false)),
                (vec![copy(job)], step(copied, true, false)),
                (vec![namesake(job)], step(named, true, false)),
            ] {
                assert_installs(job, record.clone(), &own, &gone);
                deciding_uninstall(job, &file(record.clone()), &own, &forget);
            }
        }
    }
}

#[test]
fn only_an_automation_that_was_never_armed_is_armed() {
    for job in Job::ALL {
        let (off, on) = (stored(job), on(stored(job)));
        for (record, automation, next) in [
            (registered(job, &off), &off, Next::Arm),
            (registered(job, &off), &on, Next::Try),
            (armed(job, &off), &off, Next::LeaveOff),
            (armed(job, &off), &on, Next::LeaveOn),
        ] {
            let expected = keeps(automation, next);
            assert!(!expected.needs_user());
            // An ID is known, so another mark does not matter.
            let own = [automation.clone(), copy(job)];
            assert_installs(job, record.clone(), &own, &expected);

            let remove = UninstallStep::Remove { id: id(automation) };
            let copied = UninstallStep::LeaveOff(kept(&own[1], Why::Unrecorded));
            let expected = Uninstall {
                steps: vec![remove, copied],
                ..no_step(true, false)
            };
            deciding_uninstall(job, &file(record), &own, &expected);
        }
    }
}

#[test]
fn each_text_is_kept_recorded_replaced_or_left_on_its_own() {
    let ways = |job: Job| {
        let (now, before) = (stored(job), older(job));
        let edited = changed(job, |a| {
            a.prompt.insert(0, 'x');
            a.precheck.as_mut().unwrap().command += "x";
        });
        [
            (now.clone(), now.clone(), TextStep::Keep),
            (before.clone(), now, TextStep::Record),
            (before.clone(), before.clone(), TextStep::Replace),
            (before, edited, TextStep::Edited),
        ]
    };
    for job in Job::ALL {
        for (prompt_written, prompt_now, prompt) in ways(job) {
            for (precheck_written, precheck_now, precheck) in ways(job) {
                let written = Automation {
                    precheck: precheck_written.precheck.clone(),
                    ..prompt_written.clone()
                };
                let now = Automation {
                    precheck: precheck_now.precheck.clone(),
                    ..prompt_now.clone()
                };
                let edited = [prompt, precheck].contains(&TextStep::Edited);
                let arming = if edited {
                    Next::Hold(Hold::TextEdited)
                } else {
                    Next::Arm
                };
                let (off, on) = (now.clone(), on(now));
                for (record, automation, next) in [
                    (registered(job, &written), &off, arming),
                    (registered(job, &written), &on, Next::Try),
                    (armed(job, &written), &off, Next::LeaveOff),
                    (armed(job, &written), &on, Next::LeaveOn),
                ] {
                    let own = [automation.clone()];
                    let expected = Install::Continue(Continue {
                        automation,
                        adopted: false,
                        prompt,
                        precheck,
                        next,
                    });
                    assert_eq!(expected.needs_user(), next == Next::Hold(Hold::TextEdited));
                    assert_installs(job, record, &own, &expected);
                }
            }
        }
    }
}

#[test]
fn a_text_that_was_being_written_is_old_new_or_unknown() {
    for job in Job::ALL {
        let mut record = armed(job, &older(job));
        let sent = changed(job, |a| a.prompt = "from a version between".to_string());
        let entry = record.entry_mut(job).unwrap();
        let registration = entry.registration_mut().unwrap();
        registration.begin_replacing(Field::Prompt, &sent);
        for (prompt, step) in [
            (older(job).prompt, TextStep::Replace),
            (sent.prompt, TextStep::Replace),
            (stored(job).prompt, TextStep::Record),
            ("anything else".to_string(), TextStep::Unknown),
        ] {
            for enabled in [true, false] {
                let own = [Automation {
                    prompt: prompt.clone(),
                    enabled,
                    ..stored(job)
                }];
                let next = match (step, enabled) {
                    (TextStep::Unknown, _) => Next::Hold(Hold::TextUnknown),
                    (_, true) => Next::LeaveOn,
                    (_, false) => Next::LeaveOff,
                };
                let expected = Install::Continue(Continue {
                    automation: &own[0],
                    adopted: false,
                    prompt: step,
                    precheck: TextStep::Record,
                    next,
                });
                assert_installs(job, record.clone(), &own, &expected);
            }
        }
    }
}

#[test]
fn an_automation_that_was_being_turned_on_is_not_turned_on_again() {
    for job in Job::ALL {
        let (off, on) = (stored(job), on(stored(job)));
        let mut record = registered(job, &off);
        let entry = record.entry_mut(job).unwrap();
        entry.registration_mut().unwrap().begin_arming(AT);
        for (automation, next) in [(&off, Next::LeaveCut), (&on, Next::Try)] {
            let own = std::slice::from_ref(automation);
            assert_installs(job, record.clone(), own, &keeps(automation, next));
        }
        let entry = record.entry_mut(job).unwrap();
        entry.registration_mut().unwrap().leave_to_user(AT);
        let own = std::slice::from_ref(&off);
        assert_installs(job, record, own, &keeps(&off, Next::LeaveTold));
    }
}

#[test]
fn a_stored_text_that_orca_tidied_is_not_replaced_again() {
    let job = Job::Intake;
    let tidied = changed(job, |a| {
        a.prompt = a.prompt.replace('\n', "\r\n");
        a.precheck.as_mut().unwrap().command += " ";
    });
    let record = registered(job, &tidied);
    assert_installs(
        job,
        record,
        std::slice::from_ref(&tidied),
        &keeps(&tidied, Next::Arm),
    );
}

type Change = fn(&mut Automation);

const CHANGES: [(Field, Change); 7] = [
    (Field::Name, |a| a.name += "!"),
    (Field::Prompt, |a| a.prompt.insert(0, 'x')),
    (Field::Precheck, |a| {
        a.precheck.as_mut().unwrap().timeout_seconds = 5
    }),
    (Field::Schedule, |a| {
        a.rrule = Some("FREQ=DAILY".to_string())
    }),
    (Field::Bot, |a| {
        a.bot.as_mut().unwrap().id = "bot-2".to_string()
    }),
    (Field::Model, |a| {
        a.bot.as_mut().unwrap().agent_setup = Some(json!({"agent": "codex"}))
    }),
    (Field::Others, |a| {
        a.others.insert("timezone".to_string(), json!("UTC"));
    }),
];

#[test]
fn an_automation_that_was_taken_over_is_turned_off_instead_of_removed() {
    for job in Job::ALL {
        let mut record = claimed(job);
        record.entry_mut(job).unwrap().adopt(&stored(job));
        assert_installs(
            job,
            record.clone(),
            &[stored(job)],
            &keeps(&stored(job), Next::Arm),
        );
        let off = kept(&stored(job), Why::Unrecorded);
        let off = step(UninstallStep::TurnOff(off), true, false);
        deciding_uninstall(job, &file(record), &[on(stored(job))], &off);
    }
}

#[test]
fn an_automation_that_the_user_changed_is_turned_off_instead_of_removed() {
    for job in Job::ALL {
        for (field, change) in CHANGES {
            let now = changed(job, change);
            for record in [registered(job, &stored(job)), armed(job, &stored(job))] {
                let kept = kept(&now, Why::Changed(vec![field]));
                let off = UninstallStep::LeaveOff(kept.clone());
                let turn_off = UninstallStep::TurnOff(kept);
                let record = file(record);
                deciding_uninstall(
                    job,
                    &record,
                    &[on(now.clone())],
                    &step(turn_off, true, false),
                );
                deciding_uninstall(
                    job,
                    &record,
                    std::slice::from_ref(&now),
                    &step(off, true, false),
                );
            }
        }
    }
}

#[test]
fn other_changes_of_the_user_do_not_stop_a_new_text() {
    let job = Job::Intake;
    for (field, change) in CHANGES {
        if [Field::Prompt, Field::Precheck].contains(&field) {
            continue;
        }
        let mut now = on(older(job));
        change(&mut now);
        let expected = Install::Continue(Continue {
            automation: &now,
            adopted: false,
            prompt: TextStep::Replace,
            precheck: TextStep::Replace,
            next: Next::LeaveOn,
        });
        let record = armed(job, &older(job));
        let own = [now.clone()];
        assert_installs(job, record, &own, &expected);
    }
}

#[test]
fn only_an_automation_of_the_chosen_bot_is_armed() {
    let job = Job::Intake;
    let far = changed(job, |a| a.bot.as_mut().unwrap().id = "far".to_string());
    let botless = changed(job, |a| a.bot = None);
    for (automation, chosen, next) in [
        (stored(job), Some(BOT), Next::Arm),
        (stored(job), Some("far"), Next::Hold(Hold::OtherBot)),
        (stored(job), None, Next::Hold(Hold::OtherBot)),
        (far.clone(), Some(BOT), Next::Hold(Hold::OtherBot)),
        (botless.clone(), Some(BOT), Next::Hold(Hold::OtherBot)),
        (botless, None, Next::Hold(Hold::OtherBot)),
    ] {
        let listed = [automation];
        let record = file(registered(job, &listed[0]));
        let found = install(job, &record, &listed, chosen);
        assert_eq!(found, keeps(&listed[0], next));
        assert_eq!(found.needs_user(), next != Next::Arm);

        let made = Created::Stored {
            automation: &listed[0],
            difference: Difference::Same,
            hold: (next != Next::Arm).then_some(Hold::OtherBot),
        };
        assert_eq!(created(job, &listed, chosen), made);
    }
    let listed = [on(far)];
    let record = file(armed(job, &listed[0]));
    let found = install(job, &record, &listed, Some(BOT));
    assert_eq!(found, keeps(&listed[0], Next::LeaveOn));
}

#[test]
fn a_request_for_another_bot_is_noticed() {
    let job = Job::Intake;
    let listed = [on(stored(job))];
    let record = file(armed(job, &listed[0]));
    let found = install(job, &record, &listed, Some(BOT));
    assert!(!found.has_other_bot(BOT));
    assert!(found.has_other_bot("bot-2"));
    assert!(!Install::Create.has_other_bot("bot-2"));
}

#[test]
fn a_new_automation_is_armed_only_as_it_was_sent() {
    for job in Job::ALL {
        for (automation, difference) in [
            (stored(job), Difference::Same),
            (
                changed(job, |a| a.prompt = a.prompt.replace('\n', "\r\n")),
                Difference::Tolerated,
            ),
            (
                changed(job, |a| a.precheck.as_mut().unwrap().command += " "),
                Difference::Tolerated,
            ),
            (
                changed(job, |a| a.prompt.insert(0, 'x')),
                Difference::Changed,
            ),
            (
                changed(job, |a| a.precheck.as_mut().unwrap().command += ";"),
                Difference::Changed,
            ),
            (changed(job, |a| a.precheck = None), Difference::Changed),
        ] {
            let listed = [unrelated(), automation];
            let changed = difference == Difference::Changed;
            let expected = Created::Stored {
                automation: &listed[1],
                difference,
                hold: changed.then_some(Hold::StoredDifferently),
            };
            assert_eq!(created(job, &listed, Some(BOT)), expected);
        }
    }
}

#[test]
fn a_new_automation_that_is_not_there_as_expected_is_told_apart() {
    for job in Job::ALL {
        let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        let found = [unrelated()];
        assert_eq!(created(job, &found, Some(BOT)), Created::Missing);
        let found = [unrelated(), namesake(job)];
        let lost = Created::MarkLost(ids(&["auto-namesake"]));
        assert_eq!(created(job, &found, Some(BOT)), lost);
        let found = [copy(job), stored(job)];
        let several = Created::Several(vec!["auto-copy".to_string(), id(&stored(job))]);
        assert_eq!(created(job, &found, Some(BOT)), several);
        let found = [on(stored(job))];
        let on = Created::AlreadyOn(&found[0]);
        assert_eq!(created(job, &found, Some(BOT)), on);
    }
}

#[test]
fn a_record_that_cannot_be_used_changes_only_what_carries_a_mark() {
    for job in Job::ALL {
        let own = [on(stored(job))];
        let (broken, newer) = (RecordFile::Broken, RecordFile::Newer);
        for listed in [&[][..], &own] {
            for (record, stop) in [(&broken, Stop::BrokenRecord), (&newer, Stop::NewerRecord)] {
                deciding_install(job, record, listed, |found| {
                    assert_eq!(found, Install::Stop(stop.clone()));
                });
            }
            let stopped = step(UninstallStep::Stop(Stop::NewerRecord), false, true);
            deciding_uninstall(job, &newer, listed, &stopped);
        }
        let turn_off = UninstallStep::TurnOff(kept(&own[0], Why::Unrecorded));
        deciding_uninstall(job, &broken, &own, &step(turn_off, false, true));
        let none = no_step(false, true);
        deciding_uninstall(job, &broken, &[], &none);
    }
}

#[test]
fn a_record_file_is_missing_broken_newer_or_read() {
    let home = TempDir::new().unwrap();
    let folder = AtelierHome::new(Some(home.path().into())).unwrap();
    let document = folder.document("install.json", 1);
    let read = || RecordFile::from_read(document.read());
    assert_eq!(read(), RecordFile::Read(InstallRecord::default()));
    fs::create_dir(home.path().join(".atelier")).unwrap();
    let path = home.path().join(".atelier/install.json");
    for (content, expected) in [
        (r#"{"schema": 1}"#, file(nothing())),
        ("", RecordFile::Broken),
        ("{", RecordFile::Broken),
        ("{}", RecordFile::Broken),
        (
            r#"{"schema": 1, "jobs": {"intake": {}}}"#,
            RecordFile::Broken,
        ),
        (r#"{"schema": 2, "jobs": 3}"#, RecordFile::Newer),
    ] {
        fs::write(&path, content).unwrap();
        assert_eq!(read(), expected, "{content}");
    }
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(read(), RecordFile::Broken);
    let lost = RecordFile::from_read(Err(StoreError::Home));
    assert_eq!(lost, RecordFile::Broken);
}

/// Follows an install that stops at each place and starts again.
#[test]
fn an_install_that_was_cut_goes_on_from_what_is_left() {
    for job in Job::ALL {
        let mut record = nothing();
        assert_installs(job, record.clone(), &[], &Install::Create);

        // Cut after the claim.
        record.claim(job, AT);
        assert_installs(job, record.clone(), &[], &Install::Create);

        // Cut after the automation was made, or its answer was lost.
        let made = [stored(job)];
        let listed = install(job, &file(record.clone()), &made, Some(BOT));
        assert!(matches!(
            listed,
            Install::Continue(Continue { adopted: true, .. })
        ));
        assert_eq!(created(job, &[], Some(BOT)), Created::Missing);

        // Cut after it was turned on.
        record.entry_mut(job).unwrap().register(&made[0]);
        let enabled = [on(stored(job))];
        let expected = keeps(&enabled[0], Next::Try);
        assert_installs(job, record.clone(), &enabled, &expected);

        // Cut after a new text was stored.
        let mut record = armed(job, &on(older(job)));
        let expected = Install::Continue(Continue {
            automation: &enabled[0],
            adopted: false,
            prompt: TextStep::Record,
            precheck: TextStep::Record,
            next: Next::LeaveOn,
        });
        assert_installs(job, record.clone(), &enabled, &expected);
        let entry = record.entry_mut(job).unwrap();
        let registration = entry.registration_mut().unwrap();
        for field in [Field::Prompt, Field::Precheck] {
            registration.record(field, &enabled[0]);
        }
        let expected = keeps(&enabled[0], Next::LeaveOn);
        assert_installs(job, record.clone(), &enabled, &expected);

        // Cut after it was removed.
        let forget = no_step(true, false);
        deciding_uninstall(job, &file(record.clone()), &[], &forget);
        record.forget(job);
        assert_installs(job, record, &[], &Install::Create);
    }
}
