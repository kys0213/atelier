use atelier::shared::store::{AtelierHome, Document, StoreError, Unusable};
use serde_json::{json, Map, Value};
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tempfile::TempDir;

const SHORT: Duration = Duration::from_millis(60);

struct Fixture {
    home: TempDir,
}

impl Fixture {
    fn new() -> Self {
        Fixture {
            home: TempDir::new().unwrap(),
        }
    }

    fn with_file(content: &str) -> Self {
        let fx = Self::new();
        fs::create_dir(fx.folder()).unwrap();
        fs::write(fx.path(), content).unwrap();
        fx
    }

    fn folder(&self) -> PathBuf {
        self.home.path().join(".atelier")
    }

    fn path(&self) -> PathBuf {
        self.folder().join("config.json")
    }

    fn linked_to(target: &Path) -> Self {
        let fx = Self::new();
        fs::create_dir(fx.folder()).unwrap();
        symlink(target, fx.path()).unwrap();
        fx
    }

    fn document(&self) -> Document {
        document_in(self.home.path())
    }

    fn put(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let insert = |document: &mut Map<String, Value>| {
            document.insert(key.into(), value.into());
            Ok(())
        };
        self.document().update(SHORT, insert).map(|_| ())
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&fs::read(self.path()).unwrap()).unwrap()
    }
}

fn document_in(home: &Path) -> Document {
    AtelierHome::new(Some(home.into()))
        .unwrap()
        .document("config.json", 1)
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn chmod(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn home_must_be_an_absolute_path() {
    for home in [None, Some(""), Some("relative/home")] {
        let result = AtelierHome::new(home.map(OsString::from));
        assert!(matches!(result, Err(StoreError::Home)), "{home:?}");
    }
}

#[test]
fn first_write_creates_a_private_folder_and_file() {
    let fx = Fixture::new();
    assert_eq!(fx.document().read().unwrap(), None);

    fx.put("account", "octocat").unwrap();

    assert_eq!(fx.json(), json!({"schema": 1, "account": "octocat"}));
    assert_eq!(mode(&fx.folder()), 0o700);
    for entry in fs::read_dir(fx.folder()).unwrap() {
        assert_eq!(mode(&entry.unwrap().path()), 0o600);
    }
}

#[test]
fn write_narrows_a_wide_folder_and_file() {
    let fx = Fixture::with_file(r#"{"schema":1}"#);
    chmod(&fx.folder(), 0o775);
    chmod(&fx.path(), 0o664);

    fx.put("account", "octocat").unwrap();

    assert_eq!((mode(&fx.folder()), mode(&fx.path())), (0o700, 0o600));
}

#[test]
fn an_update_that_changes_nothing_does_not_create_the_file() {
    let fx = Fixture::new();
    fx.document()
        .update(SHORT, |_| Ok::<_, StoreError>(()))
        .unwrap();
    assert!(!fx.path().exists());
}

#[test]
fn a_rejected_change_leaves_the_file_alone() {
    let original = r#"{"schema":1,"account":"octocat"}"#;
    let fx = Fixture::with_file(original);

    let result = fx
        .document()
        .update(SHORT, |document: &mut Map<String, Value>| {
            document.clear();
            Err::<(), _>(StoreError::Home)
        });

    assert!(result.is_err());
    assert_eq!(fs::read_to_string(fx.path()).unwrap(), original);
}

#[test]
fn unusable_files_are_told_apart_and_never_written() {
    type Expected = fn(&Unusable) -> bool;
    let cases: [(&str, Expected); 7] = [
        ("", |r| matches!(r, Unusable::Empty)),
        ("{\"schema\":1", |r| matches!(r, Unusable::Corrupt(_))),
        ("[]", |r| matches!(r, Unusable::Corrupt(_))),
        ("{}", |r| matches!(r, Unusable::NoSchema)),
        ("{\"schema\":\"1\"}", |r| matches!(r, Unusable::NoSchema)),
        ("{\"schema\":0}", |r| matches!(r, Unusable::NoSchema)),
        ("{\"schema\":2}", |r| {
            matches!(r, Unusable::NewerSchema { found: 2 })
        }),
    ];
    for (content, expected) in cases {
        let fx = Fixture::with_file(content);
        for result in [
            fx.document().read().map(|_| ()),
            fx.put("account", "octocat"),
        ] {
            match result {
                Err(StoreError::Unusable { reason, .. }) => {
                    assert!(expected(&reason), "{content:?} → {reason:?}")
                }
                other => panic!("{content:?} → {other:?}"),
            }
        }
        assert_eq!(fs::read_to_string(fx.path()).unwrap(), content);
    }
}

#[test]
fn a_long_key_written_twice_is_cut_in_the_error() {
    let long = "x".repeat(5000);
    let fx = Fixture::with_file(&format!(r#"{{"schema":1,"{long}":1,"{long}":2}}"#));
    let shown = fx.document().read().unwrap_err().to_string();
    assert!(shown.contains(&long[..100]), "{shown}");
    assert!(!shown.contains(&long[..101]), "{shown}");
}

#[test]
fn a_key_written_twice_in_one_object_is_refused_by_name() {
    for (content, key) in [
        (r#"{"schema":1,"a":"secret-1","a":"secret-2"}"#, "a"),
        (r#"{"schema":1,"schema":1}"#, "schema"),
        (r#"{"schema":1,"a":1,"b":2,"a":1}"#, "a"),
        (r#"{"schema":1,"o":{"in":{"a":null,"a":null}}}"#, "a"),
        (r#"{"schema":1,"l":[0,[{"b":1},{"a":[],"a":{}}]]}"#, "a"),
        (r#"{"schema":1,"a":true,"\u0061":false}"#, "a"),
        (r#"{"schema":1,"\ud55c":1.5,"한":-2}"#, "한"),
        (r#"{"schema":1,"":1,"":2}"#, ""),
        (r#"{"schema":1,"a\u202e\n":1,"a\u202e\n":2}"#, "a\u{202e}\n"),
    ] {
        let fx = Fixture::with_file(content);
        for result in [
            fx.document().read().map(|_| ()),
            fx.put("account", "octocat"),
        ] {
            let error = result.expect_err(content);
            let shown = error.to_string();
            assert!(
                matches!(
                    error,
                    StoreError::Unusable {
                        reason: Unusable::Corrupt(_),
                        ..
                    }
                ),
                "{content}: {shown}"
            );
            assert!(shown.contains(&format!("{key:?}")), "{content}: {shown}");
            assert!(!shown.contains("secret"), "{shown}");
        }
        assert_eq!(fs::read_to_string(fx.path()).unwrap(), content);
    }
}

#[test]
fn a_key_may_be_used_again_in_another_object() {
    let content = concat!(
        r#"{"zeta":123456789012345678901234567890,"schema":1,"beta":1.50,"#,
        r#""a":{"a":{"a":-0.0},"A":1e+999},"l":[{"a":1},{"a":1},"a","a"],"n":null,"t":true}"#
    );
    let fx = Fixture::with_file(content);
    let document = fx.document().read().unwrap().unwrap();
    assert_eq!(
        Value::Object(document),
        serde_json::from_str::<Value>(content).unwrap()
    );
    fx.put("account", "octocat").unwrap();
    let written: String = fs::read_to_string(fx.path())
        .unwrap()
        .split_whitespace()
        .collect();
    let expected = content.strip_suffix('}').unwrap();
    assert_eq!(written, format!(r#"{expected},"account":"octocat"}}"#));
}

#[test]
fn a_path_that_cannot_be_read_is_not_a_missing_file() {
    let directory = Fixture::new();
    fs::create_dir_all(directory.path()).unwrap();
    let dangling = Fixture::new();
    fs::create_dir(dangling.folder()).unwrap();
    symlink("gone.json", dangling.path()).unwrap();

    for fx in [directory, dangling] {
        assert!(matches!(
            fx.put("account", "octocat"),
            Err(StoreError::Unusable {
                reason: Unusable::Unreadable(_),
                ..
            })
        ));
    }
}

#[test]
fn a_symlinked_file_stays_a_link_and_its_target_is_updated() {
    let fx = Fixture::new();
    fs::create_dir(fx.folder()).unwrap();
    let target = fx.home.path().join("dotfiles.json");
    fs::write(&target, r#"{"schema":1}"#).unwrap();
    symlink(&target, fx.path()).unwrap();

    fx.put("account", "octocat").unwrap();

    assert!(fx.path().is_symlink());
    assert!(fs::read_to_string(&target).unwrap().contains("octocat"));
}

#[test]
fn a_held_lock_times_out_and_a_released_one_does_not_block() {
    let fx = Fixture::new();
    fx.document()
        .update(SHORT, |_| {
            assert!(matches!(
                fx.put("account", "octocat"),
                Err(StoreError::LockBusy { .. })
            ));
            Ok::<_, StoreError>(())
        })
        .unwrap();

    fx.put("account", "octocat").unwrap();
    assert_eq!(fx.json()["account"], "octocat");
}

const COUNTER_HOME: &str = "ATELIER_TEST_COUNTER_HOME";
const COUNTS: u64 = 12;

/// Body of the processes that `processes_sharing_a_file_lose_no_update` starts.
#[test]
fn count_in_the_given_home() {
    let Some(home) = std::env::var_os(COUNTER_HOME) else {
        return;
    };
    for _ in 0..COUNTS {
        document_in(Path::new(&home))
            .update(Duration::from_secs(20), |document| {
                let count = document.get("count").and_then(Value::as_u64).unwrap_or(0);
                document.insert("count".into(), (count + 1).into());
                Ok::<_, StoreError>(())
            })
            .unwrap();
    }
}

#[test]
fn processes_sharing_a_file_lose_no_update() {
    let shared = TempDir::new().unwrap();
    let target = shared.path().join("dotfiles.json");
    fs::write(&target, r#"{"schema":1}"#).unwrap();
    let homes = [Fixture::linked_to(&target), Fixture::linked_to(&target)];

    let mut children: Vec<_> = [&homes[0], &homes[1], &homes[0], &homes[1]]
        .map(|fx| {
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "count_in_the_given_home"])
                .env(COUNTER_HOME, fx.home.path())
                .spawn()
                .unwrap()
        })
        .into();
    let mut last = 0;
    while children
        .iter_mut()
        .any(|child| child.try_wait().unwrap().is_none())
    {
        let document = homes[0].document().read().unwrap().unwrap();
        let count = document.get("count").and_then(Value::as_u64).unwrap_or(0);
        assert!(count >= last, "{count} after {last}");
        last = count;
    }

    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    assert_eq!(homes[1].json()["count"], 4 * COUNTS);
}

#[test]
fn a_link_moved_while_waiting_is_followed_to_its_new_target() {
    let shared = TempDir::new().unwrap();
    let [old, new] = ["old.json", "new.json"].map(|name| shared.path().join(name));
    for target in [&old, &new] {
        fs::write(target, r#"{"schema":1}"#).unwrap();
    }
    let fx = Fixture::linked_to(&old);

    std::thread::scope(|scope| {
        let mut waiting = None;
        fx.document()
            .update(SHORT, |_| {
                waiting = Some(scope.spawn(|| {
                    fx.document().update(Duration::from_secs(20), |document| {
                        document.insert("account".into(), "octocat".into());
                        Ok::<_, StoreError>(())
                    })
                }));
                std::thread::sleep(SHORT);
                fs::remove_file(fx.path()).unwrap();
                symlink(&new, fx.path()).unwrap();
                Ok::<_, StoreError>(())
            })
            .unwrap();
        assert!(waiting.unwrap().join().unwrap().is_ok());
    });

    assert_eq!(fs::read_to_string(&old).unwrap(), r#"{"schema":1}"#);
    assert_eq!(fx.json()["account"], "octocat");
}

#[test]
fn a_target_folder_that_cannot_be_written_fails_without_a_change() {
    let shared = TempDir::new().unwrap();
    let target = shared.path().join("dotfiles.json");
    fs::write(&target, r#"{"schema":1}"#).unwrap();
    let fx = Fixture::linked_to(&target);

    chmod(shared.path(), 0o500);
    let result = fx.put("account", "octocat");
    chmod(shared.path(), 0o700);

    assert!(matches!(result, Err(StoreError::Io { .. })), "{result:?}");
    assert_eq!(fs::read_to_string(&target).unwrap(), r#"{"schema":1}"#);
}

#[test]
fn files_of_the_user_next_to_the_target_are_left_alone() {
    let shared = TempDir::new().unwrap();
    let target = shared.path().join("dotfiles.json");
    fs::write(&target, r#"{"schema":1}"#).unwrap();
    let mine = ["dotfiles.json.tmp", "dotfiles.json.lock", "dotfiles.lock"]
        .map(|name| shared.path().join(name));
    for path in &mine {
        fs::write(path, "mine").unwrap();
        chmod(path, 0o444);
    }

    Fixture::linked_to(&target)
        .put("account", "octocat")
        .unwrap();

    for path in &mine {
        assert_eq!(fs::read_to_string(path).unwrap(), "mine");
        assert_eq!(mode(path), 0o444);
    }
}

#[test]
fn a_file_in_place_of_the_folder_is_left_alone() {
    let fx = Fixture::new();
    fs::write(fx.folder(), "mine").unwrap();
    chmod(&fx.folder(), 0o644);

    assert!(matches!(
        fx.put("account", "octocat"),
        Err(StoreError::Io { .. })
    ));
    assert_eq!(mode(&fx.folder()), 0o644);
    assert_eq!(fs::read_to_string(fx.folder()).unwrap(), "mine");
}

#[test]
fn numbers_this_version_does_not_know_keep_their_value() {
    let numbers = "[123456789012345678901234567890, -98765432109876543210, \
                   0.12345678901234567890123, 1.50, 18446744073709551615]";
    let fx = Fixture::with_file(&format!(r#"{{"schema":1,"future":{{"n":{numbers}}}}}"#));

    fx.put("account", "octocat").unwrap();

    let written: String = fs::read_to_string(fx.path())
        .unwrap()
        .split_whitespace()
        .collect();
    let numbers = numbers.replace(' ', "");
    assert!(written.contains(&numbers), "{written}");
}

#[test]
fn a_saved_change_that_may_not_be_on_disk_is_a_success_that_says_so() {
    let shared = TempDir::new().unwrap();
    let target = shared.path().join("dotfiles.json");
    fs::write(&target, r#"{"schema":1}"#).unwrap();
    let fx = Fixture::linked_to(&target);
    let update = |value: &str| {
        fx.document().update(SHORT, |document| {
            document.insert("account".into(), value.into());
            Ok::<_, StoreError>(value.len())
        })
    };
    assert!(update("hubot").unwrap().unsynced.is_none());

    chmod(shared.path(), 0o300);
    let updated = update("octocat");
    chmod(shared.path(), 0o700);

    let updated = updated.unwrap();
    assert!(updated.unsynced.is_some());
    assert_eq!(updated.value, 7);
    assert_eq!(fx.json()["account"], "octocat");
}

/// Another program acts at the point between reading the file and writing it.
fn put_while(fx: &Fixture, act: impl FnOnce()) -> Result<(), StoreError> {
    let insert = |document: &mut Map<String, Value>| {
        document.insert("account".into(), "octocat".into());
        act();
        Ok(())
    };
    fx.document().update(SHORT, insert).map(|_| ())
}

fn assert_refused(fx: &Fixture, result: Result<(), StoreError>) {
    assert!(
        matches!(result, Err(StoreError::FileChanged { .. })),
        "{result:?}"
    );
    let names = fs::read_dir(fx.folder()).unwrap();
    let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    assert!(!names.into_iter().any(|name| name.ends_with(".tmp")));
}

#[test]
fn a_file_that_appears_while_a_new_one_is_written_is_kept() {
    let theirs = r#"{"schema":1,"repos":["example-org/app"]}"#;
    let fx = Fixture::new();
    let result = put_while(&fx, || fs::write(fx.path(), theirs).unwrap());
    assert_refused(&fx, result);
    assert_eq!(fs::read_to_string(fx.path()).unwrap(), theirs);

    let fx = Fixture::new();
    let result = put_while(&fx, || symlink("gone.json", fx.path()).unwrap());
    assert_refused(&fx, result);
    assert!(fx.path().is_symlink());
}

#[test]
fn a_file_changed_after_it_was_read_is_kept() {
    let theirs = r#"{"schema":1,"repos":["example-org/app"]}"#;
    let fx = Fixture::with_file(r#"{"schema":1}"#);
    let result = put_while(&fx, || fs::write(fx.path(), theirs).unwrap());
    assert_refused(&fx, result);
    assert_eq!(fs::read_to_string(fx.path()).unwrap(), theirs);

    let fx = Fixture::with_file(r#"{"schema":1}"#);
    let result = put_while(&fx, || fs::write(fx.path(), r#"{"schema": 1}"#).unwrap());
    assert_refused(&fx, result);

    let [ours, theirs] =
        ["hubot-1", "hubot-2"].map(|account| format!(r#"{{"schema":1,"account":"{account}"}}"#));
    assert_eq!(ours.len(), theirs.len());
    let fx = Fixture::with_file(&ours);
    let result = put_while(&fx, || fs::write(fx.path(), &theirs).unwrap());
    assert_refused(&fx, result);
    assert_eq!(fs::read_to_string(fx.path()).unwrap(), theirs);
}

const SAME: &str = r#"{"schema":1}"#;

fn relink(link: &Path, target: &Path) {
    fs::remove_file(link).unwrap();
    symlink(target, link).unwrap();
}

#[test]
fn a_link_that_leads_to_another_file_after_the_read_is_refused() {
    let shared = TempDir::new().unwrap();
    for theirs in [SAME, r#"{"schema":1,"repos":["example-org/app"]}"#] {
        let [old, new] = ["old.json", "new.json"].map(|name| shared.path().join(name));
        fs::write(&old, SAME).unwrap();
        fs::write(&new, theirs).unwrap();
        let fx = Fixture::linked_to(&old);

        let result = put_while(&fx, || relink(&fx.path(), &new));

        assert_refused(&fx, result);
        assert_eq!(fs::read_link(fx.path()).unwrap(), new);
        assert_eq!(fs::read_to_string(&old).unwrap(), SAME);
        assert_eq!(fs::read_to_string(&new).unwrap(), theirs);
    }
}

#[test]
fn a_link_replaced_by_a_file_or_broken_after_the_read_is_refused() {
    let shared = TempDir::new().unwrap();
    let old = shared.path().join("old.json");
    fs::write(&old, SAME).unwrap();

    let fx = Fixture::linked_to(&old);
    let result = put_while(&fx, || {
        fs::remove_file(fx.path()).unwrap();
        fs::write(fx.path(), SAME).unwrap();
    });
    assert_refused(&fx, result);
    assert_eq!(fs::read_to_string(fx.path()).unwrap(), SAME);

    let fx = Fixture::linked_to(&old);
    let result = put_while(&fx, || relink(&fx.path(), Path::new("gone.json")));
    assert_refused(&fx, result);

    assert_eq!(fs::read_to_string(&old).unwrap(), SAME);
}

#[test]
fn a_linked_folder_that_leads_elsewhere_after_the_read_is_refused() {
    let shared = TempDir::new().unwrap();
    let [old, new] = ["old", "new"].map(|name| shared.path().join(name));
    for (before, after) in [(Some(SAME), Some(SAME)), (Some(SAME), None), (None, None)] {
        for (folder, content) in [(&old, before), (&new, after)] {
            let _ = fs::remove_dir_all(folder);
            fs::create_dir(folder).unwrap();
            if let Some(content) = content {
                fs::write(folder.join("config.json"), content).unwrap();
            }
        }
        let fx = Fixture::new();
        symlink(&old, fx.folder()).unwrap();

        let result = put_while(&fx, || relink(&fx.folder(), &new));

        assert_refused(&fx, result);
        for (folder, content) in [(&old, before), (&new, after)] {
            let now = fs::read_to_string(folder.join("config.json")).ok();
            assert_eq!(now.as_deref(), content, "{before:?} {after:?}");
        }
        assert_eq!(fs::read_dir(&new).unwrap().count(), after.iter().count());
    }
}

#[test]
fn a_link_moved_to_another_name_of_the_same_file_is_saved() {
    let shared = TempDir::new().unwrap();
    let [file, link] = ["dotfiles.json", "link.json"].map(|name| shared.path().join(name));
    fs::write(&file, SAME).unwrap();
    symlink(&file, &link).unwrap();
    let fx = Fixture::linked_to(&file);
    put_while(&fx, || relink(&fx.path(), &link)).unwrap();
    assert_eq!(fx.json()["account"], "octocat");
}

#[test]
fn a_file_replaced_by_a_link_after_it_was_read_stays_a_link() {
    let same = r#"{"schema":1}"#;
    let fx = Fixture::with_file(same);
    let moved = fx.home.path().join("dotfiles.json");
    let result = put_while(&fx, || {
        fs::rename(fx.path(), &moved).unwrap();
        symlink(&moved, fx.path()).unwrap();
    });
    assert_refused(&fx, result);
    assert!(fx.path().is_symlink());
    assert_eq!(fs::read_to_string(&moved).unwrap(), same);
}

#[test]
fn a_file_that_disappears_after_it_was_read_is_not_written_again() {
    let fx = Fixture::with_file(r#"{"schema":1}"#);
    let result = put_while(&fx, || fs::remove_file(fx.path()).unwrap());
    assert_refused(&fx, result);
    assert!(!fx.path().exists());
}

#[test]
fn only_a_first_write_reports_a_new_file() {
    let fx = Fixture::new();
    let update = |value: &str| {
        let insert = |document: &mut Map<String, Value>| {
            document.insert("account".into(), value.into());
            Ok::<_, StoreError>(())
        };
        fx.document().update(SHORT, insert).unwrap().created
    };
    assert_eq!(update("octocat"), Some(fx.path()));
    assert_eq!(update("hubot"), None);
}

#[test]
fn a_document_in_a_subfolder_is_as_private_as_the_others() {
    let fx = Fixture::new();
    let home = AtelierHome::new(Some(fx.home.path().into())).unwrap();
    let document = home.document("state/intake.json", 1);
    let state = fx.folder().join("state");
    let put = |value: u64| {
        document.update(SHORT, |content| {
            content.insert("gen".into(), value.into());
            Ok::<_, StoreError>(())
        })
    };

    put(1).unwrap();
    assert_eq!((mode(&fx.folder()), mode(&state)), (0o700, 0o700));
    chmod(&state, 0o755);
    put(2).unwrap();
    assert_eq!(mode(&state), 0o700);

    fs::remove_dir_all(&state).unwrap();
    fs::write(&state, "mine").unwrap();
    match put(3) {
        Err(StoreError::Io { path, .. }) => assert_eq!(path, state),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_new_file_in_a_linked_folder_is_reported_at_the_asked_path() {
    let shared = TempDir::new().unwrap();
    let fx = Fixture::new();
    symlink(shared.path(), fx.folder()).unwrap();

    let updated = fx.document().update(SHORT, |document| {
        document.insert("account".into(), "octocat".into());
        Ok::<_, StoreError>(())
    });

    assert_eq!(updated.unwrap().created, Some(fx.path()));
}
