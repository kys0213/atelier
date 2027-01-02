use assert_cmd::Command;
use atelier::session::commands::ensure_env::{EnsureEnvCommand, EnsureEnvOutcome};
use atelier::session::core::settings_env::{ensure_env_key, EnvEdit, FsSettingsFile, SettingsFile};
use serde_json::Value;
use std::cell::RefCell;

const KEY: &str = "CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS";

fn parse(content: &str) -> Value {
    serde_json::from_str(content).expect("valid JSON")
}

fn added(edit: EnvEdit) -> String {
    match edit {
        EnvEdit::Add(content) => content,
        other => panic!("expected Add, got {other:?}"),
    }
}

#[test]
fn missing_file_becomes_env_only_settings() {
    let content = added(ensure_env_key(None, KEY, "1"));
    assert_eq!(parse(&content), serde_json::json!({ "env": { KEY: "1" } }));
    assert!(content.ends_with('\n'));
}

#[test]
fn other_top_level_keys_survive_in_their_order() {
    let existing = r#"{
  "model": "opus",
  "hooks": { "Stop": [] },
  "permissions": { "allow": ["Bash(ls)"] }
}
"#;
    let content = added(ensure_env_key(Some(existing), KEY, "1"));
    let v = parse(&content);
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["model", "hooks", "permissions", "env"]);
    assert_eq!(v["permissions"]["allow"][0], "Bash(ls)");
    assert_eq!(v["env"][KEY], "1");
}

#[test]
fn existing_env_vars_are_kept() {
    let existing = r#"{ "env": { "FOO": "bar" } }"#;
    let v = parse(&added(ensure_env_key(Some(existing), KEY, "1")));
    assert_eq!(v["env"]["FOO"], "bar");
    assert_eq!(v["env"][KEY], "1");
}

#[test]
fn a_value_the_user_set_is_never_overwritten() {
    for value in [r#""0""#, r#""1""#, r#""""#, "1", "false"] {
        let existing = format!(r#"{{ "env": {{ "{KEY}": {value} }} }}"#);
        match ensure_env_key(Some(&existing), KEY, "1") {
            EnvEdit::Present(v) => assert_eq!(v, parse(value)),
            other => panic!("value {value}: expected Present, got {other:?}"),
        }
    }
}

#[test]
fn unparseable_settings_are_left_alone() {
    for existing in [
        "{ not json",
        "[]",
        r#""text""#,
        r#"{ "env": [] }"#,
        r#"{ "env": "x" }"#,
    ] {
        assert!(
            matches!(
                ensure_env_key(Some(existing), KEY, "1"),
                EnvEdit::Unusable(_)
            ),
            "{existing} should be Unusable"
        );
    }
}

#[test]
fn settings_that_would_lose_a_value_are_left_alone() {
    for existing in [
        r#"{ "env": { "FOO": "1" }, "env": { "BAR": "2" } }"#,
        r#"{ "env": { "FOO": "1", "FOO": "2" } }"#,
        r#"{ "model": "opus", "model": "haiku" }"#,
        r#"{ "hooks": { "Stop": [{ "matcher": "a", "matcher": "b" }] } }"#,
    ] {
        assert!(
            matches!(
                ensure_env_key(Some(existing), KEY, "1"),
                EnvEdit::Unusable(_)
            ),
            "{existing} should be Unusable"
        );
    }
}

#[test]
fn a_set_value_needs_no_rewrite_of_repeated_keys() {
    let existing = format!(r#"{{ "model": "a", "model": "b", "env": {{ "{KEY}": "0" }} }}"#);
    assert_eq!(
        ensure_env_key(Some(&existing), KEY, "1"),
        EnvEdit::Present(parse(r#""0""#))
    );
}

#[test]
fn empty_file_is_treated_as_missing() {
    let v = parse(&added(ensure_env_key(Some("  \n"), KEY, "1")));
    assert_eq!(v, serde_json::json!({ "env": { KEY: "1" } }));
}

#[derive(Default)]
struct MemFile {
    content: RefCell<Option<String>>,
    writes: RefCell<usize>,
    fail_write: bool,
}

impl SettingsFile for MemFile {
    fn read(&self) -> Result<Option<String>, String> {
        Ok(self.content.borrow().clone())
    }
    fn replace(&self, content: &str) -> Result<Option<String>, String> {
        if self.fail_write {
            return Err("read-only".to_string());
        }
        *self.writes.borrow_mut() += 1;
        let backup = self
            .content
            .borrow()
            .as_ref()
            .map(|_| "mem.bak".to_string());
        *self.content.borrow_mut() = Some(content.to_string());
        Ok(backup)
    }
}

#[test]
fn second_run_is_a_no_op() {
    let file = MemFile::default();
    assert_eq!(
        EnsureEnvCommand::new(&file).run(KEY, "1"),
        EnsureEnvOutcome::Added { backup: None }
    );
    assert_eq!(
        EnsureEnvCommand::new(&file).run(KEY, "1"),
        EnsureEnvOutcome::AlreadySet
    );
    assert_eq!(*file.writes.borrow(), 1);
}

#[test]
fn backup_is_reported_when_a_file_existed() {
    let file = MemFile {
        content: RefCell::new(Some("{}".to_string())),
        ..Default::default()
    };
    assert_eq!(
        EnsureEnvCommand::new(&file).run(KEY, "1"),
        EnsureEnvOutcome::Added {
            backup: Some("mem.bak".to_string())
        }
    );
}

#[test]
fn unusable_or_unwritable_settings_are_skipped_with_a_reason() {
    let broken = MemFile {
        content: RefCell::new(Some("{".to_string())),
        ..Default::default()
    };
    assert!(matches!(
        EnsureEnvCommand::new(&broken).run(KEY, "1"),
        EnsureEnvOutcome::Skipped(_)
    ));
    assert_eq!(*broken.writes.borrow(), 0);

    let read_only = MemFile {
        fail_write: true,
        ..Default::default()
    };
    assert!(matches!(
        EnsureEnvCommand::new(&read_only).run(KEY, "1"),
        EnsureEnvOutcome::Skipped(_)
    ));
}

fn names(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    v.sort();
    v
}

#[test]
fn fs_creates_missing_parent_and_leaves_no_temp_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let dir = tmp.path().join(".claude");
    let file = FsSettingsFile::new(dir.join("settings.json"));

    assert_eq!(file.read().unwrap(), None);
    assert_eq!(file.replace("{}\n").unwrap(), None);
    assert_eq!(names(&dir), ["settings.json"]);
}

#[test]
fn fs_backs_up_the_previous_file_before_replacing() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("settings.json");
    std::fs::write(&path, "{\"model\":\"opus\"}\n").unwrap();
    let file = FsSettingsFile::new(path.clone());

    let backup = file.replace("{}\n").unwrap().expect("backup path");
    assert_eq!(
        std::fs::read_to_string(&backup).unwrap(),
        "{\"model\":\"opus\"}\n"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}\n");
    assert_eq!(names(tmp.path()).len(), 2, "settings + one backup only");
}

#[cfg(unix)]
#[test]
fn fs_writes_through_a_symlinked_settings_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let dotfiles = tmp.path().join("dotfiles");
    std::fs::create_dir(&dotfiles).unwrap();
    let real = dotfiles.join("settings.json");
    std::fs::write(&real, "{}\n").unwrap();
    let claude = tmp.path().join(".claude");
    std::fs::create_dir(&claude).unwrap();
    let link = claude.join("settings.json");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    FsSettingsFile::new(link.clone())
        .replace("{\"env\":{}}\n")
        .unwrap();

    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(std::fs::read_to_string(&real).unwrap(), "{\"env\":{}}\n");
    assert_eq!(names(&claude), ["settings.json"]);
}

#[cfg(unix)]
#[test]
fn fs_keeps_the_file_mode() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("settings.json");
    std::fs::write(&path, "{}\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

    FsSettingsFile::new(path.clone()).replace("{}\n").unwrap();

    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[cfg(unix)]
#[test]
fn fs_makes_a_new_backup_each_time_it_replaces() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("settings.json");
    let contents = ["0", "1", "2", "3"];
    std::fs::write(&path, contents[0]).unwrap();
    let file = FsSettingsFile::new(path);

    let made = contents[1..]
        .iter()
        .map(|content| file.replace(content).unwrap().unwrap());
    let backups: Vec<String> = made.collect();

    let kept = backups
        .iter()
        .map(|path| std::fs::read_to_string(path).unwrap());
    assert_eq!(kept.collect::<Vec<_>>(), contents[..3], "{backups:?}");
    assert_eq!(names(tmp.path()).len(), 4);
}

#[cfg(unix)]
#[test]
fn fs_leaves_what_already_has_the_name_of_a_backup() {
    let tmp = tempfile::TempDir::new().unwrap();
    let real = tmp.path().canonicalize().unwrap();
    let path = real.join("settings.json");
    std::fs::write(&path, "old").unwrap();
    let missing = real.join("missing");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    for stamp in now..now + 30 {
        let taken = real.join(format!("settings.json.bak-{stamp}"));
        std::os::unix::fs::symlink(&missing, taken).unwrap();
    }

    let backup = FsSettingsFile::new(path).replace("new").unwrap().unwrap();

    assert!(!missing.exists());
    assert!(backup.ends_with("-2"), "{backup}");
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), "old");
}

#[cfg(unix)]
#[test]
fn fs_makes_a_backup_as_private_as_the_settings() {
    use std::os::unix::fs::PermissionsExt;
    for mode in [0o600, 0o400, 0o640, 0o644] {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("settings.json");
        std::fs::write(&path, "{}").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();

        let backup = FsSettingsFile::new(path).replace("{ }").unwrap().unwrap();

        let made = std::fs::metadata(backup).unwrap().permissions().mode();
        assert_eq!(made & 0o7777, mode);
    }
}

#[test]
fn fs_does_not_read_or_replace_settings_that_are_not_utf_8() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("settings.json");
    std::fs::write(&path, b"\xff").unwrap();
    let file = FsSettingsFile::new(path.clone());

    assert!(file.read().is_err());
    assert!(file.replace("{}").is_err());

    assert_eq!(std::fs::read(&path).unwrap(), b"\xff");
    assert_eq!(names(tmp.path()), ["settings.json"]);
}

fn atelier() -> Command {
    Command::cargo_bin("atelier").expect("locate `atelier` cargo binary")
}

#[test]
fn cli_adds_once_then_stays_silent() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("settings.json");
    let path_arg = path.to_str().unwrap();
    let args = [
        "session",
        "ensure-env",
        "--settings",
        path_arg,
        "--key",
        KEY,
        "--value",
        "1",
    ];

    let first = atelier().args(args).write_stdin("{}").assert().success();
    let out = String::from_utf8(first.get_output().stdout.clone()).unwrap();
    assert!(out.contains(KEY), "announces the added key: {out}");
    assert_eq!(
        parse(&std::fs::read_to_string(&path).unwrap())["env"][KEY],
        "1"
    );

    atelier()
        .args(args)
        .write_stdin("{}")
        .assert()
        .success()
        .stdout("");
}

#[test]
fn cli_reports_but_does_not_touch_broken_settings() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("settings.json");
    for content in ["{ broken", r#"{ "model": "opus", "model": "haiku" }"#] {
        std::fs::write(&path, content).unwrap();

        let assert = atelier()
            .args([
                "session",
                "ensure-env",
                "--settings",
                path.to_str().unwrap(),
            ])
            .args(["--key", KEY, "--value", "1"])
            .write_stdin("{}")
            .assert()
            .success();
        let out = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
        assert!(out.contains("was left unchanged"), "explains it: {out}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
        assert_eq!(names(tmp.path()), ["settings.json"]);
    }
}

#[test]
fn cli_without_required_args_still_exits_zero() {
    atelier()
        .args(["session", "ensure-env", "--key", KEY])
        .write_stdin("{}")
        .assert()
        .success();
}

#[cfg(unix)]
fn ensure_env_process(path: &std::path::Path, home: &std::path::Path) -> std::process::Child {
    std::process::Command::new(env!("CARGO_BIN_EXE_atelier"))
        .args(["session", "ensure-env", "--settings"])
        .arg(path)
        .args(["--key", KEY, "--value", "1"])
        .env_clear()
        .env("HOME", home)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("spawn atelier")
}

#[cfg(unix)]
#[test]
fn a_run_cut_by_sigterm_leaves_whole_settings_and_the_next_run_adds_the_key() {
    use std::os::unix::process::ExitStatusExt;
    use std::time::{Duration, Instant};

    const RUNS: u32 = 30;

    let padding: serde_json::Map<String, Value> = (0..20_000)
        .map(|i| (format!("key-{i}"), Value::String("x".repeat(100))))
        .collect();
    let large = serde_json::json!({ "model": "opus", "padding": padding }).to_string();

    for before in [Some(large.as_str()), None] {
        let after = added(ensure_env_key(before, KEY, "1"));
        let (mut cut, mut finished) = (0, 0);
        let mut step = Duration::ZERO;
        // The first launch of a new binary is slow on macOS and would stretch the delays.
        let warm = tempfile::TempDir::new().unwrap();
        ensure_env_process(&warm.path().join("settings.json"), warm.path())
            .wait()
            .unwrap();

        for run in 0..=RUNS {
            let tmp = tempfile::TempDir::new().unwrap();
            let path = tmp.path().join("settings.json");
            if let Some(before) = before {
                std::fs::write(&path, before).unwrap();
            }

            let started = Instant::now();
            let mut child = ensure_env_process(&path, tmp.path());
            if run > 0 {
                std::thread::sleep(step * (run - 1));
                let pid = libc::pid_t::try_from(child.id()).unwrap();
                assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
            }
            let status = child.wait().unwrap();
            if run == 0 {
                step = (started.elapsed() / 20).max(Duration::from_millis(1));
            } else if status.signal() == Some(libc::SIGTERM) {
                cut += 1;
            } else {
                assert!(status.success(), "run {run}: {status}");
                finished += 1;
            }

            let left = std::fs::read_to_string(&path).ok();
            assert!(
                left.as_deref() == before || left.as_deref() == Some(after.as_str()),
                "run {run}: settings are neither the old nor the new content ({:?} bytes)",
                left.map(|content| content.len())
            );

            assert!(ensure_env_process(&path, tmp.path())
                .wait()
                .unwrap()
                .success());
            let next = std::fs::read_to_string(&path).unwrap();
            assert!(next == after, "run {run}: the next run did not add the key");
        }

        println!(
            "settings {}: step {step:?}, cut {cut}, finished {finished}",
            if before.is_some() {
                "present"
            } else {
                "missing"
            }
        );
    }
}
