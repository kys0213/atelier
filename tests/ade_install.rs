//! `ade plugin install` with Orca, GitHub and the installed program in memory.

mod ade_support;

use ade_support::dialog::{assert_says, Answers, Said};
use ade_support::orca::{bot, exited, until_killed, Fault, Meanwhile, World, FAULTS};
use ade_support::{change_lookalikes, document, lookalikes, theirs, unrelated, AT};
use atelier::ade::commands::install::{run, Call, Mode, Options};
use atelier::ade::commands::output::{Ask, Output};
use atelier::ade::core::install::Installer;
use atelier::ade::core::outside::{Action, End};
use atelier::ade::core::record::{Field, InstallRecord};
use atelier::ade::core::texts::texts;
use atelier::config::core::key::Job;
use atelier::sources::gh::GhError;
use atelier::sources::orca::{Automation, Bot};
use serde_json::{json, Value};
use std::io::{self, Write};
use std::path::PathBuf;

const REPO: &str = "example-org/app";
const OTHER: &str = "example-org/other";
const INTAKE: Job = Job::Intake;
const HEALTH: Job = Job::Health;
const MARKS: &str = "지금 있는 이슈를 확인한 것으로 표시";
const UNCLEAR: &str = "켜다가 멈췄거나 Orca에서 끈 것이라 켜지 않았습니다";

fn act(world: &World, options: Options, answers: &mut dyn Ask) -> Said {
    let (outside, files) = (world.outside(), world.files());
    let call = Call {
        installer: Installer {
            outside: &outside,
            files: &files,
        },
        options,
        gh: Some(PathBuf::from("/opt/tools/gh")),
        orca: Some(PathBuf::from("/opt/tools/orca")),
    };
    Said::by(|output| run(&call, answers, output))
}

fn options(mode: Mode, repos: &[&str], bot: Option<&str>) -> Options {
    Options {
        mode,
        bot: bot.map(str::to_string),
        repos: repos.iter().map(|repo| repo.to_string()).collect(),
    }
}

fn answering(world: &World, options: Options, given: &[&str]) -> Said {
    let mut answers = Answers {
        given: given.to_vec(),
        before: &|| {},
    };
    act(world, options, &mut answers)
}

fn apply(world: &World, repos: &[&str], bot: Option<&str>) -> Said {
    answering(world, options(Mode::Apply, repos, bot), &[])
}

fn shown(world: &World, repos: &[&str], bot: Option<&str>) -> Said {
    answering(world, options(Mode::Show, repos, bot), &[])
}

/// A world with both automations on.
fn ready() -> World {
    let world = World::new();
    let said = apply(&world, &[REPO], None);
    assert_eq!(said.code, 0, "{}", said.out);
    world.changes();
    world
}

fn enabled(world: &World) -> Vec<(String, bool)> {
    let automations = world.automations.borrow();
    let states = automations.iter().map(|a| (a.name.clone(), a.enabled));
    states.collect()
}

fn on(jobs: [bool; 2]) -> Vec<(String, bool)> {
    let names = Job::ALL.map(|job| texts(job).name.to_string());
    names.into_iter().zip(jobs).collect()
}

fn entry(world: &World, job: Job) -> Value {
    world.json("install.json")["jobs"][job.name()].clone()
}

/// Everything an install can change.
fn state(world: &World) -> (Value, Value, Vec<Automation>) {
    (
        world.json("config.json"),
        world.json("install.json"),
        world.automations.borrow().clone(),
    )
}

#[test]
fn a_first_install_creates_tests_and_turns_on_in_that_order() {
    let world = World::new();
    let said = apply(&world, &[REPO], None);
    assert_says(&said, 0, &["atelier/intake: 켜짐", "atelier/health: 켜짐"]);
    assert!(!said.out.contains("할 일:") && !said.out.contains("실패:"));
    assert_eq!(
        world.changes(),
        [
            "create atelier/intake",
            "baseline intake",
            "run intake",
            "on auto-1",
            "create atelier/health",
            "run health",
            "on auto-2",
        ]
    );
    assert_eq!(
        world.json("config.json"),
        json!({"schema": 1, "repos": [REPO], "account": "octocat",
               "paths": {"gh": "/opt/tools/gh", "orca": "/opt/tools/orca"},
               "jobs": {"intake": {"bot": "bot-1"}, "health": {"bot": "bot-1"}}})
    );
    for (job, id) in [(INTAKE, "auto-1"), (HEALTH, "auto-2")] {
        let entry = entry(&world, job);
        assert_eq!(
            (&entry["id"], &entry["claimed_at"], &entry["armed_at"]),
            (&json!(id), &json!(AT), &json!(AT))
        );
        assert_eq!(entry["written"].as_object().unwrap().len(), 7);
    }
}

#[test]
fn the_plan_shows_everything_that_is_then_applied() {
    let world = World::new();
    world.automations.borrow_mut().push(Automation {
        enabled: true,
        ..unrelated()
    });
    let said = shown(&world, &[REPO], None);
    let parts = [
        "repos = example-org/app",
        "account = octocat",
        "paths.gh = /opt/tools/gh",
        "jobs.intake.bot = bot-1 (assistant)",
        "봇: assistant",
        "*/10 * * * * (하루 최대 144회",
        "5 * * * * (하루 최대 24회",
        "봇의 권한",
        "my review",
        "아무것도 바꾸지 않았습니다",
    ];
    assert_says(&said, 0, &parts);
    for job in Job::ALL {
        assert!(said.out.contains(texts(job).precheck));
        let lines = texts(job).prompt.lines();
        lines.for_each(|line| assert!(said.out.contains(line)));
    }
}

#[test]
fn nothing_changes_before_a_yes() {
    let world = World::new();
    let ask = |given: &[&str]| answering(&world, options(Mode::Ask, &[REPO], None), given);
    for given in [&[][..], &[""], &["n"], &["maybe"]] {
        assert_says(&ask(given), 1, &["계속할까요? [y/N]", "바꾸지 않았습니다"]);
    }
    assert_says(&shown(&world, &[REPO], None), 0, &["바꾸지 않았습니다"]);
    assert_eq!(world.changes(), [""; 0]);
    assert!(!world.path("").exists());
    assert_says(&ask(&["y"]), 0, &["atelier/intake: 켜짐"]);
}

/// Without a terminal and without `--yes`.
#[test]
fn a_plan_that_nobody_could_confirm_is_no_success() {
    let unasked =
        |world: &World, repos: &[&str]| answering(world, options(Mode::Unasked, repos, None), &[]);
    let left = ["`--yes`", "아무것도 바꾸지 않았습니다"];
    let world = World::new();
    assert_says(&unasked(&world, &[REPO]), 1, &left);
    assert!(!world.path("").exists());

    let world = ready();
    let before = state(&world);
    assert_says(&unasked(&world, &[]), 0, &["바꿀 것이 없습니다"]);
    assert_says(&unasked(&world, &[OTHER]), 1, &left);
    world.change(INTAKE, |a| a.enabled = false);
    assert_says(&unasked(&world, &[]), 0, &["Orca에서 끈 것이라"]);
    world.change(INTAKE, |a| a.enabled = true);
    assert_eq!((world.changes(), state(&world)), (vec![], before));

    // Nobody has read it, so it is told again.
    let mut record = world.json("install.json");
    let intake = record["jobs"]["intake"].as_object_mut().unwrap();
    let at = intake.remove("armed_at").unwrap();
    intake.insert("arming_at".to_string(), at);
    world.write("install.json", record);
    world.change(INTAKE, |a| a.enabled = false);
    let before = state(&world);
    for _ in 0..2 {
        assert_says(&unasked(&world, &[]), 1, &["할 일:", "--enabled"]);
    }
    assert_eq!((world.changes(), state(&world)), (vec![], before));
}

#[test]
fn a_bot_that_nobody_chose_is_left_to_do_without_a_question() {
    let world = World::new();
    world
        .stores
        .set(|a| a.bot.as_mut().unwrap().id = "far".to_string());
    assert_eq!(apply(&world, &[REPO], None).code, 1);
    *world.bots.borrow_mut() = vec![bot(2, "helper"), bot(3, "other")];
    world.changes();
    let said = answering(&world, options(Mode::Unasked, &[], None), &[]);
    assert_says(&said, 1, &["봇: 정하지 않았습니다", "`--yes`"]);
    assert_eq!(world.changes(), [""; 0]);
}

#[test]
fn a_second_install_has_nothing_to_do_and_does_not_ask() {
    let world = ready();
    let before = state(&world);
    let said = answering(&world, options(Mode::Ask, &[REPO], Some("assistant")), &[]);
    assert_says(&said, 0, &["바꿀 것이 없습니다", "atelier/intake: 켜짐"]);
    assert_eq!((world.changes(), state(&world)), (vec![], before));
}

/// Something else changes while the question waits.
fn interrupted(world: &World, repos: &[&str], meanwhile: Meanwhile) -> Said {
    let before = || meanwhile(world);
    let mut answers = Answers {
        given: vec!["y"],
        before: &before,
    };
    act(world, options(Mode::Ask, repos, None), &mut answers)
}

#[test]
fn an_automation_of_ours_that_changes_while_the_question_waits_stops_the_install() {
    let marked: Meanwhile = |world| {
        let automation = ade_support::stored(INTAKE);
        world.automations.borrow_mut().push(automation);
    };
    let namesake: Meanwhile = |world| {
        world.automations.borrow_mut().push(Automation {
            name: texts(HEALTH).name.to_string(),
            ..unrelated()
        });
    };
    let gets_the_mark: Meanwhile = |world| {
        let mut automations = world.automations.borrow_mut();
        automations[0].prompt = texts(HEALTH).prompt.to_string();
    };
    for meanwhile in [marked, namesake, gets_the_mark] {
        let world = World::new();
        world.automations.borrow_mut().push(unrelated());
        let said = interrupted(&world, &[REPO], meanwhile);
        assert_says(&said, 1, &["실패:", "바꾸지 않았습니다"]);
        assert_eq!(world.changes(), [""; 0]);
        assert!(!world.path("config.json").exists());
    }

    let edits: [Meanwhile; 4] = [
        |world| world.change(INTAKE, |a| a.enabled = false),
        |world| world.change(INTAKE, |a| a.rrule = None),
        |world| world.automations.borrow_mut().retain(|a| a.id != "auto-1"),
        // Only the record knows it from then on.
        |world| {
            world.change(HEALTH, |a| {
                a.prompt = "mine".to_string();
                a.name = "mine".to_string();
            })
        },
    ];
    for meanwhile in edits {
        let world = ready();
        assert_says(&interrupted(&world, &[OTHER], meanwhile), 1, &["실패:"]);
        assert_eq!(world.changes(), [""; 0]);
    }
    let world = ready();
    world.change(HEALTH, |a| {
        a.prompt = "mine".to_string();
        a.name = "mine".to_string();
    });
    let edit: Meanwhile = |world| {
        let mut automations = world.automations.borrow_mut();
        automations[1].enabled = false;
    };
    assert_says(&interrupted(&world, &[OTHER], edit), 1, &["실패:"]);
    assert_eq!(world.changes(), [""; 0]);
}

#[test]
fn automations_that_are_not_ours_neither_stop_an_install_nor_change() {
    let world = World::new();
    *world.automations.borrow_mut() = lookalikes();
    let said = interrupted(&world, &[REPO], change_lookalikes);
    assert_says(&said, 0, &["atelier/intake: 켜짐", "atelier/health: 켜짐"]);
    let expected = World::new();
    *expected.automations.borrow_mut() = lookalikes();
    change_lookalikes(&expected);
    let expected = expected.automations.take();
    assert_eq!(theirs(&world), expected);

    outdate(&world);
    assert_says(&apply(&world, &[OTHER], None), 0, &["새 글로 바꿨습니다"]);
    assert_eq!(theirs(&world), expected);
    assert_eq!(world.automations.borrow().len(), expected.len() + 2);
    for change in world.changes() {
        let named = ["create", "on", "off", "edit", "remove"];
        let ours = ["atelier/intake", "atelier/health", "auto-1", "auto-2"];
        let words: Vec<_> = change.split(' ').collect();
        let is_ours = !named.contains(&words[0]) || ours.contains(&words[1]);
        assert!(is_ours, "{change}");
    }
}

#[test]
fn settings_that_change_while_the_question_waits_stop_the_install() {
    let world = World::new();
    let theirs = json!({"schema": 1, "account": "someone"});
    let before = || world.write("config.json", &theirs);
    let mut answers = Answers {
        given: vec!["y"],
        before: &before,
    };
    let said = act(&world, options(Mode::Ask, &[REPO], None), &mut answers);
    assert_says(&said, 1, &["file_changed", "바꾸지 않았습니다"]);
    assert_eq!(world.changes(), [""; 0]);
    assert_eq!(world.json("config.json"), theirs);
}

#[test]
fn the_bot_comes_from_the_argument_the_settings_the_only_one_or_an_answer() {
    let two = || {
        let world = World::new();
        *world.bots.borrow_mut() = vec![bot(1, "assistant"), bot(2, "helper")];
        world
    };
    let bots = |world: &World| {
        let config = world.json("config.json");
        [INTAKE, HEALTH].map(|job| config["jobs"][job.name()]["bot"].clone())
    };

    let world = two();
    let said = apply(&world, &[REPO], None);
    assert_says(
        &said,
        2,
        &["--bot", "assistant (ID bot-1), helper (ID bot-2)"],
    );
    assert!(!world.path("").exists());
    let said = shown(&world, &[REPO], None);
    assert_says(&said, 0, &["봇: 정하지 않았습니다"]);

    let world = two();
    assert_says(&apply(&world, &[REPO], Some("helper")), 0, &[]);
    assert_eq!(bots(&world), ["bot-2", "bot-2"]);

    // An ID comes before a name.
    let world = two();
    world.bots.borrow_mut()[0].name = "bot-2".to_string();
    assert_says(&apply(&world, &[REPO], Some("bot-2")), 0, &[]);
    assert_eq!(bots(&world), ["bot-2", "bot-2"]);

    let world = two();
    let config =
        json!({"schema": 1, "jobs": {"intake": {"bot": "bot-2"}, "health": {"bot": "bot-1"}}});
    world.write("config.json", config);
    assert_says(&apply(&world, &[REPO], None), 0, &[]);
    assert_eq!(bots(&world), ["bot-2", "bot-1"]);

    let world = two();
    let given = ["", "0", "3", "helper", "2", "y"];
    let said = answering(&world, options(Mode::Ask, &[REPO], None), &given);
    assert_says(&said, 0, &["2) helper (ID bot-2)", "1부터 2까지"]);
    assert_eq!(bots(&world), ["bot-2", "bot-2"]);

    let world = two();
    let said = answering(&world, options(Mode::Ask, &[REPO], None), &[]);
    assert_says(&said, 1, &["바꾸지 않았습니다"]);
}

#[test]
fn a_bot_of_the_settings_that_is_gone_is_not_replaced_silently() {
    let world = World::new();
    world.write(
        "config.json",
        json!({"schema": 1, "jobs": {"intake": {"bot": "bot-9"}}}),
    );
    assert_says(&apply(&world, &[REPO], None), 2, &["assistant"]);
    assert_eq!(world.changes(), [""; 0]);
}

#[test]
fn a_name_that_does_not_lead_to_one_bot_is_a_wrong_argument() {
    let world = World::new();
    *world.bots.borrow_mut() = vec![
        bot(1, "twin"),
        bot(2, "twin"),
        Bot {
            id: "-x".to_string(),
            ..bot(3, "odd")
        },
        far(4, "far"),
    ];
    for (name, why) in [
        ("twin", "ID를 적으세요"),
        ("odd", "넘길 수 없습니다"),
        ("far", "다른 컴퓨터"),
        ("bot-4", "다른 컴퓨터"),
        ("nobody", "없습니다"),
        ("", "없습니다"),
    ] {
        for mode in [Mode::Apply, Mode::Show, Mode::Unasked, Mode::Ask] {
            let said = answering(&world, options(mode, &[], Some(name)), &["y"]);
            let choices = "고를 수 있는 봇: twin (ID bot-1), twin (ID bot-2)\n";
            assert_says(&said, 2, &[why, choices]);
        }
    }
    assert!(!world.path("").exists());
    assert_says(&apply(&world, &[REPO], Some("bot-2")), 0, &[]);
    let automations = world.automations.borrow();
    assert_eq!(automations[0].bot.as_ref().unwrap().id, "bot-2");
}

/// A bot on another computer that Orca lists too.
fn far(number: u32, name: &str) -> Bot {
    Bot {
        server: Some(json!("far")),
        ..bot(number, name)
    }
}

#[test]
fn a_bot_of_another_computer_is_never_chosen() {
    let world = World::new();
    *world.bots.borrow_mut() = vec![far(1, "assistant"), bot(2, "assistant"), far(3, "x")];
    assert_says(&apply(&world, &[REPO], None), 0, &[]);
    let automations = world.automations.borrow();
    assert_eq!(automations[0].bot.as_ref().unwrap().id, "bot-2");

    let world = World::new();
    *world.bots.borrow_mut() = vec![far(1, "assistant")];
    let config = json!({"schema": 1, "jobs": {"intake": {"bot": "bot-1"}}});
    world.write("config.json", config);
    assert_says(&apply(&world, &[REPO], None), 1, &["할 일:", "이 컴퓨터"]);
    assert_eq!(world.changes(), [""; 0]);
}

#[test]
fn text_of_a_bot_cannot_reach_the_terminal() {
    let world = World::new();
    *world.bots.borrow_mut() = vec![bot(1, "a\u{1b}[2J"), bot(2, "b")];
    let said = apply(&world, &[], None);
    assert_says(&said, 2, &["a\\u{1b}[2J"]);
    assert!(!said.err.contains('\u{1b}'));
}

#[test]
fn without_a_usable_bot_there_is_something_to_do_first() {
    for bots in [vec![], vec![far(1, "far")]] {
        let world = World::new();
        *world.bots.borrow_mut() = bots;
        assert_says(&apply(&world, &[REPO], None), 1, &["할 일:", "다시 실행"]);
        assert!(!world.path("").exists());
    }
}

#[test]
fn a_paused_bot_gets_the_automations_and_is_told_until_it_goes_on() {
    let paused = "봇이 멈춰 있어 자동화가 돌지 않습니다";
    let pause = |world: &World, is: bool| world.bots.borrow_mut()[0].paused = is;
    let world = World::new();
    pause(&world, true);
    assert_says(&shown(&world, &[REPO], None), 0, &["할 일:", paused]);
    for told in ["시험하고 켰습니다", "atelier/health: 켜짐"] {
        let said = apply(&world, &[REPO], None);
        assert_says(&said, 1, &["할 일:", paused, "assistant (ID bot-1)", told]);
        assert_eq!(said.out.matches(paused).count(), 2, "{}", said.out);
        assert!(!said.out.contains("다시 실행하세요"), "{}", said.out);
        assert_eq!(enabled(&world), on([true, true]));
    }
    let before = state(&world);
    world.changes();
    assert_says(&apply(&world, &[], None), 1, &[paused]);
    assert_eq!((world.changes(), state(&world)), (vec![], before));

    // One that the user turned off does not wait for the bot.
    world.change(INTAKE, |a| a.enabled = false);
    let said = apply(&world, &[], None);
    assert_eq!(said.out.matches(paused).count(), 1, "{}", said.out);

    pause(&world, false);
    let said = apply(&world, &[], None);
    assert_says(&said, 0, &[]);
    assert!(!said.out.contains(paused), "{}", said.out);
}

#[test]
fn only_the_bot_of_the_automation_counts_as_paused() {
    let paused = "봇이 멈춰 있어";
    let world = ready();
    let mut other = bot(2, "a\u{1b}[2J");
    other.paused = true;
    world.bots.borrow_mut().push(other);
    let said = apply(&world, &[], None);
    assert_says(&said, 0, &[]);
    assert!(!said.out.contains(paused), "{}", said.out);

    world.change(HEALTH, |a| a.bot.as_mut().unwrap().id = "bot-2".to_string());
    let said = apply(&world, &[], None);
    assert_says(&said, 1, &["할 일:", paused, "a\\u{1b}[2J (ID bot-2)"]);
    assert_eq!(said.out.matches(paused).count(), 1, "{}", said.out);
}

#[test]
fn a_repo_is_added_and_never_removed() {
    let world = ready();
    let said = apply(&world, &["example-org/other", "Example-Org/App"], None);
    assert_says(
        &said,
        0,
        &["example-org/app, example-org/other", "더합니다"],
    );
    let repos = json!(["example-org/app", "example-org/other"]);
    assert_eq!(world.json("config.json")["repos"], repos);
    assert_eq!(world.changes(), ["baseline intake"]);
    assert_eq!(enabled(&world), on([true, true]));

    world.fail(usize::MAX, Fault::NotDone);
    *world.ends.borrow_mut() = Box::new(|_, _| exited(5));
    let said = apply(&world, &["example-org/third"], None);
    assert_says(&said, 1, &["실패:", "check baseline intake", "종료 코드 5"]);
    assert_eq!(enabled(&world), on([true, true]));
}

#[test]
fn without_a_repo_or_a_login_only_health_is_turned_on() {
    type Case = (
        &'static [&'static str],
        Result<&'static str, GhError>,
        &'static str,
    );
    let cases: [Case; 3] = [
        (&[], Ok("octocat"), "--repo"),
        (&[REPO], Err(GhError::Auth), "gh auth login"),
        (&[REPO], Err(GhError::Network), "잠시 뒤"),
    ];
    for (repos, login, told) in cases {
        let world = World::new();
        *world.login.borrow_mut() = login.map(str::to_string);
        assert_says(
            &apply(&world, repos, None),
            1,
            &["할 일:", told, "다시 실행"],
        );
        assert_eq!(enabled(&world), on([false, true]));
        assert_eq!(entry(&world, INTAKE)["armed_at"], Value::Null);

        *world.login.borrow_mut() = Ok("octocat".to_string());
        world.changes();
        assert_says(&apply(&world, &[REPO], None), 0, &[]);
        assert_eq!(enabled(&world), on([true, true]));
        assert_eq!(
            world.changes(),
            ["baseline intake", "run intake", "on auto-1"]
        );
    }
}

#[test]
fn a_gh_that_cannot_run_is_told_apart_from_none() {
    for (error, told, other) in [
        (GhError::NotFound, "찾지 못했습니다", "실행할 수 없습니다: "),
        (
            GhError::CannotRun("/opt/a\u{1b}b/gh".into()),
            "실행할 수 없습니다: /opt/a\\u{1b}b/gh",
            "찾지 못했습니다",
        ),
    ] {
        let world = World::new();
        *world.login.borrow_mut() = Err(error);
        let said = apply(&world, &[REPO], None);
        assert_says(&said, 1, &["할 일:", told, "atelier config set paths.gh"]);
        assert!(!said.out.contains(other), "{}", said.out);
    }
}

#[test]
fn a_repo_is_asked_for_when_none_is_known() {
    let world = World::new();
    let given = ["not a repo", REPO, "y"];
    let said = answering(&world, options(Mode::Ask, &[], None), &given);
    assert_says(&said, 0, &["owner/repo"]);
    assert_eq!(world.json("config.json")["repos"], json!([REPO]));

    let world = World::new();
    let said = answering(&world, options(Mode::Ask, &[], None), &["", "y"]);
    assert_says(&said, 1, &["할 일:"]);
    assert_eq!(enabled(&world), on([false, true]));
}

#[test]
fn the_account_is_filled_in_once_and_never_replaced() {
    let world = World::new();
    *world.login.borrow_mut() = Err(GhError::Auth);
    let said = apply(&world, &[], None);
    assert_says(&said, 1, &["account", "모든 새 이슈"]);
    assert_eq!(world.json("config.json")["account"], Value::Null);

    for (login, told) in [
        (Ok("someone-else"), true),
        (Ok("Octocat"), false),
        (Err(GhError::Auth), false),
    ] {
        let world = ready();
        *world.login.borrow_mut() = login.map(str::to_string);
        let said = apply(&world, &[], None);
        assert_says(&said, 0, &[]);
        assert_eq!(said.out.contains("이 다릅니다"), told, "{}", said.out);
        assert_eq!(world.json("config.json")["account"], "octocat");
    }
}

#[test]
fn another_bot_is_told_and_does_not_stop_the_rest() {
    let world = ready();
    world.bots.borrow_mut().push(bot(2, "helper"));
    world.change(HEALTH, |a| a.bot.as_mut().unwrap().id = "bot-2".to_string());
    let said = apply(&world, &["example-org/other"], Some("helper"));
    assert_says(&said, 1, &["할 일: 등록된 봇이 --bot과 다릅니다"]);
    assert_eq!(said.out.matches("등록된 봇이").count(), 1);
    assert_eq!(world.changes(), ["baseline intake"]);
    let config = world.json("config.json");
    assert_eq!(config["jobs"]["intake"]["bot"], "bot-1");
    assert_eq!(config["repos"].as_array().unwrap().len(), 2);
}

#[test]
fn an_automation_of_another_bot_is_not_turned_on_for_the_first_time() {
    let world = World::new();
    world
        .stores
        .set(|a| a.bot.as_mut().unwrap().id = "far".to_string());
    for _ in 0..2 {
        assert_says(
            &apply(&world, &[REPO], None),
            1,
            &["할 일:", "봇을 바꾸세요"],
        );
        assert_eq!(enabled(&world), on([false, false]));
    }
    assert!(entry(&world, INTAKE)["id"].is_string());
    let mut automations = world.automations.borrow_mut();
    automations
        .iter_mut()
        .for_each(|a| a.bot.as_mut().unwrap().id = "bot-1".to_string());
    drop(automations);
    assert_says(&apply(&world, &[REPO], None), 0, &[]);
}

#[test]
fn an_automation_is_turned_on_only_after_a_test_that_works() {
    for code in [0, 1] {
        let world = World::new();
        *world.ends.borrow_mut() = Box::new(move |action, _| match action {
            Action::Baseline => exited(0),
            Action::Run => exited(code),
        });
        assert_says(&apply(&world, &[REPO], None), 0, &[]);
    }
    let failed = |end: fn() -> End| {
        let world = World::new();
        *world.ends.borrow_mut() = Box::new(move |action, job| match (action, job) {
            (Action::Run, Job::Intake) => end(),
            _ => exited(0),
        });
        let said = apply(&world, &[REPO], None);
        assert_eq!(enabled(&world), on([false, true]));
        assert_eq!(entry(&world, INTAKE)["armed_at"], Value::Null);
        said
    };
    let said = failed(|| End::Exited {
        code: Some(5),
        stdout: String::new(),
        stderr: "실패: \u{1b}reason\n".to_string(),
    });
    assert_says(&said, 1, &["종료 코드 5", "\\u{1b}reason"]);
    assert_says(&failed(|| End::TimedOut), 1, &["60초"]);
    assert_says(&failed(|| exited(2)), 1, &["종료 코드 2"]);
}

#[test]
fn issues_that_cannot_be_marked_keep_the_automation_off() {
    let world = World::new();
    *world.ends.borrow_mut() = Box::new(|action, _| match action {
        Action::Baseline => exited(5),
        Action::Run => exited(1),
    });
    let said = apply(&world, &[REPO], None);
    assert_says(&said, 1, &["check baseline intake"]);
    assert_eq!(enabled(&world), on([false, true]));
    assert!(!world.changes().contains(&"run intake".to_string()));
}

#[test]
fn a_text_that_orca_only_tidied_is_told_and_goes_on() {
    let tidy: [fn(&mut Automation); 3] = [
        |a| a.prompt = a.prompt.replace('\n', "\r\n"),
        |a| a.prompt += "\n\n",
        |a| a.precheck.as_mut().unwrap().command += " ",
    ];
    for stores in tidy {
        let world = World::new();
        world.stores.set(stores);
        assert_says(&apply(&world, &[REPO], None), 0, &["뜻은 같습니다"]);
        world.changes();
        assert_says(&apply(&world, &[REPO], None), 0, &["바꿀 것이 없습니다"]);
        assert_eq!(world.changes(), [""; 0]);
    }
}

#[test]
fn values_that_orca_stores_in_its_own_form_are_recorded_as_stored() {
    let world = World::new();
    world.stores.set(|a| {
        a.name.push('\t');
        a.rrule = Some("DTSTART:20260101T000000\nRRULE:FREQ=HOURLY".to_string());
        a.precheck.as_mut().unwrap().command.push('\n');
    });
    assert_says(&apply(&world, &[REPO], None), 0, &[]);
    let record = InstallRecord::from_document(document(world.json("install.json"))).unwrap();
    for (job, automation) in Job::ALL.iter().zip(world.automations.borrow().iter()) {
        let registration = record.entry(*job).unwrap().registration().unwrap();
        assert_eq!(registration.id(), automation.id);
        assert!(automation.enabled && registration.is_untouched(automation));
    }
}

#[test]
fn a_text_with_a_digest_of_another_version_is_left_as_it_is() {
    for version in ["", "v2:"] {
        let world = World::new();
        world.stores.set(|a| a.prompt.insert(0, 'x'));
        assert_eq!(apply(&world, &[REPO], None).code, 1);
        world.stores.set(|_| {});
        let mut record = world.json("install.json");
        for job in Job::ALL {
            let prompt = &mut record["jobs"][job.name()]["written"]["prompt"];
            let digest = prompt.as_str().unwrap().replace("v1:", version);
            *prompt = json!(digest);
        }
        world.write("install.json", &record);
        world.changes();
        assert_says(&apply(&world, &[REPO], None), 1, &["알 수 없"]);
        assert!(!world.changes().iter().any(|call| call.starts_with("edit")));
        assert_eq!(enabled(&world), on([false, false]));
    }
}

#[test]
fn a_text_that_orca_distorted_stays_off_and_is_known_as_ours() {
    let distort: [fn(&mut Automation); 2] = [
        |a| a.prompt.insert(0, 'x'),
        |a| a.precheck.as_mut().unwrap().command.push(';'),
    ];
    for stores in distort {
        let world = World::new();
        world.stores.set(stores);
        assert_says(&apply(&world, &[REPO], None), 1, &["실패:", "다르게 저장"]);
        assert_eq!(enabled(&world), on([false, false]));
        assert!(entry(&world, INTAKE)["written"].is_object());

        world.stores.set(|_| {});
        assert_says(&apply(&world, &[REPO], None), 0, &["새 글로 바꿨습니다"]);
        assert_eq!(enabled(&world), on([true, true]));
    }
}

#[test]
fn a_new_text_that_orca_distorts_again_does_not_turn_the_automation_on() {
    let world = World::new();
    world.stores.set(|a| a.prompt.insert(0, 'x'));
    for _ in 0..3 {
        assert_eq!(apply(&world, &[REPO], None).code, 1);
        assert_eq!(enabled(&world), on([false, false]));
        let changes = world.changes();
        assert!(!changes.iter().any(|call| call.starts_with("on ")));
    }
}

#[test]
fn an_automation_that_lost_its_mark_is_not_made_twice() {
    let world = World::new();
    world.stores.set(|a| a.prompt = "no mark".to_string());
    assert_says(
        &apply(&world, &[REPO], None),
        1,
        &["실패:", "auto-1", "auto-2"],
    );
    world.stores.set(|_| {});
    assert_says(
        &apply(&world, &[REPO], None),
        1,
        &["할 일:", "auto-1", "auto-2"],
    );
    assert_eq!(enabled(&world), on([false, false]));
}

#[test]
fn an_automation_that_starts_as_on_is_turned_off() {
    let world = World::new();
    world.stores.set(|a| a.enabled = true);
    assert_says(&apply(&world, &[REPO], None), 1, &["실패:", "켜진 채로"]);
    assert_eq!(enabled(&world), on([false, false]));
    for job in Job::ALL {
        let entry = entry(&world, job);
        assert!(entry["id"].is_string() && entry["armed_at"].is_null());
    }
    assert_says(&apply(&world, &[REPO], None), 0, &[]);
}

/// Turns the automations into ones that an older version wrote.
fn outdate(world: &World) {
    let mut record = world.json("install.json");
    for job in Job::ALL {
        world.change(job, |a| {
            a.prompt = format!("an older prompt\n{}", texts(job).mark);
            a.precheck.as_mut().unwrap().command = "exit 1".to_string();
        });
        let automations = world.automations.borrow();
        let stored = automations.iter().find(|a| a.name == texts(job).name);
        let known = ade_support::armed(job, stored.unwrap()).into_document();
        let written = &known["jobs"][job.name()]["written"];
        record["jobs"][job.name()]["written"] = written.clone();
    }
    world.write("install.json", record);
}

#[test]
fn an_older_text_is_replaced_and_what_the_user_changed_stays() {
    let world = ready();
    outdate(&world);
    world.change(INTAKE, |a| a.rrule = Some("theirs".to_string()));
    world.change(HEALTH, |a| a.prompt.insert(0, 'x'));
    let written = entry(&world, INTAKE)["written"]["schedule"].clone();
    let said = apply(&world, &[], None);
    assert_says(&said, 0, &["새 글로 바꿨습니다", "직접 고쳤거나"]);
    assert_eq!(
        world.changes(),
        ["edit auto-1 prompt+precheck", "edit auto-2 precheck"]
    );
    let automations = world.automations.borrow();
    assert_eq!(automations[0].prompt, texts(INTAKE).prompt);
    assert_eq!(automations[0].rrule.as_deref(), Some("theirs"));
    assert!(automations[1].prompt.starts_with('x'));
    assert_eq!(entry(&world, INTAKE)["written"]["schedule"], written);
}

#[test]
fn a_value_that_the_user_changed_does_not_become_ours_with_a_new_text() {
    fn theirs(automation: &mut Automation) {
        let others = &mut automation.bot.as_mut().unwrap().others;
        others.insert("resultsTo".to_string(), json!("channel"));
    }
    // Before the text is replaced, and while it is.
    for before in [true, false] {
        let world = ready();
        outdate(&world);
        let written = entry(&world, INTAKE)["written"]["others"].clone();
        if before {
            world.change(INTAKE, theirs);
        } else {
            world.stores.set(theirs);
        }
        assert_says(&apply(&world, &[], None), 0, &["새 글로 바꿨습니다"]);
        assert_eq!(entry(&world, INTAKE)["written"]["others"], written);
        let record = world.json("install.json").as_object().unwrap().clone();
        let record = InstallRecord::from_document(record).unwrap();
        let registration = record.entry(INTAKE).unwrap().registration().unwrap();
        let stored = &world.automations.borrow()[0];
        assert_eq!(registration.changed(stored), [Field::Others]);
    }
}

#[test]
fn a_running_automation_is_turned_off_when_its_new_text_is_distorted() {
    let world = ready();
    outdate(&world);
    world
        .stores
        .set(|a| a.precheck.as_mut().unwrap().command.push(';'));
    assert_says(&apply(&world, &[], None), 1, &["할 일:", "다르게 저장"]);
    assert_eq!(enabled(&world), on([false, false]));
    assert_eq!(entry(&world, INTAKE)["armed_at"], Value::Null);

    // It may be an edit of the user, so it is neither recorded nor replaced.
    let stored = world.automations.borrow()[0].clone();
    let record = world.json("install.json").as_object().unwrap().clone();
    let record = InstallRecord::from_document(record).unwrap();
    let registration = record.entry(INTAKE).unwrap().registration().unwrap();
    assert_eq!(registration.changed(&stored), [Field::Precheck]);
    world.stores.set(|_| {});
    world.changes();
    assert_says(&apply(&world, &[], None), 1, &["할 일:", "직접 켜세요"]);
    assert_eq!(world.changes(), [""; 0]);
    world.change(INTAKE, |a| a.enabled = true);
    world.change(HEALTH, |a| a.enabled = true);
    assert_says(&apply(&world, &[], None), 0, &[]);
    assert_eq!(world.automations.borrow()[0].precheck, stored.precheck);
}

#[test]
fn what_the_user_turned_off_or_removed_is_left_as_it_is() {
    let world = ready();
    world.change(INTAKE, |a| a.enabled = false);
    world.automations.borrow_mut().retain(|a| a.enabled);
    let said = apply(&world, &[], None);
    let parts = [
        "목록에 없어 다시 만들지 않았습니다",
        "등록한 profile에서 실행하세요",
        "정말 지웠을 때만 `atelier ade plugin uninstall --orca`",
    ];
    assert_says(&said, 0, &parts);

    let world = ready();
    outdate(&world);
    world.change(INTAKE, |a| a.enabled = false);
    let said = apply(&world, &[], None);
    assert_says(&said, 0, &["Orca에서 끈 것이라"]);
    assert!(!said.out.contains(UNCLEAR), "{}", said.out);
    assert_eq!(enabled(&world), on([false, true]));
    assert_eq!(world.automations.borrow()[0].prompt, texts(INTAKE).prompt);
}

#[test]
fn what_is_not_known_as_ours_is_told_and_the_other_job_goes_on() {
    let theirs = |world: &World, change: fn(&mut Automation)| {
        let mut automation = ade_support::stored(INTAKE);
        change(&mut automation);
        world.automations.borrow_mut().push(automation);
    };
    type Case = (&'static [fn(&mut Automation)], &'static str);
    let cases: [Case; 3] = [
        (&[|_| {}], "auto-intake"),
        (
            &[|_| {}, |a| a.id = "copy".to_string()],
            "auto-intake, copy",
        ),
        (&[|a| a.prompt = "none".to_string()], "auto-intake"),
    ];
    for (changes, ids) in cases {
        let world = World::new();
        changes.iter().for_each(|change| theirs(&world, *change));
        let said = apply(&world, &[REPO], None);
        assert_says(&said, 1, &["할 일:", ids, "atelier/health: 켜짐"]);
        let created = |call: &&String| call.starts_with("create");
        let changes = world.changes();
        let created: Vec<_> = changes.iter().filter(created).collect();
        assert_eq!(created, ["create atelier/health"]);

        let again = apply(&world, &[], None);
        assert_says(&again, 1, &["할 일:", ids]);
        assert!(!again.out.contains("바꿀 것이 없습니다"), "{}", again.out);
    }
}

#[test]
fn a_changed_text_is_not_turned_on_for_the_first_time() {
    let world = World::new();
    apply(&world, &[], None);
    world.change(INTAKE, |a| a.prompt.insert(0, 'x'));
    let said = apply(&world, &[REPO], None);
    assert_says(&said, 1, &["할 일:", "직접 켜세요"]);
    assert_eq!(enabled(&world), on([false, true]));
}

#[test]
fn a_refused_automation_can_be_made_by_hand_and_is_then_taken_over() {
    let world = World::new();
    // status, bots, automations, automations, create
    world.fail(5, Fault::Refused);
    let said = apply(&world, &[REPO], None);
    let command = [
        "할 일:",
        "no: not now",
        "orca automations create --name 'atelier/intake'",
        "--bot 'bot-1' ",
        "--disabled",
    ];
    assert_says(&said, 1, &command);
    assert_eq!(enabled(&world), [("atelier/health".to_string(), true)]);

    world.recover();
    let by_hand = Automation {
        id: "by-hand".to_string(),
        ..ade_support::stored(INTAKE)
    };
    world.automations.borrow_mut().push(by_hand);
    assert_says(&apply(&world, &[REPO], None), 0, &["이어받음"]);
    let entry = entry(&world, INTAKE);
    assert_eq!(entry["id"], "by-hand");
    // Nothing shows whether the user chose the rest.
    let written = entry["written"].as_object().unwrap();
    assert_eq!(written.keys().collect::<Vec<_>>(), ["prompt", "precheck"]);
}

#[test]
fn nothing_is_planned_from_what_cannot_be_read() {
    type Case = (fn(&World), &'static str);
    let cases: [Case; 6] = [
        (|world| world.running.set(false), "할 일: Orca가 실행 중이"),
        (|world| world.installed.set(false), "install.sh"),
        (|world| world.fail(1, Fault::NotDone), "실패:"),
        (|world| world.write("config.json", "{"), "실패:"),
        (|world| world.write("install.json", "{"), "실패:"),
        (
            |world| world.write("install.json", json!({"schema": 2})),
            "업데이트",
        ),
    ];
    for (spoil, told) in cases {
        for mode in [Mode::Apply, Mode::Ask, Mode::Show, Mode::Unasked] {
            let world = World::new();
            spoil(&world);
            let before = state(&world);
            let said = answering(&world, options(mode, &[REPO], None), &["y"]);
            assert_says(&said, 1, &[told, "바꾸지 않았습니다", "다시 실행"]);
            assert_eq!((world.changes(), state(&world)), (vec![], before));
        }
    }
}

#[test]
fn an_entry_in_another_form_stops_the_install() {
    let world = World::new();
    world.write(
        "install.json",
        json!({"schema": 1, "jobs": {"intake": {"id": "a"}}}),
    );
    assert_says(&apply(&world, &[REPO], None), 1, &["형식이 틀렸습니다"]);
    assert!(!world.path("config.json").exists());
}

fn assert_one_each(world: &World) {
    let automations = world.automations.borrow();
    for job in Job::ALL {
        let name = texts(job).name;
        assert!(automations.iter().filter(|a| a.name == name).count() <= 1);
    }
}

/// Runs an install in which each call in turn has `fault`, and then plain ones.
fn after_each(prepare: fn() -> World, repos: &[&str], fault: Fault) {
    let whole = prepare();
    whole.fail(usize::MAX, fault);
    assert_eq!(apply(&whole, repos, None).code, 0);
    let calls = whole.calls();
    assert!(calls.len() >= 5, "{calls:?}");
    for (at, call) in calls.iter().enumerate() {
        let world = prepare();
        world.fail(at + 1, fault);
        until_killed(|| apply(&world, repos, None));
        assert_one_each(&world);
        world.recover();
        let said = apply(&world, repos, None);
        // Nothing tells this from an automation that the user turned off.
        let not_done = [Fault::NotDone, Fault::KilledBefore].contains(&fault);
        let may_be_theirs = call.starts_with("on ") && not_done;
        let untold = may_be_theirs && fault == Fault::KilledBefore;
        assert_says(&said, i32::from(untold), &[]);
        assert_one_each(&world);
        if untold {
            assert_says(&said, 1, &["할 일:", "켜지 않았습니다", "--enabled"]);
        }
        if may_be_theirs {
            assert_says(&apply(&world, repos, None), 0, &[UNCLEAR]);
            let mut automations = world.automations.borrow_mut();
            let off = automations.iter_mut().filter(|a| !a.enabled);
            let turned_on: Vec<_> = off.map(|a| a.enabled = true).collect();
            assert_eq!(turned_on.len(), 1);
            drop(automations);
            assert_says(&apply(&world, repos, None), 0, &[]);
        }
        assert_eq!(enabled(&world).len(), 2, "{fault:?} at {call}");
        assert!(
            enabled(&world).iter().all(|(_, on)| *on),
            "{fault:?} {call}"
        );
        for job in Job::ALL {
            assert_eq!(entry(&world, job)["armed_at"], json!(AT));
        }
        let ledger = world.json("state/intake.json");
        for repo in [REPO].iter().chain(repos) {
            let baseline = &ledger["scopes"]["new.issue"][*repo]["baseline"];
            assert!(baseline.is_object(), "{repo}: {fault:?} at {call}");
        }
        world.changes();
        assert_says(&apply(&world, repos, None), 0, &["바꿀 것이 없습니다"]);
        assert_eq!(world.changes(), [""; 0]);
    }
}

#[test]
fn a_first_install_goes_on_wherever_it_was_cut() {
    for fault in FAULTS {
        after_each(World::new, &[REPO], fault);
    }
}

#[test]
fn an_update_goes_on_wherever_it_was_cut() {
    let outdated = || {
        let world = ready();
        outdate(&world);
        world
    };
    for fault in FAULTS {
        after_each(outdated, &[], fault);
    }
}

#[test]
fn adding_a_repo_goes_on_wherever_it_was_cut() {
    for fault in FAULTS {
        after_each(ready, &[OTHER], fault);
    }
}

/// Wherever an update is cut, the install after it leaves no distorted text on,
/// also when the automation could not be turned off at first.
#[test]
fn a_distorted_text_is_off_after_the_next_install_wherever_it_was_cut() {
    let distorting = || {
        let world = ready();
        outdate(&world);
        world
            .stores
            .set(|a| a.precheck.as_mut().unwrap().command.push(';'));
        world
    };
    let whole = distorting();
    whole.fail(usize::MAX, Fault::NotDone);
    assert_says(&apply(&whole, &[], None), 1, &["다르게 저장"]);
    let calls = whole.calls();
    assert!(calls.contains(&"off auto-1".to_string()), "{calls:?}");
    for fault in FAULTS {
        for (at, call) in calls.iter().enumerate() {
            let world = distorting();
            world.fail(at + 1, fault);
            until_killed(|| apply(&world, &[], None));
            world.recover();
            assert_says(&apply(&world, &[], None), 1, &[]);
            assert_eq!(
                enabled(&world),
                on([false, false]),
                "{fault:?} at {at} {call}"
            );
        }
    }
}

#[test]
fn a_lost_answer_does_not_create_again_in_the_same_install() {
    let world = World::new();
    world.fail(5, Fault::NotDone);
    let said = apply(&world, &[REPO], None);
    assert_says(&said, 1, &["실패:", "제한 시간"]);
    let changes = world.changes();
    let intake = changes
        .iter()
        .filter(|call| call.contains("atelier/intake"));
    assert_eq!(intake.count(), 1);
    assert!(entry(&world, INTAKE)["claimed_at"].is_number());

    let world = World::new();
    world.fail(5, Fault::AnswerLost);
    assert_says(&apply(&world, &[REPO], None), 0, &[]);
}

#[test]
fn an_automation_is_not_created_without_a_record_of_it() {
    let world = World::new();
    std::fs::create_dir_all(world.path("install.json.atelier.tmp")).unwrap();
    let said = apply(&world, &[REPO], None);
    assert_says(&said, 1, &["실패: 설치 기록을 쓰지 못했습니다"]);
    assert_eq!(world.changes(), [""; 0]);
}

#[test]
fn a_repo_without_a_baseline_gets_it_from_a_later_install() {
    let world = ready();
    world.change(INTAKE, |a| a.prompt.insert(0, 'x'));
    *world.ends.borrow_mut() = Box::new(|_, _| exited(5));
    assert_says(
        &apply(&world, &[OTHER], None),
        1,
        &["check baseline intake"],
    );
    assert_says(&apply(&world, &[], None), 1, &["check baseline intake"]);
    assert_says(&shown(&world, &[], None), 0, &[MARKS]);

    *world.ends.borrow_mut() = Box::new(|_, _| exited(0));
    world.changes();
    assert_says(&apply(&world, &[], None), 0, &[MARKS]);
    assert_eq!(world.changes(), ["baseline intake"]);
    assert!(world.automations.borrow()[0].prompt.starts_with('x'));
    assert_says(&apply(&world, &[], None), 0, &["바꿀 것이 없습니다"]);

    // One that the rule cannot read does not count.
    for memo in [json!(null), json!({"floor": "x"})] {
        let mut ledger = world.json("state/intake.json");
        ledger["scopes"]["new.issue"][REPO]["memo"] = memo;
        world.write("state/intake.json", ledger);
        world.changes();
        assert_says(&apply(&world, &[], None), 0, &[MARKS]);
        assert_eq!(world.changes(), ["baseline intake"]);
    }
}

/// Both automations are on, and the record does not say so.
fn untried() -> World {
    let world = ready();
    let mut record = world.json("install.json");
    for job in Job::ALL {
        let entry = record["jobs"][job.name()].as_object_mut().unwrap();
        entry.remove("armed_at");
    }
    world.write("install.json", record);
    world
}

#[test]
fn an_automation_that_is_on_without_a_test_is_tested() {
    let world = untried();
    world.change(INTAKE, |a| a.prompt.insert(0, 'x'));
    std::fs::remove_file(world.path("state/intake.json")).unwrap();
    assert_says(&shown(&world, &[], None), 0, &["켜진 채로 시험"]);
    *world.ends.borrow_mut() = Box::new(|action, _| match action {
        Action::Baseline => exited(0),
        Action::Run => exited(5),
    });
    for _ in 0..2 {
        let said = apply(&world, &[], None);
        assert_says(&said, 1, &["할 일:", "켜 둔 채", "atelier/intake: 켜짐"]);
        assert_eq!(enabled(&world), on([true, true]));
        for job in Job::ALL {
            assert_eq!(entry(&world, job)["armed_at"], Value::Null);
        }
    }
    *world.ends.borrow_mut() = Box::new(|_, _| exited(1));
    std::fs::remove_file(world.path("state/intake.json")).unwrap();
    world.changes();
    assert_says(&apply(&world, &[], None), 1, &["할 일:", "켜 둔 채"]);
    assert_eq!(world.changes(), ["baseline intake", "run health"]);

    *world.ends.borrow_mut() = Box::new(|action, _| match action {
        Action::Baseline => exited(0),
        Action::Run => exited(1),
    });
    assert_says(&apply(&world, &[], None), 0, &["시험"]);
    assert_eq!(world.changes(), ["baseline intake", "run intake"]);
    assert_eq!(entry(&world, INTAKE)["armed_at"], AT);
    assert!(world.automations.borrow()[0].prompt.starts_with('x'));
}

const EDITS: [Meanwhile; 3] = [
    |world| world.change(INTAKE, |a| a.prompt.insert(0, 'x')),
    |world| world.change(INTAKE, |a| a.precheck = None),
    |world| world.change(INTAKE, |a| a.bot.as_mut().unwrap().id = "bot-2".to_string()),
];

#[test]
fn an_automation_that_changes_during_its_test_is_not_turned_on() {
    let turned_on: Meanwhile = |world| world.change(INTAKE, |a| a.enabled = true);
    for meanwhile in EDITS.into_iter().chain([turned_on]) {
        let world = World::new();
        world.after.set(Some(("run intake", meanwhile)));
        let said = apply(&world, &[REPO], None);
        assert_says(&said, 1, &["실패:", "바뀌었습니다", "health: 켜짐"]);
        let changes = world.changes();
        assert!(!changes.contains(&"on auto-1".to_string()), "{changes:?}");
        assert_eq!(entry(&world, INTAKE)["armed_at"], Value::Null);
    }
}

#[test]
fn an_automation_that_changes_while_it_is_turned_on_is_no_success() {
    for meanwhile in EDITS {
        let world = World::new();
        world.after.set(Some(("on auto-1", meanwhile)));
        let said = apply(&world, &[REPO], None);
        assert_says(&said, 1, &["실패:", "바뀌었습니다", "intake: 켜짐"]);
        assert_eq!(entry(&world, INTAKE)["armed_at"], Value::Null);
        assert_eq!(said.out.matches("시험하고 켰습니다").count(), 1);
    }
}

#[test]
fn an_automation_that_changes_before_its_new_text_is_left_as_it_is() {
    let edits: [Meanwhile; 3] = [
        |world| world.change(HEALTH, |a| a.prompt.insert(0, 'x')),
        |world| world.change(HEALTH, |a| a.enabled = false),
        |world| world.automations.borrow_mut().retain(|a| a.id != "auto-2"),
    ];
    for meanwhile in edits {
        let world = ready();
        outdate(&world);
        world.after.set(Some(("baseline intake", meanwhile)));
        assert_says(&apply(&world, &[OTHER], None), 1, &["실패:"]);
        assert_eq!(
            world.changes(),
            ["baseline intake", "edit auto-1 prompt+precheck"]
        );
    }
}

/// Runs an install whose report does not reach the user.
fn assert_unheard(world: &World) {
    struct Closed;
    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let before = entry(world, INTAKE);
    let (outside, files) = (world.outside(), world.files());
    let call = Call {
        installer: Installer {
            outside: &outside,
            files: &files,
        },
        options: options(Mode::Apply, &[], None),
        gh: None,
        orca: None,
    };
    let (mut out, mut err) = (Closed, Vec::new());
    let code = run(
        &call,
        &mut io::empty(),
        &mut Output::new(&mut out, &mut err),
    );
    assert_eq!(code, 1);
    assert_eq!(entry(world, INTAKE), before);
}

#[test]
fn what_was_turned_off_after_an_unrecorded_start_stays_off() {
    let world = World::new();
    world.after.set(Some(("on auto-1", |world| {
        std::fs::create_dir(world.path("install.json.atelier.tmp")).unwrap();
    })));
    assert_says(&apply(&world, &[REPO], None), 1, &["기록을 쓰지 못"]);
    std::fs::remove_dir(world.path("install.json.atelier.tmp")).unwrap();
    assert_eq!(entry(&world, INTAKE)["armed_at"], Value::Null);
    world.change(INTAKE, |a| a.enabled = false);
    world.changes();
    let told = ["할 일:", "--enabled", "atelier/intake: 꺼짐"];
    assert_says(&shown(&world, &[], None), 0, &["할 일:", "--enabled"]);
    assert_unheard(&world);
    assert!(!world.changes().contains(&"on auto-1".to_string()));
    assert_says(&apply(&world, &[], None), 1, &told);
    for _ in 0..2 {
        assert_says(&apply(&world, &[], None), 0, &[UNCLEAR]);
    }
    assert_eq!(world.changes(), [""; 0]);

    assert_tested_once_on(&world);
}

/// The user turns `intake` on, which passed no test yet.
#[track_caller]
fn assert_tested_once_on(world: &World) {
    assert_eq!(entry(world, INTAKE)["armed_at"], Value::Null);
    world.change(INTAKE, |a| a.enabled = true);
    world.changes();
    *world.ends.borrow_mut() = Box::new(|_, _| exited(5));
    assert_says(&apply(world, &[], None), 1, &["할 일:", "켜 둔 채"]);
    assert_eq!(world.changes(), ["run intake"]);
    *world.ends.borrow_mut() = Box::new(|_, _| exited(1));
    assert_says(&apply(world, &[], None), 0, &["시험했습니다"]);
    assert_eq!(entry(world, INTAKE)["armed_at"], AT);
    world.changes();
    assert_says(&apply(world, &[], None), 0, &[]);
    assert_eq!(world.changes(), [""; 0]);
}

#[test]
fn a_refused_start_is_tried_again() {
    let world = World::new();
    world.fail_on("on auto-1", Fault::Refused);
    for _ in 0..2 {
        assert_says(&apply(&world, &[REPO], None), 1, &["켜지 못했습니다"]);
        assert_eq!(enabled(&world), on([false, true]));
    }
    world.recover();
    assert_says(&apply(&world, &[], None), 0, &[]);
    assert_eq!(enabled(&world), on([true, true]));
}

#[test]
fn issues_that_were_marked_before_are_not_told_as_marked_again() {
    let world = World::new();
    assert_says(&shown(&world, &[REPO], None), 0, &[MARKS]);
    world.fail_on("on auto-1", Fault::Refused);
    assert_says(&apply(&world, &[REPO], None), 1, &[MARKS]);
    world.recover();
    let plan = shown(&world, &[], None);
    assert_says(&plan, 0, &["atelier/intake: 시험한 뒤에 켬"]);
    assert_says(&shown(&world, &[OTHER], None), 0, &[MARKS]);
    world.changes();
    let said = apply(&world, &[], None);
    assert_says(&said, 0, &["시험하고 켰습니다"]);
    assert!(!said.out.contains(MARKS), "{}", said.out);
    let changes = ["baseline intake", "run intake", "on auto-1"];
    assert_eq!(world.changes(), changes);
}

#[test]
fn a_text_that_is_stored_late_and_distorted_is_turned_off() {
    let world = ready();
    outdate(&world);
    world.fail_on("edit auto-1 prompt+precheck", Fault::NotDone);
    assert_says(&apply(&world, &[], None), 1, &["바꾸지 못", "제한 시간"]);
    assert_eq!(enabled(&world), on([true, true]));
    world.recover();
    let late = format!("{};", texts(INTAKE).precheck);
    world.change(INTAKE, |a| {
        a.prompt = texts(INTAKE).prompt.to_string();
        a.precheck.as_mut().unwrap().command = late.clone();
    });
    assert_says(&apply(&world, &[], None), 1, &["할 일:", "꺼 두었습니다"]);
    assert_eq!(enabled(&world), on([false, true]));
    let stored = world.automations.borrow()[0].precheck.clone();
    assert_eq!(stored.unwrap().command, late);
}

#[test]
fn a_distorted_text_is_found_beside_one_that_was_not_replaced() {
    let world = ready();
    outdate(&world);
    world.stores.set(|a| {
        let mark = a.prompt.lines().last().unwrap().to_string();
        a.prompt = format!("an older prompt\n{mark}");
        a.precheck.as_mut().unwrap().command.push(';');
    });
    assert_says(&apply(&world, &[], None), 1, &["다르게 저장", "바꾸지 못"]);
    assert_eq!(enabled(&world), on([false, false]));
}

#[test]
fn a_text_that_no_install_knows_after_a_cut_is_turned_off_and_kept() {
    let world = ready();
    outdate(&world);
    world
        .stores
        .set(|a| a.precheck.as_mut().unwrap().command.push(';'));
    world.fail_on("edit auto-1 prompt+precheck", Fault::KilledAfter);
    assert!(until_killed(|| apply(&world, &[], None)).is_none());
    world.recover();
    world.stores.set(|_| {});
    let text = world.automations.borrow()[0].precheck.clone();
    assert_says(&shown(&world, &[], None), 0, &["끔"]);

    let said = apply(&world, &[], None);
    let parts = [
        "할 일:",
        "직접 고쳤",
        "orca automations edit 'auto-1' --enabled",
    ];
    assert_says(&said, 1, &parts);
    assert_eq!(enabled(&world), on([false, true]));
    assert_says(&apply(&world, &[], None), 1, &["할 일:", "직접 켜세요"]);
    assert_eq!(world.automations.borrow()[0].precheck, text);

    // It is the text of the user from now on.
    world.change(INTAKE, |a| a.enabled = true);
    assert_says(&apply(&world, &[], None), 0, &[]);
    assert_eq!(enabled(&world), on([true, true]));
    assert_eq!(world.automations.borrow()[0].precheck, text);
}

#[test]
fn settings_that_change_stop_an_install_that_does_not_write_them() {
    let world = ready();
    outdate(&world);
    let mut theirs = world.json("config.json");
    theirs["account"] = json!("someone");
    let before = || world.write("config.json", &theirs);
    let mut answers = Answers {
        given: vec!["y"],
        before: &before,
    };
    let said = act(&world, options(Mode::Ask, &[], None), &mut answers);
    assert_says(&said, 1, &["file_changed", "바꾸지 않았습니다"]);
    assert_eq!(world.changes(), [""; 0]);
}

#[test]
fn a_command_to_paste_never_holds_a_changed_id() {
    let world = World::new();
    *world.bots.borrow_mut() = vec![Bot {
        id: "a\u{202e}b".to_string(),
        ..bot(1, "assistant")
    }];
    world.fail_on("create atelier/intake", Fault::Refused);
    let said = apply(&world, &[REPO], Some("a\u{202e}b"));
    assert_says(&said, 1, &["할 일:", "a\\u{202e}b", "다른 봇"]);
    assert!(!said.out.contains("automations create"), "{}", said.out);
    assert!(!said.out.contains("--bot"), "{}", said.out);
    assert!(!said.out.contains('\u{202e}'));
}

#[test]
fn an_enabled_automation_that_changes_during_its_test_is_no_success() {
    let removed: Meanwhile = |world| world.automations.borrow_mut().retain(|a| a.id != "auto-1");
    for meanwhile in EDITS.into_iter().chain([removed]) {
        let world = untried();
        world.after.set(Some(("run intake", meanwhile)));
        let said = apply(&world, &[], None);
        assert_says(&said, 1, &["실패:", "atelier/health: 켜짐"]);
        assert_eq!(said.out.matches("시험했습니다").count(), 1, "{}", said.out);
        assert_eq!(entry(&world, INTAKE)["armed_at"], Value::Null);
    }
}

#[test]
fn an_untried_automation_that_the_user_turns_off_stays_off() {
    let off: Meanwhile = |world| world.change(INTAKE, |a| a.enabled = false);
    let during = untried();
    during.after.set(Some(("run intake", off)));
    let after = untried();
    *after.ends.borrow_mut() = Box::new(|_, _| exited(5));
    for world in [&during, &after] {
        assert_says(&apply(world, &[], None), 1, &[]);
    }
    off(&after);
    *after.ends.borrow_mut() = Box::new(|_, _| exited(1));
    for world in [during, after] {
        assert_says(&apply(&world, &[], None), 1, &["할 일:", "--enabled"]);
        assert_says(&apply(&world, &[], None), 0, &[UNCLEAR]);
        assert_eq!(enabled(&world), on([false, true]));
    }
}

#[test]
fn a_start_without_an_answer_tells_how_to_turn_it_on() {
    let world = World::new();
    world.fail_on("on auto-1", Fault::NotDone);
    let said = apply(&world, &[REPO], None);
    let command = "orca automations edit 'auto-1' --enabled";
    assert_says(&said, 1, &["실패:", "Orca에서 켜졌는지", command]);
    assert!(!said.out.contains("다시 실행하세요"), "{}", said.out);
    world.recover();
    assert_says(&apply(&world, &[], None), 0, &[UNCLEAR]);
    assert_tested_once_on(&world);
}

#[test]
fn a_copy_is_told_and_left_as_it_is() {
    for (is_there, enabled, code, label) in [
        (true, true, 1, "할 일:"),
        (true, false, 0, "알림:"),
        (false, true, 1, "할 일:"),
        (false, false, 0, "알림:"),
    ] {
        let world = ready();
        let mut automations = world.automations.take();
        let copy = Automation {
            id: "auto-copy".to_string(),
            name: "my\u{1b} copy".to_string(),
            enabled,
            ..automations[0].clone()
        };
        automations.retain(|a| is_there || a.id != "auto-1");
        automations.push(copy);
        *world.automations.borrow_mut() = automations;
        let before = state(&world);
        assert_says(&shown(&world, &[], None), 0, &[label, "auto-copy"]);
        for _ in 0..2 {
            let said = apply(&world, &[], None);
            assert_says(&said, code, &[label, "my\\u{1b} copy", "auto-copy"]);
            assert!(!said.out.contains('\u{1b}'));
            assert_eq!(world.changes(), [""; 0]);
        }
        assert_eq!(state(&world), before);
    }
}

#[test]
fn what_a_check_told_is_passed_on_when_it_worked() {
    let world = World::new();
    *world.ends.borrow_mut() = Box::new(|action, job| End::Exited {
        code: Some(if action == Action::Run { 1 } else { 0 }),
        stdout: format!("{} of {} worked\n", action.name(), job.name()),
        stderr: format!("{} told\n\n\u{1b}more\n", action.name()),
    });
    let said = apply(&world, &[REPO], None);
    let parts = [
        "baseline of intake worked",
        "baseline told",
        "run told",
        "\\u{1b}more",
        "`atelier check run health`",
    ];
    assert_says(&said, 0, &parts);
    assert!(!said.out.contains("run of intake worked"), "{}", said.out);
    assert_eq!(enabled(&world), on([true, true]));
}
