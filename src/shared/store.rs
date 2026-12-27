//! JSON documents under `~/.atelier`: private permissions, atomic replacement
//! and a lock held across each read-change-write.

use serde_json::{Map, Value};
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions, TryLockError};
use std::io::{self, ErrorKind, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LOCK_POLL: Duration = Duration::from_millis(20);

#[derive(Debug)]
pub enum StoreError {
    Home,
    Unusable { path: PathBuf, reason: Unusable },
    LockBusy { path: PathBuf },
    LockFailed { path: PathBuf, source: io::Error },
    Io { path: PathBuf, source: io::Error },
}

/// Why a file that exists cannot be used. Such a file is never written.
#[derive(Debug)]
pub enum Unusable {
    Empty,
    Corrupt(String),
    NoSchema,
    NewerSchema { found: u64 },
    Unreadable(io::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Home => write!(
                f,
                "HOME이 비었거나 절대 경로가 아니라서 ~/.atelier를 찾을 수 없습니다"
            ),
            StoreError::Unusable { path, reason } => write!(f, "{}: {reason}", path.display()),
            StoreError::LockBusy { path } => write!(
                f,
                "{}: 다른 atelier 명령이 잠금을 잡고 있습니다. 잠시 뒤에 다시 실행하세요",
                path.display()
            ),
            StoreError::LockFailed { path, source } => write!(
                f,
                "{}: 잠글 수 없습니다. 네트워크 파일 시스템은 지원하지 않습니다 ({source})",
                path.display()
            ),
            StoreError::Io { path, source } => {
                write!(f, "{}: 쓸 수 없습니다 ({source})", path.display())
            }
        }
    }
}

impl std::error::Error for StoreError {}

impl fmt::Display for Unusable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unusable::Empty => write!(f, "빈 파일입니다"),
            Unusable::Corrupt(detail) => write!(f, "JSON 객체로 읽을 수 없습니다 ({detail})"),
            Unusable::NoSchema => write!(f, "`schema`에 1 이상의 정수가 없습니다"),
            Unusable::NewerSchema { found } => write!(
                f,
                "더 새로운 atelier가 쓴 파일입니다 (schema {found}). atelier를 업데이트하세요"
            ),
            Unusable::Unreadable(source) => write!(f, "읽을 수 없습니다 ({source})"),
        }
    }
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> StoreError + '_ {
    move |source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

pub struct AtelierHome {
    folder: PathBuf,
}

impl AtelierHome {
    pub fn new(home: Option<OsString>) -> Result<Self, StoreError> {
        let home = home.map(PathBuf::from).filter(|path| path.is_absolute());
        Ok(AtelierHome {
            folder: home.ok_or(StoreError::Home)?.join(".atelier"),
        })
    }

    /// `schema` is the highest version this binary understands.
    pub fn document(&self, name: &str, schema: u64) -> Document {
        Document {
            folder: self.folder.clone(),
            path: self.folder.join(name),
            schema,
        }
    }
}

/// `unsynced` tells why the new content, already in place, may not outlast a
/// power failure.
#[derive(Debug)]
pub struct Updated<T> {
    pub value: T,
    pub unsynced: Option<io::Error>,
}

pub struct Document {
    folder: PathBuf,
    path: PathBuf,
    schema: u64,
}

impl Document {
    /// `None` when the file does not exist.
    pub fn read(&self) -> Result<Option<Map<String, Value>>, StoreError> {
        self.read_file(&self.path)
    }

    fn read_file(&self, path: &Path) -> Result<Option<Map<String, Value>>, StoreError> {
        let content = match fs::read(path) {
            Ok(content) => content,
            Err(e) if e.kind() == ErrorKind::NotFound && !path.is_symlink() => return Ok(None),
            Err(e) => return Err(self.unusable(Unusable::Unreadable(e))),
        };
        self.parse(&content)
            .map(Some)
            .map_err(|reason| self.unusable(reason))
    }

    /// Runs `change` on the current content under the lock and replaces the
    /// file when the content changed. An error from `change` writes nothing.
    pub fn update<T, E: From<StoreError>>(
        &self,
        wait: Duration,
        change: impl FnOnce(&mut Map<String, Value>) -> Result<T, E>,
    ) -> Result<Updated<T>, E> {
        self.prepare_folder().map_err(io_error(&self.folder))?;
        let (target, _lock) = lock_target(|| self.target(), wait)?;
        self.update_target(&target, change)
    }

    fn update_target<T, E: From<StoreError>>(
        &self,
        target: &Target,
        change: impl FnOnce(&mut Map<String, Value>) -> Result<T, E>,
    ) -> Result<Updated<T>, E> {
        let before = self
            .read_target(target)?
            .unwrap_or_else(|| Map::from_iter([("schema".to_string(), self.schema.into())]));
        let mut document = before.clone();
        let value = change(&mut document)?;
        let unsynced = if document == before {
            None
        } else {
            replace(&target.path, document).map_err(io_error(&target.path))?;
            sync_folder(&target.path).err()
        };
        Ok(Updated { value, unsynced })
    }

    fn unusable(&self, reason: Unusable) -> StoreError {
        StoreError::Unusable {
            path: self.path.clone(),
            reason,
        }
    }

    fn parse(&self, content: &[u8]) -> Result<Map<String, Value>, Unusable> {
        if content.is_empty() {
            return Err(Unusable::Empty);
        }
        let document: Map<String, Value> =
            serde_json::from_slice(content).map_err(|e| Unusable::Corrupt(e.to_string()))?;
        match document.get("schema").and_then(Value::as_u64) {
            None | Some(0) => Err(Unusable::NoSchema),
            Some(found) if found > self.schema => Err(Unusable::NewerSchema { found }),
            Some(_) => Ok(document),
        }
    }

    fn prepare_folder(&self) -> io::Result<()> {
        match DirBuilder::new().mode(0o700).create(&self.folder) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let metadata = fs::metadata(&self.folder)?;
        if !metadata.is_dir() {
            return Err(ErrorKind::NotADirectory.into());
        }
        if metadata.permissions().mode() & 0o777 != 0o700 {
            fs::set_permissions(&self.folder, Permissions::from_mode(0o700))?;
        }
        Ok(())
    }

    fn target(&self) -> Result<Target, StoreError> {
        let linked = self.path.is_symlink();
        let path = if linked {
            fs::canonicalize(&self.path).map_err(|e| self.unusable(Unusable::Unreadable(e)))?
        } else {
            self.path.clone()
        };
        Ok(Target { path, linked })
    }

    fn read_target(&self, target: &Target) -> Result<Option<Map<String, Value>>, StoreError> {
        match self.read_file(&target.path)? {
            None if target.linked => {
                Err(self.unusable(Unusable::Unreadable(ErrorKind::NotFound.into())))
            }
            content => Ok(content),
        }
    }
}

/// The real file behind a document. `linked` is decided together with `path`,
/// so that a link whose file disappears later is still known to be a link.
#[derive(Debug, PartialEq, Eq)]
struct Target {
    path: PathBuf,
    linked: bool,
}

/// Locks next to the file a link leads to, because links in different places
/// can lead to the same file. `resolve` is asked again once the lock is held.
fn lock_target(
    mut resolve: impl FnMut() -> Result<Target, StoreError>,
    wait: Duration,
) -> Result<(Target, File), StoreError> {
    let deadline = Instant::now() + wait;
    loop {
        let target = resolve()?;
        let lock = lock(&target.path, deadline)?;
        if resolve()? == target {
            return Ok((target, lock));
        }
        if Instant::now() >= deadline {
            return Err(StoreError::LockBusy { path: target.path });
        }
    }
}

/// The lock lasts as long as the returned file is open. The lock file stays
/// behind: deleting it would let two processes lock different inodes.
fn lock(target: &Path, deadline: Instant) -> Result<File, StoreError> {
    let path = own_file(target, "lock");
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&path)
        .map_err(io_error(&path))?;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::Error(source)) => {
                return Err(StoreError::LockFailed { path, source })
            }
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(LOCK_POLL)
            }
            Err(TryLockError::WouldBlock) => return Err(StoreError::LockBusy { path }),
        }
    }
}

/// One fixed temporary name is enough because only the lock holder writes, and
/// it lets the next write clear what a killed process left.
fn replace(target: &Path, document: Map<String, Value>) -> io::Result<()> {
    let temporary = own_file(target, "tmp");
    remove_if_present(&temporary)?;
    let content = format!("{:#}\n", Value::Object(document));
    let replaced =
        write_synced(&temporary, content.as_bytes()).and_then(|()| fs::rename(&temporary, target));
    if replaced.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    replaced
}

fn sync_folder(target: &Path) -> io::Result<()> {
    match target.parent() {
        Some(folder) => File::open(folder)?.sync_all(),
        None => Ok(()),
    }
}

/// A name next to `target` that no one but atelier uses.
fn own_file(target: &Path, kind: &str) -> PathBuf {
    let mut name = target.as_os_str().to_os_string();
    name.push(format!(".atelier.{kind}"));
    name.into()
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn write_synced(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(content)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        _home: tempfile::TempDir,
        document: Document,
    }

    impl Fixture {
        fn new() -> Self {
            let home = tempfile::TempDir::new().unwrap();
            let document = AtelierHome::new(Some(home.path().into()))
                .unwrap()
                .document("config.json", 1);
            document.prepare_folder().unwrap();
            Fixture {
                _home: home,
                document,
            }
        }
    }

    fn set_account(content: &mut Map<String, Value>) -> Result<(), StoreError> {
        content.insert("account".into(), "octocat".into());
        Ok(())
    }

    #[test]
    fn a_link_target_that_disappears_after_locking_is_not_a_first_run() {
        let fx = Fixture::new();
        let real = fx.document.folder.join("dotfiles.json");
        fs::write(&real, r#"{"schema":1,"repos":["example-org/app"]}"#).unwrap();
        std::os::unix::fs::symlink(&real, &fx.document.path).unwrap();

        let (target, _lock) = lock_target(|| fx.document.target(), Duration::ZERO).unwrap();
        fs::remove_file(&real).unwrap();
        let result = fx.document.update_target(&target, set_account);

        assert!(matches!(
            result,
            Err(StoreError::Unusable {
                reason: Unusable::Unreadable(_),
                ..
            })
        ));
        assert!(!real.exists());
    }

    #[test]
    fn a_link_that_never_settles_ends_in_time() {
        let fx = Fixture::new();
        let folder = &fx.document.folder;
        let started = Instant::now();
        let mut asked = 0;
        let never_settles = || {
            asked += 1;
            if started.elapsed() > Duration::from_secs(2) {
                return Err(StoreError::Home);
            }
            Ok(Target {
                path: folder.join(["a.json", "b.json"][asked % 2]),
                linked: true,
            })
        };

        let result = lock_target(never_settles, Duration::from_millis(50));

        assert!(matches!(result, Err(StoreError::LockBusy { .. })));
        assert!(asked > 2);
    }

    #[test]
    fn files_left_by_a_killed_process_do_not_block_the_next_write() {
        let Fixture { _home, document } = Fixture::new();
        fs::write(own_file(&document.path, "lock"), "").unwrap();
        let temporary = own_file(&document.path, "tmp");
        fs::write(&temporary, "{\"sch").unwrap();

        document.update(Duration::ZERO, set_account).unwrap();

        assert_eq!(document.read().unwrap().unwrap()["account"], "octocat");
        assert!(!temporary.exists());
    }
}
