//! The hook command over an in-memory settings file.

mod git_mocks;

use atelier::git::commands::hook::create_hook_command;
use atelier::git::types::{
    CmdResult, HookListInput, HookRegisterInput, HookUnregisterInput, OnFailure,
};
use git_mocks::MockFs;
use serde_json::Value;

const PROJECT_DIR: &str = "/tmp/test-project";
fn settings_path() -> String {
    format!("{PROJECT_DIR}/.claude/settings.json")
}

fn reg(hook_type: &str, matcher: &str, command: &str) -> HookRegisterInput {
    HookRegisterInput {
        hook_type: hook_type.to_string(),
        matcher: matcher.to_string(),
        command: command.to_string(),
        timeout: None,
        on_failure: None,
        project_dir: Some(PROJECT_DIR.to_string()),
    }
}

fn settings(fs: &MockFs) -> Value {
    serde_json::from_str(&fs.get(&settings_path()).unwrap()).unwrap()
}

// ---- register ----

#[test]
fn register_creates_settings_when_missing() {
    let fs = MockFs::new();
    let hook = create_hook_command(&fs);
    let r = hook.register(&reg("Stop", "*", "bash hook.sh")).unwrap();
    assert!(r.is_ok());
    assert!(fs.get(&settings_path()).is_some());
}

#[test]
fn register_adds_to_empty_hooks() {
    let fs = MockFs::new();
    fs.set(&settings_path(), r#"{"hooks":{}}"#);
    let hook = create_hook_command(&fs);
    hook.register(&reg("Stop", "*", "bash hook.sh")).unwrap();
    assert_eq!(settings(&fs)["hooks"]["Stop"].as_array().unwrap().len(), 1);
}

#[test]
fn register_same_command_updates() {
    let fs = MockFs::new();
    fs.set(
        &settings_path(),
        r#"{"hooks":{"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"bash hook.sh"}]}]}}"#,
    );
    let hook = create_hook_command(&fs);
    let r = hook
        .register(&reg("Stop", "Write|Edit", "bash hook.sh"))
        .unwrap();
    match r {
        CmdResult::Ok(d) => assert_eq!(d.action, "updated"),
        _ => panic!(),
    }
    let s = settings(&fs);
    assert_eq!(s["hooks"]["Stop"].as_array().unwrap().len(), 1);
    assert_eq!(s["hooks"]["Stop"][0]["matcher"], "Write|Edit");
}

#[test]
fn register_same_matcher_different_command_appends_to_group() {
    let fs = MockFs::new();
    fs.set(
        &settings_path(),
        r#"{"hooks":{"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"bash old.sh"}]}]}}"#,
    );
    let hook = create_hook_command(&fs);
    let r = hook.register(&reg("Stop", "*", "bash new.sh")).unwrap();
    match r {
        CmdResult::Ok(d) => assert_eq!(d.action, "created"),
        _ => panic!(),
    }
    let s = settings(&fs);
    assert_eq!(s["hooks"]["Stop"].as_array().unwrap().len(), 1);
    let group = s["hooks"]["Stop"][0]["hooks"].as_array().unwrap();
    assert_eq!(group.len(), 2);
    assert_eq!(group[0]["command"], "bash old.sh");
    assert_eq!(group[1]["command"], "bash new.sh");
}

#[test]
fn register_same_matcher_multiple_commands_coexist() {
    let fs = MockFs::new();
    let hook = create_hook_command(&fs);
    hook.register(&reg("PreToolUse", "Bash", "atelier git guard commit"))
        .unwrap();
    hook.register(&reg("PreToolUse", "Bash", "guard-pr-base.sh"))
        .unwrap();
    hook.register(&reg("PreToolUse", "Bash", "protect-stagnation.sh"))
        .unwrap();
    let s = settings(&fs);
    assert_eq!(s["hooks"]["PreToolUse"].as_array().unwrap().len(), 1);
    let group = s["hooks"]["PreToolUse"][0]["hooks"].as_array().unwrap();
    let commands: Vec<&str> = group
        .iter()
        .map(|h| h["command"].as_str().unwrap())
        .collect();
    assert_eq!(
        commands,
        vec![
            "atelier git guard commit",
            "guard-pr-base.sh",
            "protect-stagnation.sh"
        ]
    );
}

#[test]
fn register_is_idempotent_for_same_matcher_and_command() {
    let fs = MockFs::new();
    let hook = create_hook_command(&fs);
    hook.register(&reg("PreToolUse", "Bash", "atelier git guard commit"))
        .unwrap();
    let r = hook
        .register(&reg("PreToolUse", "Bash", "atelier git guard commit"))
        .unwrap();
    match r {
        CmdResult::Ok(d) => assert_eq!(d.action, "updated"),
        _ => panic!(),
    }
    let s = settings(&fs);
    assert_eq!(s["hooks"]["PreToolUse"].as_array().unwrap().len(), 1);
    assert_eq!(
        s["hooks"]["PreToolUse"][0]["hooks"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn register_different_matcher_and_command_creates() {
    let fs = MockFs::new();
    fs.set(
        &settings_path(),
        r#"{"hooks":{"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"bash old.sh"}]}]}}"#,
    );
    let hook = create_hook_command(&fs);
    let r = hook
        .register(&reg("Stop", "Write|Edit", "bash new.sh"))
        .unwrap();
    match r {
        CmdResult::Ok(d) => assert_eq!(d.action, "created"),
        _ => panic!(),
    }
    assert_eq!(settings(&fs)["hooks"]["Stop"].as_array().unwrap().len(), 2);
}

#[test]
fn register_timeout_included() {
    let fs = MockFs::new();
    let hook = create_hook_command(&fs);
    let mut input = reg("Stop", "*", "bash hook.sh");
    input.timeout = Some(10);
    hook.register(&input).unwrap();
    assert_eq!(settings(&fs)["hooks"]["Stop"][0]["hooks"][0]["timeout"], 10);
}

#[test]
fn register_no_timeout_omitted() {
    let fs = MockFs::new();
    let hook = create_hook_command(&fs);
    hook.register(&reg("Stop", "*", "bash hook.sh")).unwrap();
    assert!(settings(&fs)["hooks"]["Stop"][0]["hooks"][0]["timeout"].is_null());
}

// ---- unregister ----

#[test]
fn unregister_existing_succeeds() {
    let fs = MockFs::new();
    fs.set(
        &settings_path(),
        r#"{"hooks":{"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"bash hook.sh"}]}]}}"#,
    );
    let hook = create_hook_command(&fs);
    let r = hook
        .unregister(&HookUnregisterInput {
            hook_type: "Stop".to_string(),
            command: "bash hook.sh".to_string(),
            project_dir: Some(PROJECT_DIR.to_string()),
        })
        .unwrap();
    assert!(r.is_ok());
}

#[test]
fn unregister_missing_hook_fails() {
    let fs = MockFs::new();
    fs.set(
        &settings_path(),
        r#"{"hooks":{"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"bash other.sh"}]}]}}"#,
    );
    let hook = create_hook_command(&fs);
    let r = hook
        .unregister(&HookUnregisterInput {
            hook_type: "Stop".to_string(),
            command: "bash hook.sh".to_string(),
            project_dir: Some(PROJECT_DIR.to_string()),
        })
        .unwrap();
    match r {
        CmdResult::Err(e) => assert!(e.contains("not found")),
        _ => panic!("expected err"),
    }
}

#[test]
fn unregister_keeps_sibling_hooks_in_matcher_group() {
    let fs = MockFs::new();
    fs.set(
        &settings_path(),
        r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"atelier git guard commit"},{"type":"command","command":"guard-pr-base.sh"}]}]}}"#,
    );
    let hook = create_hook_command(&fs);
    let r = hook
        .unregister(&HookUnregisterInput {
            hook_type: "PreToolUse".to_string(),
            command: "guard-pr-base.sh".to_string(),
            project_dir: Some(PROJECT_DIR.to_string()),
        })
        .unwrap();
    assert!(r.is_ok());
    let s = settings(&fs);
    let group = s["hooks"]["PreToolUse"][0]["hooks"].as_array().unwrap();
    assert_eq!(group.len(), 1);
    assert_eq!(group[0]["command"], "atelier git guard commit");
}

#[test]
fn unregister_empties_drop_hooks_key() {
    let fs = MockFs::new();
    fs.set(
        &settings_path(),
        r#"{"hooks":{"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"bash hook.sh"}]}]}}"#,
    );
    let hook = create_hook_command(&fs);
    hook.unregister(&HookUnregisterInput {
        hook_type: "Stop".to_string(),
        command: "bash hook.sh".to_string(),
        project_dir: Some(PROJECT_DIR.to_string()),
    })
    .unwrap();
    assert!(settings(&fs).get("hooks").is_none());
}

#[test]
fn unregister_no_settings_fails() {
    let fs = MockFs::new();
    let hook = create_hook_command(&fs);
    let r = hook
        .unregister(&HookUnregisterInput {
            hook_type: "Stop".to_string(),
            command: "bash hook.sh".to_string(),
            project_dir: Some(PROJECT_DIR.to_string()),
        })
        .unwrap();
    assert!(!r.is_ok());
}

// ---- list ----

#[test]
fn list_specific_type() {
    let fs = MockFs::new();
    fs.set(
        &settings_path(),
        r#"{"hooks":{"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"bash stop.sh"}]}],"PreToolUse":[{"matcher":"Write","hooks":[{"type":"command","command":"bash pre.sh"}]}]}}"#,
    );
    let hook = create_hook_command(&fs);
    let r = hook
        .list(&HookListInput {
            hook_type: Some("Stop".to_string()),
            project_dir: Some(PROJECT_DIR.to_string()),
        })
        .unwrap();
    match r {
        CmdResult::Ok(v) => {
            let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
            assert_eq!(keys, vec!["Stop"]);
            assert_eq!(v["Stop"].as_array().unwrap().len(), 1);
        }
        _ => panic!(),
    }
}

#[test]
fn list_all() {
    let fs = MockFs::new();
    fs.set(
        &settings_path(),
        r#"{"hooks":{"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"bash stop.sh"}]}],"PreToolUse":[{"matcher":"Write","hooks":[{"type":"command","command":"bash pre.sh"}]}]}}"#,
    );
    let hook = create_hook_command(&fs);
    let r = hook
        .list(&HookListInput {
            hook_type: None,
            project_dir: Some(PROJECT_DIR.to_string()),
        })
        .unwrap();
    match r {
        CmdResult::Ok(v) => assert_eq!(v.as_object().unwrap().len(), 2),
        _ => panic!(),
    }
}

#[test]
fn list_empty() {
    let fs = MockFs::new();
    let hook = create_hook_command(&fs);
    let r = hook
        .list(&HookListInput {
            hook_type: None,
            project_dir: Some(PROJECT_DIR.to_string()),
        })
        .unwrap();
    match r {
        CmdResult::Ok(v) => assert_eq!(v.as_object().unwrap().len(), 0),
        _ => panic!(),
    }
}

// ---- integrity ----

#[test]
fn preserves_other_fields() {
    let fs = MockFs::new();
    fs.set(
        &settings_path(),
        r#"{"customField":"preserved","hooks":{}}"#,
    );
    let hook = create_hook_command(&fs);
    hook.register(&reg("Stop", "*", "bash hook.sh")).unwrap();
    assert_eq!(settings(&fs)["customField"], "preserved");
}

#[test]
fn json_format_indent_and_newline() {
    let fs = MockFs::new();
    let hook = create_hook_command(&fs);
    hook.register(&reg("Stop", "*", "bash hook.sh")).unwrap();
    let raw = fs.get(&settings_path()).unwrap();
    assert!(raw.contains("  "));
    assert!(raw.ends_with('\n'));
}

#[test]
fn broken_json_errors_without_overwrite() {
    let fs = MockFs::new();
    fs.set(&settings_path(), "{broken json");
    let hook = create_hook_command(&fs);
    let result = hook.register(&reg("Stop", "*", "bash hook.sh"));
    assert!(result.is_err());
    assert_eq!(fs.get(&settings_path()).unwrap(), "{broken json");
}

#[test]
fn a_hooks_value_that_is_not_an_object_is_kept() {
    let fs = MockFs::new();
    fs.set(&settings_path(), r#"{"hooks":["mine"]}"#);
    let hook = create_hook_command(&fs);
    assert!(hook.register(&reg("Stop", "*", "bash hook.sh")).is_err());
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn removing_a_hook_type_keeps_the_order_of_the_others() {
    let fs = MockFs::new();
    let group = |command: &str| serde_json::json!([{ "matcher": "*", "hooks": [{ "type": "command", "command": command }] }]);
    let before = serde_json::json!({
        "model": "opus",
        "hooks": { "Stop": group("a"), "PreToolUse": group("b"), "SessionStart": group("c") },
        "zeta": 1,
        "env": {},
    });
    fs.set(&settings_path(), &before.to_string());
    create_hook_command(&fs)
        .unregister(&HookUnregisterInput {
            hook_type: "Stop".to_string(),
            command: "a".to_string(),
            project_dir: Some(PROJECT_DIR.to_string()),
        })
        .unwrap();
    let after = settings(&fs);
    let keys =
        |value: &Value| -> Vec<String> { value.as_object().unwrap().keys().cloned().collect() };
    assert_eq!(keys(&after), ["model", "hooks", "zeta", "env"]);
    assert_eq!(keys(&after["hooks"]), ["PreToolUse", "SessionStart"]);
}

// ---- onFailure ----

#[test]
fn on_failure_is_written_only_when_given() {
    for (on_failure, expected) in [
        (
            None,
            r#"{"type":"command","command":"bash hook.sh","timeout":5}"#,
        ),
        (
            Some(OnFailure::Block),
            r#"{"type":"command","command":"bash hook.sh","timeout":5,"onFailure":"block"}"#,
        ),
        (
            Some(OnFailure::Continue),
            r#"{"type":"command","command":"bash hook.sh","timeout":5,"onFailure":"continue"}"#,
        ),
    ] {
        let fs = MockFs::new();
        let input = HookRegisterInput {
            timeout: Some(5),
            on_failure,
            ..reg("PreToolUse", "Bash", "bash hook.sh")
        };
        create_hook_command(&fs).register(&input).unwrap();
        let hook = &settings(&fs)["hooks"]["PreToolUse"][0]["hooks"][0];
        assert_eq!(hook.to_string(), expected);
    }
}

#[test]
fn a_repeated_key_is_refused_before_the_file_is_written() {
    let content = r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"a"}]}]},"hooks":{"Stop":[{"hooks":[{"type":"command","command":"b"}]}]}}"#;
    let fs = MockFs::new();
    fs.set(&settings_path(), content);
    let hook = create_hook_command(&fs);
    let removal = HookUnregisterInput {
        hook_type: "Stop".to_string(),
        command: "b".to_string(),
        project_dir: Some(PROJECT_DIR.to_string()),
    };
    for error in [
        hook.register(&reg("Stop", "", "c")).unwrap_err(),
        hook.unregister(&removal).unwrap_err(),
    ] {
        for part in [
            settings_path().as_str(),
            "\"hooks\"",
            "객체와 목록이면 합치고, 아니면 하나만 남기세요",
        ] {
            assert!(error.contains(part), "no {part:?} in {error}");
        }
    }
    assert_eq!(fs.get(&settings_path()).as_deref(), Some(content));
}
