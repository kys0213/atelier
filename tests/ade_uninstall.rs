//! `ade plugin uninstall` with Orca in memory.

mod ade_support;

use ade_support::dialog::{assert_says, Answers, Said};
use ade_support::orca::{until_killed, Fault, Meanwhile, World, FAULTS};
use ade_support::{armed, change_lookalikes, claimed, lookalikes, nothing};
use ade_support::{registered, stored, theirs, unrelated};
use atelier::ade::commands::install::{self, Mode};
use atelier::ade::commands::uninstall::{run, Call};
use atelier::ade::core::install::Installer;
use atelier::ade::core::record::{Field, InstallRecord};
use atelier::ade::core::texts::texts;
use atelier::ade::core::uninstall::Uninstaller;
use atelier::config::core::key::Job;
use atelier::sources::orca::Automation;
use serde_json::{json, Value};

const INTAKE: Job = Job::Intake;
const HEALTH: Job = Job::Health;

fn answering(world: &World, mode: Mode, given: &[&str], before: &dyn Fn()) -> Said {
    let files = world.files();
    let call = Call {
        uninstaller: Uninstaller {
            orca: world,
            files: &files,
        },
        mode,
    };
    let mut answers = Answers {
        given: given.to_vec(),
        before,
    };
    Said::by(|output| run(&call, &mut answers, output))
}

fn apply(world: &World) -> Said {
    answering(world, Mode::Apply, &[], &|| {})
}

fn on(automation: Automation) -> Automation {
    Automation {
        enabled: true,
        ..automation
    }
}

fn changed(automation: Automation) -> Automation {
    Automation {
        rrule: Some("theirs".to_string()),
        ..automation
    }
}

fn world(record: Value, automations: &[Automation]) -> World {
    let world = World::new();
    world.write("install.json", record);
    *world.automations.borrow_mut() = automations.to_vec();
    world
}

fn saved(record: InstallRecord) -> Value {
    Value::Object(record.into_document())
}

/// Both automations are on, and as this program wrote them.
fn whole() -> World {
    let mut record = armed(INTAKE, &stored(INTAKE));
    record.claim(HEALTH, 1);
    let entry = record.entry_mut(HEALTH).unwrap();
    entry.register(&stored(HEALTH));
    entry.registration_mut().unwrap().arm(2);
    let automations = Job::ALL.map(|job| on(stored(job)));
    world(
        saved(record),
        &[&automations[..], &[on(unrelated())]].concat(),
    )
}

/// The user changed the schedule of `health`.
fn mixed() -> World {
    let world = whole();
    world.change(HEALTH, |a| a.rrule = Some("theirs".to_string()));
    world
}

fn left(world: &World) -> Vec<(String, bool)> {
    let automations = world.automations.borrow();
    let states = automations.iter().map(|a| (a.id.clone(), a.enabled));
    states.filter(|(id, _)| id != "auto-other").collect()
}

fn jobs(world: &World) -> Value {
    world.json("install.json")["jobs"].clone()
}

#[test]
fn what_is_unchanged_is_removed_and_the_rest_is_kept() {
    let world = whole();
    let config = json!({"schema": 1, "repos": ["example-org/app"]});
    world.write("config.json", &config);
    let said = apply(&world);
    let parts = [
        "지운 자동화: atelier/intake (ID auto-intake)",
        "지운 자동화: atelier/health (ID auto-health)",
        "실행 기록도 함께 지워집니다",
        "~/.local/bin/atelier",
        "~/.atelier",
    ];
    assert_says(&said, 0, &parts);
    assert_eq!(
        world.changes(),
        ["remove auto-intake", "remove auto-health"]
    );
    assert_eq!(jobs(&world), json!({}));
    assert_eq!(world.json("config.json"), config);
    assert_eq!(*world.automations.borrow(), [on(unrelated())]);

    let again = apply(&world);
    assert_says(&again, 0, &["바꿀 것이 없습니다"]);
    assert_eq!(world.changes(), [""; 0]);
}

#[test]
fn a_value_without_a_name_here_is_the_users_own_once_it_is_changed() {
    let of_bot = |name: &'static str, value: Value| (true, name, value);
    for (is_of_bot, name, value) in [
        of_bot("resultsTo", json!("channel")),
        of_bot("runsIn", json!("same")),
        of_bot("letBotReact", json!(true)),
        (false, "timezone", json!("UTC")),
        (false, "missedRunGraceMinutes", json!(5)),
        (false, "on", json!({"event": "push"})),
        (false, "x_future", json!(1)),
    ] {
        let world = whole();
        world.change(HEALTH, |a| {
            let others = if is_of_bot {
                &mut a.bot.as_mut().unwrap().others
            } else {
                &mut a.others
            };
            others.insert(name.to_string(), value);
        });
        let said = apply(&world);
        assert_says(&said, 0, &["직접 고친 값: 그 밖의 설정"]);
        assert_eq!(world.changes(), ["remove auto-intake", "off auto-health"]);
    }
}

#[test]
fn an_automation_without_a_known_digest_is_only_turned_off() {
    let full = saved(armed(INTAKE, &stored(INTAKE)));
    let mut without = full.clone();
    let written = &mut without["jobs"]["intake"]["written"];
    written.as_object_mut().unwrap().shift_remove("others");
    let mut newer = full.clone();
    let digest = &mut newer["jobs"]["intake"]["written"]["others"];
    *digest = json!(digest.as_str().unwrap().replace("v1:", "v2:"));
    let mut taken_over = claimed(INTAKE);
    let entry = taken_over.entry_mut(INTAKE).unwrap();
    entry.adopt(&stored(INTAKE));
    entry.registration_mut().unwrap().arm(1);
    for record in [without, newer, saved(taken_over)] {
        let world = world(record, &[on(stored(INTAKE))]);
        let said = apply(&world);
        assert_says(&said, 0, &["고쳤는지 알 수 없어"]);
        assert!(!said.out.contains("직접 고친 값"), "{}", said.out);
        assert_eq!(world.changes(), ["off auto-intake"]);
    }
}

#[test]
fn what_the_user_changed_is_turned_off_and_told_apart() {
    let world = mixed();
    let said = apply(&world);
    let parts = [
        "지운 자동화: atelier/intake (ID auto-intake)",
        "끄기만 한 자동화: atelier/health (ID auto-health)",
        "직접 고친 값: 주기",
        "Orca에서 먼저 지우세요",
    ];
    assert_says(&said, 0, &parts);
    assert_eq!(world.changes(), ["remove auto-intake", "off auto-health"]);
    assert_eq!(left(&world), [("auto-health".to_string(), false)]);
    assert_eq!(jobs(&world), json!({}));
}

#[test]
fn each_state_of_one_job_has_its_end() {
    struct Case {
        record: InstallRecord,
        automations: Vec<Automation>,
        code: i32,
        told: &'static str,
        calls: Vec<&'static str>,
        forgets: bool,
    }
    let ours = || stored(INTAKE);
    let twin = Automation {
        id: "twin".to_string(),
        ..on(ours())
    };
    let namesake = Automation {
        prompt: "no mark".to_string(),
        ..on(ours())
    };
    let case = |record, automations, code, told, calls, forgets| Case {
        record,
        automations,
        code,
        told,
        calls,
        forgets,
    };
    let cases = [
        case(nothing(), vec![], 0, "바꿀 것이 없습니다", vec![], true),
        case(
            nothing(),
            vec![on(ours())],
            0,
            "끄기만 한",
            vec!["off auto-intake"],
            true,
        ),
        case(nothing(), vec![ours()], 0, "이미 꺼져", vec![], true),
        case(claimed(INTAKE), vec![], 0, "기록", vec![], true),
        case(
            claimed(INTAKE),
            vec![on(ours())],
            0,
            "끄기만 한",
            vec!["off auto-intake"],
            true,
        ),
        case(claimed(INTAKE), vec![ours()], 0, "이미 꺼져", vec![], true),
        case(
            claimed(INTAKE),
            vec![ours(), twin.clone()],
            1,
            "auto-intake, twin",
            vec![],
            false,
        ),
        case(
            nothing(),
            vec![namesake.clone()],
            0,
            "auto-intake",
            vec![],
            true,
        ),
        case(
            claimed(INTAKE),
            vec![namesake],
            0,
            "auto-intake",
            vec![],
            true,
        ),
        case(registered(INTAKE, &ours()), vec![], 0, "기록", vec![], true),
        case(
            registered(INTAKE, &ours()),
            vec![ours()],
            0,
            "지운",
            vec!["remove auto-intake"],
            true,
        ),
        case(
            registered(INTAKE, &ours()),
            vec![on(ours()), twin],
            0,
            "지운",
            vec!["remove auto-intake", "off twin"],
            true,
        ),
        case(
            armed(INTAKE, &ours()),
            vec![ours()],
            0,
            "지운",
            vec!["remove auto-intake"],
            true,
        ),
        case(
            armed(INTAKE, &ours()),
            vec![on(ours())],
            0,
            "지운",
            vec!["remove auto-intake"],
            true,
        ),
        case(
            armed(INTAKE, &ours()),
            vec![changed(ours())],
            0,
            "이미 꺼져",
            vec![],
            true,
        ),
        case(
            armed(INTAKE, &ours()),
            vec![on(changed(ours()))],
            0,
            "끄기만 한",
            vec!["off auto-intake"],
            true,
        ),
    ];
    for (index, case) in cases.into_iter().enumerate() {
        let world = world(saved(case.record), &case.automations);
        let said = apply(&world);
        assert_says(&said, case.code, &[case.told]);
        assert_eq!(world.changes(), case.calls, "{index}");
        let entry = &jobs(&world)["intake"];
        assert_eq!(entry.is_null(), case.forgets, "{index}: {entry}");
    }
}

#[test]
fn a_record_without_its_automation_tells_about_the_profile_before_it_goes() {
    const PROFILE: &str = "등록한 profile에서 실행하세요";
    for record in [claimed(INTAKE), registered(INTAKE, &stored(INTAKE))] {
        let world = world(saved(record), &[]);
        let shown = answering(&world, Mode::Show, &[], &|| {});
        assert_says(&shown, 0, &["설치 기록만 지움", PROFILE]);
        assert_ne!(jobs(&world), json!({}));
        let said = apply(&world);
        assert_says(&said, 0, &["설치 기록만 지웠습니다", PROFILE]);
        assert_eq!(said.out.matches(PROFILE).count(), 2, "{}", said.out);
        assert_eq!(jobs(&world), json!({}));
        assert!(!apply(&world).out.contains("profile"));
    }
    let world = world(
        saved(registered(INTAKE, &stored(INTAKE))),
        &[stored(INTAKE)],
    );
    assert!(!apply(&world).out.contains("profile"));
}

#[test]
fn nothing_changes_before_a_yes() {
    let world = mixed();
    let before = (
        world.json("install.json"),
        world.automations.borrow().clone(),
    );
    for given in [&[][..], &[""], &["n"]] {
        let said = answering(&world, Mode::Ask, given, &|| {});
        let parts = ["계속할까요? [y/N]", "아무것도 바꾸지 않았습니다"];
        assert_says(&said, 1, &parts);
    }
    let shown = answering(&world, Mode::Show, &[], &|| {});
    let parts = [
        "자동화 atelier/intake (ID auto-intake): 지움",
        "자동화 atelier/health (ID auto-health): 끄기만 함",
        "직접 고친 값: 주기",
        "실행 기록도 함께 지워집니다",
        "아무것도 바꾸지 않았습니다",
    ];
    assert_says(&shown, 0, &parts);
    assert!(!shown.out.contains("계속할까요?") && !shown.out.contains("지운 자동화"));
    assert_eq!(world.changes(), [""; 0]);
    let after = (
        world.json("install.json"),
        world.automations.borrow().clone(),
    );
    assert_eq!(after, before);

    assert_says(
        &answering(&world, Mode::Ask, &["y"], &|| {}),
        0,
        &["지운 자동화"],
    );
}

/// Without a terminal and without `--yes`.
#[test]
fn a_plan_that_nobody_could_confirm_is_no_success() {
    let unasked = |world: &World| answering(world, Mode::Unasked, &[], &|| {});
    let world = mixed();
    let record = jobs(&world);
    let parts = ["지움", "`--yes`", "아무것도 바꾸지 않았습니다"];
    assert_says(&unasked(&world), 1, &parts);
    assert_eq!((world.changes(), jobs(&world)), (vec![], record));

    assert_says(&apply(&world), 0, &[]);
    world.changes();
    assert_says(&unasked(&world), 0, &["바꿀 것이 없습니다", "이미 꺼져"]);
    world.automations.borrow_mut().push(copy("one", true));
    world.automations.borrow_mut().push(copy("two", true));
    assert_says(&unasked(&world), 1, &["할 일:", "one, two"]);
    assert_eq!(world.changes(), [""; 0]);
}

#[test]
fn an_automation_that_changes_while_the_question_waits_is_not_removed() {
    let world = whole();
    let edit = || world.change(INTAKE, |a| a.prompt.insert(0, 'x'));
    let said = answering(&world, Mode::Ask, &["y"], &edit);
    assert_says(&said, 1, &["실패:", "아무것도 바꾸지 않았습니다"]);
    assert_eq!(world.changes(), [""; 0]);
}

#[test]
fn a_new_automation_with_our_mark_or_name_stops_the_uninstall() {
    let marked: Meanwhile = |world| world.automations.borrow_mut().push(copy("twin", true));
    let namesake: Meanwhile = |world| {
        world.automations.borrow_mut().push(Automation {
            name: texts(INTAKE).name.to_string(),
            ..unrelated()
        });
    };
    for meanwhile in [marked, namesake] {
        let world = whole();
        let said = answering(&world, Mode::Ask, &["y"], &|| meanwhile(&world));
        assert_says(&said, 1, &["실패:", "아무것도 바꾸지 않았습니다"]);
        assert_eq!(world.changes(), [""; 0]);
    }
    // Only the record knows this one.
    let world = whole();
    let edit = |a: &mut Automation| {
        a.prompt = "mine".to_string();
        a.name = "mine".to_string();
    };
    world.change(INTAKE, edit);
    let off = || {
        let mut automations = world.automations.borrow_mut();
        automations[0].enabled = false;
    };
    let said = answering(&world, Mode::Ask, &["y"], &off);
    assert_says(&said, 1, &["실패:"]);
    assert_eq!(world.changes(), [""; 0]);
}

#[test]
fn automations_that_are_not_ours_neither_stop_an_uninstall_nor_change() {
    for record in [None, Some("{")] {
        let world = whole();
        world
            .automations
            .borrow_mut()
            .retain(|a| a.id != "auto-other");
        world.automations.borrow_mut().extend(lookalikes());
        if let Some(broken) = record {
            world.write("install.json", broken);
        }
        let said = answering(&world, Mode::Ask, &["y"], &|| change_lookalikes(&world));
        let expected = World::new();
        *expected.automations.borrow_mut() = lookalikes();
        change_lookalikes(&expected);
        assert_eq!(theirs(&world), expected.automations.take());
        let changes = world.changes();
        if record.is_none() {
            assert_says(&said, 0, &["지운 자동화"]);
            assert_eq!(changes, ["remove auto-intake", "remove auto-health"]);
        } else {
            assert_says(&said, 1, &["끄기만 한"]);
            assert_eq!(changes, ["off auto-intake", "off auto-health"]);
        }
    }
}

#[test]
fn nothing_to_do_needs_no_question() {
    let world = World::new();
    let said = answering(&world, Mode::Ask, &[], &|| {});
    assert_says(&said, 0, &["바꿀 것이 없습니다"]);
    assert!(!said.out.contains("계속할까요?"));
    assert!(!world.path("").exists());
}

#[test]
fn a_broken_record_removes_nothing_and_is_kept() {
    for content in ["{", "", r#"{"schema": 1, "jobs": {"intake": {"id": "a"}}}"#] {
        let world = whole();
        world.write("install.json", content);
        let said = apply(&world);
        assert_says(&said, 1, &["할 일:", "install.json", "끄기만 한"]);
        assert!(!said.out.contains("지운 자동화"));
        assert_eq!(world.changes(), ["off auto-intake", "off auto-health"]);
        let kept = std::fs::read_to_string(world.path("install.json")).unwrap();
        assert_eq!(kept, content);

        let again = apply(&world);
        assert_says(&again, 1, &["할 일:", "이미 꺼져"]);
        assert!(!again.out.contains("바꿀 것이 없습니다"), "{}", again.out);
        assert_eq!(world.changes(), [""; 0]);
    }
}

#[test]
fn copies_and_a_broken_record_leave_everything_as_it_is() {
    let world = whole();
    world.write("install.json", "{");
    let twin = Automation {
        id: "twin".to_string(),
        ..on(stored(INTAKE))
    };
    world.automations.borrow_mut().push(twin);
    assert_says(&apply(&world), 1, &["auto-intake, twin"]);
    assert_eq!(world.changes(), ["off auto-health"]);
}

#[test]
fn nothing_is_planned_from_what_cannot_be_read() {
    type Case = (fn(&World), &'static str);
    let cases: [Case; 4] = [
        (|world| world.running.set(false), "할 일: Orca가 실행 중이"),
        (|world| world.fail(1, Fault::NotDone), "실패:"),
        (|world| world.write("config.json", "{"), "실패:"),
        (
            |world| world.write("install.json", json!({"schema": 2})),
            "업데이트",
        ),
    ];
    for (spoil, told) in cases {
        for mode in [Mode::Apply, Mode::Ask, Mode::Show, Mode::Unasked] {
            let world = whole();
            spoil(&world);
            let said = answering(&world, mode, &["y"], &|| {});
            let again = "다시 실행하세요: atelier ade plugin uninstall --orca";
            assert_says(&said, 1, &[told, again, "바꾸지 않았습니다"]);
            assert_eq!((world.changes(), left(&world).len()), (vec![], 2));
        }
    }
}

#[test]
fn what_cannot_be_removed_is_told_and_the_other_job_goes_on() {
    for fault in [Fault::Refused, Fault::NotDone] {
        let world = whole();
        world.fail_on("remove auto-intake", fault);
        let said = apply(&world);
        let parts = [
            "실패: atelier/intake",
            "auto-intake",
            "Orca에서 직접 지우거나 끄세요",
            "지운 자동화: atelier/health",
        ];
        assert_says(&said, 1, &parts);
        assert_eq!(left(&world), [("auto-intake".to_string(), true)]);
        assert!(jobs(&world)["intake"].is_object());
        assert!(!said.out.contains("~/.local/bin/atelier"), "{}", said.out);
    }
    let world = mixed();
    world
        .automations
        .borrow_mut()
        .retain(|a| a.id != "auto-intake");
    world.fail_on("off auto-health", Fault::Refused);
    let told = [
        "실패: atelier/health",
        "orca automations edit 'auto-health' --disabled",
    ];
    assert_says(&apply(&world), 1, &told);
    assert!(jobs(&world)["health"].is_object());
}

#[test]
fn an_answer_of_orca_is_not_believed_without_the_list() {
    let cases: [(&'static str, Meanwhile, &str); 2] = [
        (
            "remove auto-intake",
            |world| world.automations.borrow_mut().push(on(stored(INTAKE))),
            "intake",
        ),
        (
            "off auto-health",
            |world| world.change(HEALTH, |a| a.enabled = true),
            "health",
        ),
    ];
    for (call, undone, job) in cases {
        let world = mixed();
        world.after.set(Some((call, undone)));
        let said = apply(&world);
        assert_says(&said, 1, &[&format!("실패: atelier/{job}")]);
        assert_eq!(world.changes(), ["remove auto-intake", "off auto-health"]);
        assert!(left(&world).contains(&(format!("auto-{job}"), true)));
        assert!(jobs(&world)[job].is_object());
        assert!(!said.out.contains("~/.local/bin/atelier"), "{}", said.out);
    }
}

#[test]
fn a_record_that_breaks_after_a_removal_is_no_success() {
    let world = whole();
    let breaks: Meanwhile = |world| world.write("install.json", "{");
    world.after.set(Some(("remove auto-health", breaks)));
    let said = apply(&world);
    let parts = [
        "지운 자동화: atelier/health",
        "실패: atelier/health: 설치 기록을 쓰지 못했습니다",
    ];
    assert_says(&said, 1, &parts);
    assert!(!said.out.contains("~/.local/bin/atelier"), "{}", said.out);
    let kept = std::fs::read_to_string(world.path("install.json")).unwrap();
    assert_eq!(kept, "{");
}

#[test]
fn text_of_orca_cannot_reach_the_terminal() {
    let mut theirs = stored(INTAKE);
    theirs.id = "a\u{1b}[2J".to_string();
    let world = world(saved(armed(INTAKE, &theirs)), &[theirs]);
    let said = apply(&world);
    assert_says(&said, 0, &["a\\u{1b}[2J"]);
    assert!(!said.out.contains('\u{1b}'));
}

/// How a run ends whose call `at` met `fault`.
#[track_caller]
fn assert_cut(world: &World, at: usize, fault: Fault, ended: Option<Said>) {
    let calls = world.calls();
    let is_read = calls[at - 1].starts_with("read ");
    let code = match fault {
        Fault::KilledBefore | Fault::KilledAfter => None,
        Fault::AnswerLost if !is_read => Some(0),
        Fault::Refused | Fault::NotDone | Fault::AnswerLost => Some(1),
    };
    assert_eq!(ended.map(|said| said.code), code, "{fault:?} at {at}");
    let goes_blind = is_read && calls.get(at).is_some_and(|call| !call.starts_with("read "));
    assert!(!goes_blind, "{fault:?} at {at}: {calls:?}");
}

#[test]
fn an_uninstall_goes_on_wherever_it_was_cut() {
    let ends = |prepare: fn() -> World, expected: &[(String, bool)]| {
        for fault in FAULTS {
            let counted = prepare();
            counted.fail(usize::MAX, fault);
            assert_eq!(apply(&counted).code, 0);
            let calls = counted.calls();
            assert!(calls.len() >= 7, "{calls:?}");
            for call in 1..=calls.len() {
                let world = prepare();
                world.fail(call, fault);
                let ended = until_killed(|| apply(&world));
                assert_cut(&world, call, fault, ended);
                let others = world.automations.borrow();
                assert!(others.contains(&on(unrelated())), "{fault:?} at {call}");
                drop(others);
                world.recover();
                assert_says(&apply(&world), 0, &[]);
                assert_eq!(left(&world), expected, "{fault:?} at {call}");
                assert_eq!(jobs(&world), json!({}));
                world.changes();
                assert_says(&apply(&world), 0, &["바꿀 것이 없습니다"]);
                assert_eq!(world.changes(), [""; 0]);
            }
        }
    };
    ends(whole, &[]);
    ends(mixed, &[("auto-health".to_string(), false)]);
}

/// An install was cut while it wrote a new prompt, and while it turned the
/// automation on.
#[test]
fn what_an_install_left_unfinished_is_still_known_as_ours() {
    let sent = Automation {
        prompt: format!("a new prompt\n{}", texts(INTAKE).mark),
        ..stored(INTAKE)
    };
    let theirs = Automation {
        prompt: format!("another prompt\n{}", texts(INTAKE).mark),
        ..stored(INTAKE)
    };
    let mut replacing = armed(INTAKE, &stored(INTAKE));
    let entry = replacing.entry_mut(INTAKE).unwrap();
    let registration = entry.registration_mut().unwrap();
    registration.begin_replacing(Field::Prompt, &sent);
    let mut arming = registered(INTAKE, &stored(INTAKE));
    let entry = arming.entry_mut(INTAKE).unwrap();
    entry.registration_mut().unwrap().begin_arming(1);

    let removed = ("지운 자동화", "remove auto-intake");
    let kept = ("직접 고친 값: 프롬프트", "off auto-intake");
    for (record, automation, (told, call)) in [
        (&replacing, stored(INTAKE), removed),
        (&replacing, sent.clone(), removed),
        (&replacing, theirs, kept),
        (&arming, stored(INTAKE), removed),
        (&arming, sent, kept),
    ] {
        for enabled in [true, false] {
            let automation = Automation {
                enabled,
                ..automation.clone()
            };
            let world = world(saved(record.clone()), &[automation]);
            assert_says(&apply(&world), 0, &[told]);
            let acts = enabled || call.starts_with("remove");
            assert_eq!(world.changes(), if acts { vec![call] } else { vec![] });
            assert_eq!(jobs(&world), json!({}));
        }
    }
}

#[test]
fn an_automation_that_changes_before_its_turn_is_left_as_it_is() {
    let edits: [Meanwhile; 2] = [
        |world| world.change(HEALTH, |a| a.rrule = Some("theirs".to_string())),
        |world| world.change(HEALTH, |a| a.enabled = false),
    ];
    for meanwhile in edits {
        let world = whole();
        world.after.set(Some(("remove auto-intake", meanwhile)));
        let said = apply(&world);
        assert_says(&said, 1, &["실패: atelier/health", "바뀌었습니다"]);
        assert_eq!(world.changes(), ["remove auto-intake"]);
        assert!(jobs(&world)["health"].is_object());
        assert_says(&apply(&world), 0, &[]);
    }
}

#[test]
fn a_command_to_paste_never_holds_a_changed_id() {
    let mut theirs = on(stored(INTAKE));
    theirs.id = "a\u{1b}b".to_string();
    let record = saved(armed(INTAKE, &theirs));
    theirs.rrule = None;
    let world = world(record, &[theirs]);
    world.fail_on("off a\u{1b}b", Fault::Refused);
    let said = apply(&world);
    assert_says(&said, 1, &["실패:", "a\\u{1b}b"]);
    assert!(!said.out.contains("orca automations edit"), "{}", said.out);
}

/// The user copied `intake`, and named the copy.
fn copy(id: &str, enabled: bool) -> Automation {
    Automation {
        id: id.to_string(),
        name: "my copy".to_string(),
        enabled,
        ..stored(INTAKE)
    }
}

#[test]
fn a_copy_is_shown_first_and_turned_off_like_one_without_a_record() {
    let record = || saved(armed(INTAKE, &stored(INTAKE)));
    let edited = || on(changed(stored(INTAKE)));
    let twin = || copy("twin", true);
    let cases = [
        (
            vec![on(stored(INTAKE)), twin()],
            vec!["remove auto-intake", "off twin"],
        ),
        (vec![twin()], vec!["off twin"]),
        (vec![edited(), twin()], vec!["off auto-intake", "off twin"]),
        (vec![edited(), copy("twin", false)], vec!["off auto-intake"]),
    ];
    for (automations, calls) in cases {
        let world = world(record(), &automations);
        let shown = answering(&world, Mode::Show, &[], &|| {});
        assert_says(&shown, 0, &["my copy", "(ID twin)"]);
        let said = apply(&world);
        assert_says(&said, 0, &["my copy", "(ID twin)", "~/.local/bin/atelier"]);
        if automations.iter().any(|a| a.id == "twin" && a.enabled) {
            let parts = ["끄기만 한", "orca automations edit 'twin' --enabled"];
            assert_says(&said, 0, &parts);
        }
        assert_eq!(world.changes(), calls);
        assert!(world.automations.borrow().iter().all(|a| !a.enabled));
        assert_eq!(jobs(&world), json!({}));

        let again = apply(&world);
        assert_says(&again, 0, &["(ID twin)", "~/.local/bin/atelier"]);
        assert_eq!(world.changes(), [""; 0]);
    }
}

#[test]
fn copies_that_stay_on_are_no_success_in_any_run() {
    let copies = [copy("one", true), copy("two", false)];
    let world = world(
        saved(armed(INTAKE, &stored(INTAKE))),
        &[&[on(stored(INTAKE))], &copies[..]].concat(),
    );
    for _ in 0..2 {
        let said = apply(&world);
        assert_says(&said, 1, &["할 일:", "one, two"]);
        assert!(!said.out.contains("바꿀 것이 없습니다"), "{}", said.out);
        assert!(!said.out.contains("~/.local/bin/atelier"), "{}", said.out);
    }
    assert_eq!(world.changes(), ["remove auto-intake"]);
    world.automations.borrow_mut()[0].enabled = false;
    assert_says(&apply(&world), 0, &["(ID one)", "(ID two)"]);
}

#[test]
fn an_automation_that_is_turned_on_before_it_is_forgotten_is_told() {
    let world = mixed();
    world.change(HEALTH, |a| a.enabled = false);
    let turned_on: Meanwhile = |world| world.change(HEALTH, |a| a.enabled = true);
    world.after.set(Some(("remove auto-intake", turned_on)));
    let said = apply(&world);
    assert_says(&said, 1, &["실패: atelier/health", "바뀌었습니다"]);
    assert_eq!(world.changes(), ["remove auto-intake"]);
    assert!(jobs(&world)["health"].is_object());
    assert_says(&apply(&world), 0, &["끄기만 한"]);
}

#[test]
fn an_uninstall_with_a_copy_goes_on_wherever_it_was_cut() {
    let prepare = || {
        let world = whole();
        world.automations.borrow_mut().push(copy("twin", true));
        world
    };
    for fault in FAULTS {
        let counted = prepare();
        counted.fail(usize::MAX, fault);
        assert_says(&apply(&counted), 0, &[]);
        for call in 1..=counted.calls().len() {
            let world = prepare();
            world.fail(call, fault);
            let ended = until_killed(|| apply(&world));
            assert_cut(&world, call, fault, ended);
            world.recover();
            assert_says(&apply(&world), 0, &[]);
            let expected = [("twin".to_string(), false)];
            assert_eq!(left(&world), expected, "{fault:?} at {call}");
        }
    }
}

/// An update stored something else than it sent, which may be from the user.
#[test]
fn a_text_that_an_install_did_not_write_is_not_removed() {
    let world = whole();
    world.change(INTAKE, |a| {
        a.prompt = format!("older\n{}", texts(INTAKE).mark)
    });
    let older = world.automations.borrow()[0].clone();
    let mut record = armed(INTAKE, &older);
    let health =
        InstallRecord::from_document(world.json("install.json").as_object().unwrap().clone());
    let health = saved(health.unwrap())["jobs"]["health"].clone();
    record.forget(HEALTH);
    let mut document = saved(record);
    document["jobs"]["health"] = health;
    world.write("install.json", document);
    world.stores.set(|a| a.prompt.insert(0, 'x'));
    install(&world);
    world.changes();
    assert_says(&apply(&world), 0, &["직접 고친 값: 프롬프트"]);
    assert_eq!(world.changes(), ["remove auto-health"]);
}

fn install(world: &World) {
    let (outside, files) = (world.outside(), world.files());
    let call = install::Call {
        installer: Installer {
            outside: &outside,
            files: &files,
        },
        options: install::Options {
            mode: Mode::Apply,
            bot: None,
            repos: Vec::new(),
        },
        gh: None,
        orca: None,
    };
    let said = Said::by(|output| install::run(&call, &mut std::io::empty(), output));
    assert_says(&said, 1, &["다르게 저장"]);
}
