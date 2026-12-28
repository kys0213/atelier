mod fake_command;
mod orca_inside;

use atelier::shared::exec;
use atelier::sources::orca::{
    Automation, AutomationBot, Bot, ContentChange, NewAutomation, Orca, OrcaCli, OrcaError,
    Precheck, Refusal, Run, Runtime, APP_PATH, CALL_LIMIT, STATUS_CALL_LIMIT,
};
use fake_command::add_command;
use orca_inside::assert_inside;
use serde_json::{json, Map, Value};
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tempfile::TempDir;

const ISOLATED: &str = "ATELIER_TEST_ISOLATED";

/// Keeps what it was given, and answers with the files beside it.
const ANSWER: &str = r#"
printf '%s\0' "$@" > "$0.args"
pwd -P > "$0.pwd"
env > "$0.env"
cat "$0.answer"
exit "$(cat "$0.code")"
"#;

/// Runs `test`, the body of the test `name`, in a process of its own that has
/// no environment but a temporary HOME and `given`.
fn isolated(name: &str, given: &[(&str, &str)], test: impl FnOnce()) {
    if std::env::var_os(ISOLATED).is_some() {
        return test();
    }
    let home = TempDir::new().unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", name])
        .env_clear()
        .env("HOME", home.path())
        .env("PATH", "/usr/bin:/bin")
        .env(ISOLATED, "1")
        .envs(given.iter().copied());
    let ended = exec::run(&mut command, home.path(), Duration::from_secs(120)).unwrap();
    let shown = String::from_utf8_lossy(&ended.stdout);
    assert!(
        ended.code == Some(0) && shown.contains("1 passed"),
        "{shown}"
    );
}

struct Fixture {
    home: TempDir,
}

impl Fixture {
    fn new(body: &str) -> Self {
        let home = TempDir::new().unwrap();
        for folder in ["bin", "app", "folder"] {
            std::fs::create_dir(home.path().join(folder)).unwrap();
        }
        let fx = Fixture { home };
        add_command(&fx.at("bin/orca"), body);
        fx
    }

    fn saying(answer: impl ToString, code: i32) -> Self {
        let fx = Self::new(ANSWER);
        std::fs::write(fx.at("bin/orca.answer"), answer.to_string()).unwrap();
        std::fs::write(fx.at("bin/orca.code"), code.to_string()).unwrap();
        fx
    }

    fn answering(result: Value) -> Self {
        Self::saying(envelope(result), 0)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    fn text(&self, name: &str) -> String {
        self.at(name).to_str().unwrap().to_string()
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.at(name)).unwrap()
    }

    fn orca(&self) -> OrcaCli {
        self.only_inside(OrcaCli {
            configured: None,
            path: Some(OsString::from(self.text("bin") + ":/usr/bin:/bin")),
            app: self.text("app/orca"),
            folder: self.at("folder"),
            limit: Duration::from_secs(60),
        })
    }

    fn only_inside(&self, orca: OrcaCli) -> OrcaCli {
        assert_inside(self.home.path(), &orca);
        orca
    }

    fn args(&self) -> Vec<String> {
        let args = self.read("bin/orca.args");
        let args = args.strip_suffix('\0').unwrap().split('\0');
        args.map(str::to_string).collect()
    }
}

fn envelope(result: Value) -> Value {
    json!({"id": "call-1", "ok": true, "result": result, "_meta": {"runtimeId": "r"}})
}

fn status() -> Value {
    json!({"app": {"running": true, "pid": 1},
           "runtime": {"state": "ready", "reachable": true, "appVersion": "1.4.323"}})
}

fn bot() -> Value {
    json!({"id": "bot-1", "name": "assistant", "agent": "claude", "paused": false})
}

fn automation() -> Value {
    json!({
        "id": "auto-1", "name": "atelier/intake", "prompt": "a\nb\n",
        "precheck": {"command": "exit 1", "timeoutSeconds": 60},
        "agentId": "claude",
        "bot": {"botId": "bot-1", "runsIn": "new", "resultsTo": "chat",
                "agentSetup": {"agent": "claude", "launch": {"model": "m", "options": {}}}},
        "rrule": "FREQ=HOURLY", "enabled": false,
        "lastRunAt": 5, "nextRunAt": null, "updatedAt": 6,
        "x_large": [1.5, 1e30, 18446744073709551615u64, -3],
    })
}

fn map(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

fn run() -> Value {
    json!({"automationId": "auto-1", "status": "skipped_precheck", "trigger": "schedule",
           "scheduledFor": 5, "startedAt": 7, "precheckResult": {"exitCode": 1}})
}

fn without(mut value: Value, pointer: &str) -> Value {
    let (parent, field) = pointer.rsplit_once('/').unwrap();
    let parent = value.pointer_mut(parent).unwrap().as_object_mut().unwrap();
    assert!(parent.shift_remove(field).is_some(), "{pointer}");
    value
}

fn with(mut value: Value, pointer: &str, new: Value) -> Value {
    *value.pointer_mut(pointer).unwrap() = new;
    value
}

type Call = fn(&OrcaCli) -> Result<(), OrcaError>;

const NEW: NewAutomation = NewAutomation {
    name: "atelier/intake",
    schedule: "*/10 * * * *",
    prompt: "\"$HOME/x\" 한 줄\n`id` $(id)\n[atelier:intake]",
    bot: "bot-1",
    precheck: "\"$HOME/x\" run; exit 0",
};

const READS: [Call; 4] = [
    |orca| orca.runtime().map(drop),
    |orca| orca.bots().map(drop),
    |orca| orca.automations().map(drop),
    |orca| orca.runs("auto-1").map(drop),
];

const WRITES: [Call; 4] = [
    |orca| orca.create(&NEW),
    |orca| orca.set_content("auto-1", ContentChange::Prompt("p")),
    |orca| orca.set_enabled("auto-1", true),
    |orca| orca.remove("auto-1"),
];

fn every_call() -> impl Iterator<Item = Call> {
    READS.into_iter().chain(WRITES)
}

#[test]
fn the_runtime_is_read() {
    isolated("the_runtime_is_read", &[], || {
        let fx = Fixture::answering(status());
        let expected = Runtime {
            app_running: true,
            reachable: true,
            app_version: Some("1.4.323".to_string()),
        };
        assert_eq!(fx.orca().runtime(), Ok(expected.clone()));
        assert_eq!(fx.args(), ["status", "--json"]);

        let fx = Fixture::answering(without(status(), "/runtime/appVersion"));
        let unversioned = Runtime {
            app_version: None,
            ..expected
        };
        assert_eq!(fx.orca().runtime(), Ok(unversioned.clone()));
        let off = json!({"app": {"running": false, "pid": null},
                         "runtime": {"state": "not_running", "reachable": false}});
        let off_too = Runtime {
            app_running: false,
            reachable: false,
            ..unversioned
        };
        let fx = Fixture::answering(off);
        assert_eq!(fx.orca().runtime(), Ok(off_too));
    });
}

#[test]
fn the_bots_are_read() {
    isolated("the_bots_are_read", &[], || {
        let fx = Fixture::answering(json!({"bots": [bot()], "unreachable": []}));
        let expected = Bot {
            id: "bot-1".to_string(),
            name: "assistant".to_string(),
            paused: false,
            server: None,
        };
        assert_eq!(fx.orca().bots(), Ok(vec![expected.clone()]));
        assert_eq!(fx.args(), ["bot", "list", "--json"]);
        for server in [json!("far"), json!({"id": "s-1", "name": "far"})] {
            let mut far = bot();
            far["server"] = server.clone();
            let mut near = bot();
            near["server"] = Value::Null;
            let fx = Fixture::answering(json!({"bots": [far, near]}));
            let elsewhere = Bot {
                server: Some(server),
                ..expected.clone()
            };
            assert_eq!(fx.orca().bots(), Ok(vec![elsewhere, expected.clone()]));
        }
        let none = Fixture::answering(json!({"bots": []}));
        assert_eq!(none.orca().bots(), Ok(vec![]));
    });
}

#[test]
fn the_automations_are_read_as_they_are_stored() {
    isolated("the_automations_are_read_as_they_are_stored", &[], || {
        let fx = Fixture::answering(json!({"automations": [automation()], "orphanCount": 0}));
        let full = Automation {
            id: "auto-1".to_string(),
            name: "atelier/intake".to_string(),
            prompt: "a\nb\n".to_string(),
            precheck: Some(Precheck {
                command: "exit 1".to_string(),
                timeout_seconds: 60,
                others: Map::new(),
            }),
            rrule: Some("FREQ=HOURLY".to_string()),
            enabled: false,
            bot: Some(AutomationBot {
                id: "bot-1".to_string(),
                agent_setup: Some(automation()["bot"]["agentSetup"].clone()),
                others: map(json!({"runsIn": "new", "resultsTo": "chat"})),
            }),
            others: map(json!({"x_large": automation()["x_large"]})),
        };
        assert_eq!(fx.orca().automations(), Ok(vec![full.clone()]));
        assert_eq!(fx.args(), ["automations", "list", "--json"]);

        let plain = Automation {
            precheck: None,
            rrule: None,
            bot: None,
            ..full.clone()
        };
        let optional = ["/precheck", "/rrule", "/bot"];
        let missing = optional.into_iter().fold(automation(), without);
        let nulls = |value, pointer| with(value, pointer, Value::Null);
        let null = optional.into_iter().fold(automation(), nulls);
        for listed in [missing, null] {
            let fx = Fixture::answering(json!({"automations": [listed]}));
            assert_eq!(fx.orca().automations(), Ok(vec![plain.clone()]));
        }
        let default_agent = without(automation(), "/bot/agentSetup");
        let fx = Fixture::answering(json!({"automations": [default_agent]}));
        let found = fx.orca().automations().unwrap().remove(0);
        assert_eq!(found.bot.unwrap().agent_setup, None);
        let null_agent = with(automation(), "/bot/agentSetup", Value::Null);
        let fx = Fixture::answering(json!({"automations": [null_agent]}));
        let found = fx.orca().automations().unwrap().remove(0);
        assert_eq!(found.bot.unwrap().agent_setup, Some(Value::Null));
    });
}

#[test]
fn the_last_runs_of_one_automation_are_read() {
    isolated("the_last_runs_of_one_automation_are_read", &[], || {
        let waiting = with(run(), "/startedAt", Value::Null);
        let unstarted = without(run(), "/startedAt");
        let fx = Fixture::answering(json!({"runs": [run(), waiting, unstarted]}));
        let expected = [Some(7), None, None].map(|started_at| Run {
            status: "skipped_precheck".to_string(),
            started_at,
        });
        assert_eq!(fx.orca().runs("auto-1"), Ok(expected.to_vec()));
        assert_eq!(
            fx.args(),
            [
                "automations",
                "runs",
                "--id",
                "auto-1",
                "--limit",
                "100",
                "--json"
            ]
        );
    });
}

#[test]
fn an_automation_is_created_disabled_with_its_texts_untouched() {
    let name = "an_automation_is_created_disabled_with_its_texts_untouched";
    isolated(name, &[], || {
        let fx = Fixture::saying(json!({"ok": true}), 0);
        assert_eq!(fx.orca().create(&NEW), Ok(()));
        assert_eq!(
            fx.args(),
            [
                "automations",
                "create",
                "--name",
                NEW.name,
                "--trigger",
                NEW.schedule,
                "--prompt",
                NEW.prompt,
                "--bot",
                NEW.bot,
                "--runs-in",
                "new",
                "--precheck",
                NEW.precheck,
                "--precheck-timeout",
                "60",
                "--disabled",
                "--json",
            ]
        );
    });
}

#[test]
fn a_change_names_only_what_it_changes() {
    isolated("a_change_names_only_what_it_changes", &[], || {
        let edit = ["automations", "edit", "auto-1"];
        let cases: [(Call, &[&str]); 6] = [
            (
                |orca| orca.set_content("auto-1", ContentChange::Prompt("p\nq")),
                &["--prompt", "p\nq"],
            ),
            (
                |orca| orca.set_content("auto-1", ContentChange::Precheck("c")),
                &["--precheck", "c"],
            ),
            (
                |orca| {
                    let (prompt, precheck) = ("p\nq", "c");
                    orca.set_content("auto-1", ContentChange::Both { prompt, precheck })
                },
                &["--prompt", "p\nq", "--precheck", "c"],
            ),
            (|orca| orca.set_enabled("auto-1", true), &["--enabled"]),
            (|orca| orca.set_enabled("auto-1", false), &["--disabled"]),
            (|orca| orca.remove("auto-1"), &[]),
        ];
        for (call, changed) in cases {
            let fx = Fixture::saying(json!({"ok": true}), 0);
            assert_eq!(call(&fx.orca()), Ok(()));
            let start = if changed.is_empty() {
                ["automations", "remove", "auto-1"]
            } else {
                edit
            };
            assert_eq!(fx.args(), [&start, changed, &["--json"]].concat());
        }
    });
}

#[test]
fn a_change_is_believed_by_its_ok_alone() {
    isolated("a_change_is_believed_by_its_ok_alone", &[], || {
        for answer in [
            json!({"ok": true}),
            json!({"ok": true, "result": null}),
            json!({"ok": true, "result": {"automation": {"id": 3}}}),
        ] {
            let fx = Fixture::saying(&answer, 0);
            for call in WRITES {
                assert_eq!(call(&fx.orca()), Ok(()), "{answer}");
            }
        }
    });
}

#[test]
fn a_refusal_keeps_the_reason_that_can_be_read() {
    isolated("a_refusal_keeps_the_reason_that_can_be_read", &[], || {
        let reason = Refusal {
            code: "not_found".to_string(),
            message: "no such automation".to_string(),
        };
        let error = json!({"code": "not_found", "message": "no such automation"});
        for (answer, code, reason) in [
            (
                json!({"ok": false, "error": error}),
                1,
                Some(reason.clone()),
            ),
            (json!({"ok": false, "error": error}), 0, Some(reason)),
            (json!({"ok": false}), 1, None),
            (json!({"ok": false, "error": "text"}), 1, None),
            (json!({"ok": false, "error": {"code": 3}}), 1, None),
        ] {
            let fx = Fixture::saying(&answer, code);
            for call in every_call() {
                let refused = Err(OrcaError::Refused(reason.clone()));
                assert_eq!(call(&fx.orca()), refused, "{answer}");
            }
        }
    });
}

#[test]
fn an_answer_in_another_form_is_a_failure() {
    isolated("an_answer_in_another_form_is_a_failure", &[], || {
        let unexpected = Err(OrcaError::UnexpectedFormat);
        for answer in [
            "",
            "{",
            "null",
            "[]",
            "{}",
            r#"{"ok": "true"}"#,
            r#"{"ok": null}"#,
        ] {
            let fx = Fixture::saying(answer, 0);
            for call in every_call() {
                assert_eq!(call(&fx.orca()), unexpected, "{answer}");
            }
        }
        for answer in [
            json!({"ok": true}),
            envelope(Value::Null),
            envelope(json!({})),
            envelope(json!([])),
        ] {
            let fx = Fixture::saying(&answer, 0);
            for call in READS {
                assert_eq!(call(&fx.orca()), unexpected, "{answer}");
            }
        }
    });
}

#[test]
fn a_needed_field_is_never_filled_in() {
    isolated("a_needed_field_is_never_filled_in", &[], || {
        let [runtime, bots, automations, runs] = READS;
        let automation_list = |automation| json!({"automations": [automation]});
        let mut cases: Vec<(Call, Value)> = Vec::new();
        cases.push((runtime, with(status(), "/runtime/appVersion", json!(3))));
        for field in ["/app", "/app/running", "/runtime/reachable"] {
            cases.push((runtime, without(status(), field)));
            cases.push((runtime, with(status(), field, json!(3))));
        }
        for field in ["/id", "/name", "/paused"] {
            cases.push((bots, json!({"bots": [bot(), without(bot(), field)]})));
            cases.push((bots, json!({"bots": [with(bot(), field, Value::Null)]})));
        }
        for field in [
            "/id",
            "/name",
            "/prompt",
            "/enabled",
            "/precheck/command",
            "/precheck/timeoutSeconds",
            "/bot/botId",
        ] {
            cases.push((automations, automation_list(without(automation(), field))));
            let null = with(automation(), field, Value::Null);
            cases.push((automations, automation_list(null)));
        }
        for field in ["/precheck", "/rrule", "/bot"] {
            let wrong = with(automation(), field, json!(3));
            cases.push((automations, automation_list(wrong)));
        }
        cases.push((runs, json!({"runs": [without(run(), "/status")]})));
        let text = with(run(), "/startedAt", json!("2026-12-28T00:00:00Z"));
        cases.push((runs, json!({"runs": [text]})));
        for (call, result) in cases {
            let shown = result.to_string();
            let fx = Fixture::answering(result);
            assert_eq!(
                call(&fx.orca()),
                Err(OrcaError::UnexpectedFormat),
                "{shown}"
            );
        }
    });
}

#[test]
fn a_program_that_ends_badly_is_a_failure() {
    isolated("a_program_that_ends_badly_is_a_failure", &[], || {
        for answer in ["", "usage", r#"{"ok": true}"#] {
            let fx = Fixture::saying(answer, 3);
            for call in every_call() {
                let failed = Err(OrcaError::Failed(Some(3)));
                assert_eq!(call(&fx.orca()), failed, "{answer}");
            }
        }
        let killed = Fixture::new("kill -9 $$");
        assert_eq!(killed.orca().bots(), Err(OrcaError::Failed(None)));
        let flooding = Fixture::new("cat \"$0.bytes\"; exec sleep 60");
        let bytes = vec![b'x'; exec::OUTPUT_LIMIT as usize + 1];
        std::fs::write(flooding.at("bin/orca.bytes"), bytes).unwrap();
        assert_eq!(flooding.orca().bots(), Err(OrcaError::OutputTooLarge));
    });
}

#[test]
fn a_call_ends_at_its_limit() {
    assert_eq!((CALL_LIMIT.as_secs(), STATUS_CALL_LIMIT.as_secs()), (20, 5));
    isolated("a_call_ends_at_its_limit", &[], || {
        let sleeping = Fixture::new("exec sleep 60");
        let orca = OrcaCli {
            limit: Duration::from_millis(200),
            ..sleeping.orca()
        };
        for call in every_call() {
            assert_eq!(call(&orca), Err(OrcaError::TimedOut));
        }
    });
}

/// Answers with the place it was started from as the version.
const PLACE: &str = r#"
printf '{"ok":true,"result":{"app":{"running":true},"runtime":{"reachable":true,"appVersion":"%s"}}}' "$0"
"#;

#[test]
fn the_settings_come_before_path_and_path_before_the_app() {
    assert!(Path::new(APP_PATH).is_absolute());
    let name = "the_settings_come_before_path_and_path_before_the_app";
    isolated(name, &[], || {
        let fx = Fixture::new(PLACE);
        add_command(&fx.at("app/orca"), PLACE);
        add_command(&fx.at("folder/orca"), PLACE);
        std::fs::write(fx.at("plain"), "").unwrap();
        let ask = |configured: Option<&str>, path: Option<&str>, app: &str| {
            let orca = fx.only_inside(OrcaCli {
                configured: configured.map(|name| fx.text(name)),
                path: path.map(OsString::from),
                app: fx.text(app),
                ..fx.orca()
            });
            orca.runtime().map(|runtime| runtime.app_version.unwrap())
        };
        let bin = fx.text("bin");
        let (found, bare) = (Some(bin.as_str()), Some("/usr/bin:/bin"));
        let folder = Some("folder/orca");

        assert_eq!(ask(folder, found, "app/orca"), Ok(fx.text("folder/orca")));
        assert_eq!(ask(None, found, "app/orca"), Ok(fx.text("bin/orca")));
        assert_eq!(ask(None, bare, "app/orca"), Ok(fx.text("app/orca")));
        assert_eq!(ask(None, None, "app/orca"), Ok(fx.text("app/orca")));
        assert_eq!(ask(None, bare, "missing"), Err(OrcaError::NotFound));
        for unusable in ["missing", "plain", "folder"] {
            let asked = ask(Some(unusable), found, "app/orca");
            assert_eq!(asked, Err(OrcaError::NotFound), "{unusable}");
        }
        for configured in [None, folder] {
            for relative in ["", ".:bin"] {
                let asked = ask(configured, Some(relative), "app/orca");
                assert_eq!(asked, Err(OrcaError::PathUnusable), "{relative:?}");
            }
        }
    });
}

#[test]
fn a_folder_that_cannot_hold_the_output_is_told() {
    isolated("a_folder_that_cannot_hold_the_output_is_told", &[], || {
        let fx = Fixture::answering(status());
        let orca = OrcaCli {
            folder: fx.at("missing"),
            ..fx.orca()
        };
        assert_eq!(orca.runtime(), Err(OrcaError::Io(ErrorKind::NotFound)));
        assert!(!fx.at("bin/orca.args").exists());
    });
}

#[test]
fn orca_does_not_see_variables_that_change_its_target() {
    let given = [
        ("ORCA_ENVIRONMENT", "elsewhere"),
        ("ORCA_PAIRING_CODE", "made-up"),
        ("ORCA_SOMETHING_NEW", ""),
        ("MY_ORCA_NOTE", "kept"),
    ];
    let name = "orca_does_not_see_variables_that_change_its_target";
    isolated(name, &given, || {
        let fx = Fixture::saying(json!({"ok": false}), 1);
        let mut orca = fx.orca();
        let mut path = OsString::from("relative:");
        path.push(orca.path.unwrap());
        orca.path = Some(path);
        let orca = fx.only_inside(orca);
        for call in every_call() {
            let _ = std::fs::remove_file(fx.at("bin/orca.env"));
            assert_eq!(call(&orca), Err(OrcaError::Refused(None)));
            let seen = fx.read("bin/orca.env");
            assert!(
                !seen.lines().any(|line| line.starts_with("ORCA_")),
                "{seen}"
            );
            let path = format!("PATH={}:/usr/bin:/bin", fx.text("bin"));
            for kept in ["MY_ORCA_NOTE=kept", &path] {
                assert!(seen.lines().any(|line| line == kept), "{kept} in {seen}");
            }
            let folder = std::fs::canonicalize(fx.at("folder")).unwrap();
            assert_eq!(fx.read("bin/orca.pwd").trim_end(), folder.to_str().unwrap());
        }
    });
}

#[test]
fn a_program_outside_the_test_is_refused_before_it_starts() {
    let name = "a_program_outside_the_test_is_refused_before_it_starts";
    isolated(name, &[], || {
        let outside = Fixture::answering(status());
        let fx = Fixture::new(ANSWER);
        std::os::unix::fs::symlink(outside.at("bin/orca"), fx.at("folder/orca")).unwrap();
        let theirs = outside.text("bin/orca");
        let ours = || OrcaCli {
            path: Some("/nonexistent".into()),
            ..fx.orca()
        };
        let climbing = fx.text("missing/../../orca");
        let refused = [
            OrcaCli {
                configured: Some(theirs.clone()),
                ..ours()
            },
            OrcaCli {
                configured: Some(fx.text("folder/orca")),
                ..ours()
            },
            OrcaCli {
                configured: Some(climbing),
                ..ours()
            },
            OrcaCli {
                path: Some(outside.text("bin").into()),
                ..ours()
            },
            OrcaCli {
                path: Some(fx.text("folder").into()),
                ..ours()
            },
            OrcaCli {
                app: theirs,
                ..ours()
            },
            OrcaCli {
                app: APP_PATH.to_string(),
                ..ours()
            },
        ];
        for orca in refused {
            let found = orca.program().unwrap();
            let checked = std::panic::catch_unwind(|| assert_inside(fx.home.path(), &orca));
            assert!(checked.is_err(), "{}", found.display());
        }
        assert!(!outside.at("bin/orca.args").exists());
        fx.only_inside(ours());
    });
}
