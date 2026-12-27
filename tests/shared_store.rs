use atelier::shared::store::{AtelierHome, Document, StoreError, Unusable};
use serde_json::{json, Map, Value};
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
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

    fn document(&self) -> Document {
        AtelierHome::new(Some(self.home.path().into()))
            .unwrap()
            .document("config.json", 1)
    }

    fn put(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.document().update(SHORT, |document| {
            document.insert(key.into(), value.into());
            Ok(())
        })
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&fs::read(self.path()).unwrap()).unwrap()
    }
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
