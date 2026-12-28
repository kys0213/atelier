//! Files under `~/.atelier` with private permissions: JSON documents, replaced
//! atomically with a lock held across each read-change-write, and stamps.

use crate::shared::text::{cut, without_value};
use serde::de::{Deserialize, Deserializer, Error as _, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions, TryLockError};
use std::io::{self, ErrorKind, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// How long a command waits for another one to let go of a document.
pub const LOCK_WAIT: Duration = Duration::from_secs(5);

const LOCK_POLL: Duration = Duration::from_millis(20);

#[derive(Debug)]
pub enum StoreError {
    Home,
    Unusable {
        path: PathBuf,
        reason: Unusable,
    },
    LockBusy {
        path: PathBuf,
    },
    LockFailed {
        path: PathBuf,
        source: io::Error,
    },
    /// Another program touched the file after it was read; nothing was written.
    FileChanged {
        path: PathBuf,
    },
    Io {
        path: PathBuf,
        source: io::Error,
    },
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
            StoreError::FileChanged { path } => write!(
                f,
                "{}: 저장하는 사이에 다른 프로그램이 파일을 바꿔서 저장하지 않았습니다. 다시 실행하세요",
                path.display()
            ),
            StoreError::Io { path, source } => {
                write!(f, "{}: 쓸 수 없습니다 ({source})", path.display())
            }
        }
    }
}

impl std::error::Error for StoreError {}

impl StoreError {
    /// The line for the user. Scripts look for the names in brackets to tell
    /// that trying again is enough.
    pub fn line(&self) -> String {
        match self {
            StoreError::LockBusy { .. } => format!("오류[lock_busy]: {self}"),
            StoreError::FileChanged { .. } => format!("오류[file_changed]: {self}"),
            _ => format!("오류: {self}"),
        }
    }
}

impl fmt::Display for Unusable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unusable::Empty => write!(
                f,
                "빈 파일입니다. 다시 봐도 비어 있으면 지우고 다시 실행하세요"
            ),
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

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// `name` is a path of at most one folder. `schema` is the highest version
    /// this binary understands.
    pub fn document(&self, name: &str, schema: u64) -> Document {
        Document {
            folder: self.folder.clone(),
            path: self.folder.join(name),
            schema,
        }
    }

    /// Held until it is dropped or the process ends. It is apart from the locks
    /// of the documents.
    pub fn lock(&self, name: &str, wait: Duration) -> Result<Lock, StoreError> {
        prepare_folder(&self.folder).map_err(io_error(&self.folder))?;
        let path = self.folder.join(format!("{name}.lock"));
        let file = lock_file(path, Instant::now() + wait)?;
        Ok(Lock { _file: file })
    }

    pub fn stamp(&self, folder: &str, name: &str) -> Stamp {
        Stamp {
            folder: self.folder.clone(),
            path: self.folder.join(folder).join(name),
        }
    }
}

#[must_use]
#[derive(Debug)]
pub struct Lock {
    _file: File,
}

/// An empty file that records a time as its modification time.
pub struct Stamp {
    folder: PathBuf,
    path: PathBuf,
}

impl Stamp {
    /// Seconds since the epoch. `None` without a file that can be read as a stamp.
    pub fn read(&self) -> Option<u64> {
        let metadata = fs::symlink_metadata(&self.path).ok()?;
        let modified = metadata.is_file().then(|| metadata.modified().ok())??;
        let since_epoch = modified.duration_since(UNIX_EPOCH).ok()?;
        Some(since_epoch.as_secs())
    }

    /// Replaces what is there.
    pub fn write(&self, at: u64) -> Result<(), StoreError> {
        prepare_folders(&self.folder, &self.path)?;
        self.remove()?;
        let file = new_file(&self.path, 0o600).map_err(io_error(&self.path))?;
        let time = UNIX_EPOCH + Duration::from_secs(at);
        file.set_modified(time).map_err(io_error(&self.path))
    }

    pub fn remove(&self) -> Result<(), StoreError> {
        remove_if_present(&self.path).map_err(io_error(&self.path))
    }
}

/// `unsynced` tells why the new content, already in place, may not outlast a
/// power failure. `created` is the path of a file that was not there before.
#[derive(Debug)]
pub struct Updated<T> {
    pub value: T,
    pub unsynced: Option<io::Error>,
    pub created: Option<PathBuf>,
}

pub struct Document {
    folder: PathBuf,
    path: PathBuf,
    schema: u64,
}

impl Document {
    /// `None` when the file does not exist.
    pub fn read(&self) -> Result<Option<Map<String, Value>>, StoreError> {
        let content = self.read_file(&self.path)?;
        content.map(|content| self.parse(&content)).transpose()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read_file(&self, path: &Path) -> Result<Option<Vec<u8>>, StoreError> {
        match fs::read(path) {
            Ok(content) => Ok(Some(content)),
            Err(e) if e.kind() == ErrorKind::NotFound && !path.is_symlink() => Ok(None),
            Err(e) => Err(self.unusable(Unusable::Unreadable(e))),
        }
    }

    /// Runs `change` on the current content under the lock and replaces the
    /// file when the content changed. An error from `change` writes nothing, and
    /// so does a file that another program changed in the meantime.
    pub fn update<T, E: From<StoreError>>(
        &self,
        wait: Duration,
        change: impl FnOnce(&mut Map<String, Value>) -> Result<T, E>,
    ) -> Result<Updated<T>, E> {
        prepare_folders(&self.folder, &self.path)?;
        let (target, _lock) = lock_target(|| self.target(), wait)?;
        self.update_target(&target, change)
    }

    fn update_target<T, E: From<StoreError>>(
        &self,
        target: &Target,
        change: impl FnOnce(&mut Map<String, Value>) -> Result<T, E>,
    ) -> Result<Updated<T>, E> {
        let found = self.read_target(target)?;
        let before = match &found {
            Some(content) => self.parse(content)?,
            None => Map::from_iter([("schema".to_string(), self.schema.into())]),
        };
        let mut document = before.clone();
        let value = change(&mut document)?;
        if document == before {
            return Ok(Updated {
                value,
                unsynced: None,
                created: None,
            });
        }
        write(&self.path, &target.path, found.as_deref(), document)?;
        Ok(Updated {
            value,
            unsynced: sync_folder(&target.path).err(),
            created: found.is_none().then(|| self.path.clone()),
        })
    }

    fn unusable(&self, reason: Unusable) -> StoreError {
        StoreError::Unusable {
            path: self.path.clone(),
            reason,
        }
    }

    fn parse(&self, content: &[u8]) -> Result<Map<String, Value>, StoreError> {
        self.decode(content).map_err(|reason| self.unusable(reason))
    }

    fn decode(&self, content: &[u8]) -> Result<Map<String, Value>, Unusable> {
        if content.is_empty() {
            return Err(Unusable::Empty);
        }
        let corrupt = |e: serde_json::Error| Unusable::Corrupt(without_value(&e.to_string()));
        let document: Map<String, Value> = serde_json::from_slice(content).map_err(corrupt)?;
        check_unique_keys(content).map_err(|e| {
            Unusable::Corrupt(format!(
                "{e}. 객체와 목록이면 합치고, 아니면 하나만 남기세요"
            ))
        })?;
        match document.get("schema").and_then(Value::as_u64) {
            None | Some(0) => Err(Unusable::NoSchema),
            Some(found) if found > self.schema => Err(Unusable::NewerSchema { found }),
            Some(_) => Ok(document),
        }
    }

    fn target(&self) -> Result<Target, StoreError> {
        let linked = self.path.is_symlink();
        let path = resolve(&self.path).map_err(|e| self.unusable(Unusable::Unreadable(e)))?;
        Ok(Target { path, linked })
    }

    fn read_target(&self, target: &Target) -> Result<Option<Vec<u8>>, StoreError> {
        match self.read_file(&target.path)? {
            None if target.linked => {
                Err(self.unusable(Unusable::Unreadable(ErrorKind::NotFound.into())))
            }
            content => Ok(content),
        }
    }
}

/// `path` is at most one folder below `folder`.
fn prepare_folders(folder: &Path, path: &Path) -> Result<(), StoreError> {
    prepare_folder(folder).map_err(io_error(folder))?;
    match path.parent() {
        Some(parent) if parent != folder => prepare_folder(parent).map_err(io_error(parent)),
        _ => Ok(()),
    }
}

fn prepare_folder(folder: &Path) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(folder) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let metadata = fs::metadata(folder)?;
    if !metadata.is_dir() {
        return Err(ErrorKind::NotADirectory.into());
    }
    if metadata.permissions().mode() & 0o777 != 0o700 {
        fs::set_permissions(folder, Permissions::from_mode(0o700))?;
    }
    Ok(())
}

const MAX_KEY_SHOWN: usize = 100;

/// Fails when an object has a key twice: `Map` keeps only the last one.
pub fn check_unique_keys(content: &[u8]) -> serde_json::Result<()> {
    serde_json::from_slice::<UniqueKeys>(content).map(|_| ())
}

/// Any JSON in which no object has a key twice.
struct UniqueKeys;

impl<'de> Deserialize<'de> for UniqueKeys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(UniqueKeys)
    }
}

impl<'de> Visitor<'de> for UniqueKeys {
    type Value = Self;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "JSON")
    }

    fn visit_bool<E>(self, _: bool) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_i64<E>(self, _: i64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_u64<E>(self, _: u64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_str<E>(self, _: &str) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_unit<E>(self) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Self, A::Error> {
        while items.next_element::<UniqueKeys>()?.is_some() {}
        Ok(self)
    }

    /// With `arbitrary_precision`, serde_json passes some numbers as a map too.
    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Self, A::Error> {
        let mut keys = HashSet::new();
        while let Some(key) = entries.next_key::<String>()? {
            if keys.contains(&key) {
                return Err(A::Error::custom(format_args!(
                    "객체 하나에 같은 key가 두 번 이상 있습니다: {:?}",
                    cut(&key, MAX_KEY_SHOWN).unwrap_or(&key)
                )));
            }
            keys.insert(key);
            entries.next_value::<UniqueKeys>()?;
        }
        Ok(self)
    }
}

/// The real path that `path` leads to now, through links of the file and of its
/// folders. The file itself may be missing, but not behind a link.
pub fn resolve(path: &Path) -> io::Result<PathBuf> {
    if path.is_symlink() {
        return fs::canonicalize(path);
    }
    let folder = match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    Ok(fs::canonicalize(folder)?.join(path.file_name().unwrap_or_default()))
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
    lock_file(own_file(target, "lock"), deadline)
}

fn lock_file(path: PathBuf, deadline: Instant) -> Result<File, StoreError> {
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
fn write(
    asked: &Path,
    target: &Path,
    found: Option<&[u8]>,
    document: Map<String, Value>,
) -> Result<(), StoreError> {
    let content = format!("{:#}\n", Value::Object(document));
    let private = Permissions::from_mode(0o600);
    put(
        &own_file(target, "tmp"),
        asked,
        target,
        found,
        content.as_bytes(),
        Some(private),
    )
}

/// Puts `content` in place of `found`, the content that was read from `target`,
/// or fails with `FileChanged` when `target` no longer holds it or `asked` no
/// longer leads there. `target` is what `resolve` gave for `asked` before the
/// read. No other process may use `temporary`. Without `permissions` the file
/// gets the ones of any new file.
pub fn put(
    temporary: &Path,
    asked: &Path,
    target: &Path,
    found: Option<&[u8]>,
    content: &[u8],
    permissions: Option<Permissions>,
) -> Result<(), StoreError> {
    remove_if_present(temporary).map_err(io_error(target))?;
    let written = write_synced(temporary, content, permissions)
        .map_err(io_error(target))
        .and_then(|()| match found {
            Some(found) => replace(temporary, asked, target, found),
            None => create(temporary, asked, target, |from, to| fs::hard_link(from, to)),
        });
    if written.is_err() || found.is_none() {
        let _ = fs::remove_file(temporary);
    }
    written
}

fn replace(temporary: &Path, asked: &Path, target: &Path, found: &[u8]) -> Result<(), StoreError> {
    if !still_holds(target, found).map_err(io_error(target))? {
        return Err(file_changed(target));
    }
    still_leads(asked, target)?;
    fs::rename(temporary, target).map_err(io_error(target))
}

/// `link` fails when `target` exists, unlike a rename. Without hard links an
/// empty file takes the place first, so that content is never half written.
fn create(
    temporary: &Path,
    asked: &Path,
    target: &Path,
    link: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<(), StoreError> {
    let taken = |e: io::Error| match e.kind() {
        ErrorKind::AlreadyExists => file_changed(target),
        _ => io_error(target)(e),
    };
    still_leads(asked, target)?;
    match link(temporary, target) {
        Err(e) if has_no_hard_links(&e) => {}
        linked => return linked.map_err(taken),
    }
    new_file(target, 0o600).map_err(taken)?;
    fill(temporary, asked, target)
}

/// Replaces the empty file this process has just made, or takes it away.
fn fill(temporary: &Path, asked: &Path, target: &Path) -> Result<(), StoreError> {
    let replaced = replace(temporary, asked, target, b"");
    if replaced.is_err() && still_holds(target, b"").unwrap_or(false) {
        let _ = fs::remove_file(target);
    }
    replaced
}

/// exFAT answers ENOTSUP on macOS and EPERM on Linux. EPERM can also mean a
/// refused permission; creating the file then fails with that error.
fn has_no_hard_links(error: &io::Error) -> bool {
    const EPERM: i32 = 1;
    const MACOS_ENOTSUP: i32 = 45;
    let code = error.raw_os_error();
    error.kind() == ErrorKind::Unsupported
        || code == Some(EPERM)
        || (cfg!(target_os = "macos") && code == Some(MACOS_ENOTSUP))
}

fn still_holds(target: &Path, content: &[u8]) -> io::Result<bool> {
    match fs::read(target) {
        Ok(current) => Ok(current == content && !target.is_symlink()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn still_leads(asked: &Path, target: &Path) -> Result<(), StoreError> {
    match resolve(asked) {
        Ok(now) if now == target => Ok(()),
        _ => Err(file_changed(asked)),
    }
}

fn file_changed(target: &Path) -> StoreError {
    StoreError::FileChanged {
        path: target.to_path_buf(),
    }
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

fn write_synced(path: &Path, content: &[u8], permissions: Option<Permissions>) -> io::Result<()> {
    let mode = if permissions.is_some() { 0o600 } else { 0o666 };
    let mut file = new_file(path, mode)?;
    if let Some(permissions) = permissions {
        file.set_permissions(permissions)?;
    }
    file.write_all(content)?;
    file.sync_all()
}

fn new_file(path: &Path, mode: u32) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_failures_worth_another_try_are_named() {
        let path = PathBuf::from("/x");
        let busy = StoreError::LockBusy { path: path.clone() };
        assert!(busy.line().starts_with("오류[lock_busy]: "));
        let changed = StoreError::FileChanged { path }.line();
        assert!(changed.starts_with("오류[file_changed]: ") && changed.contains("다시 실행"));
        assert!(StoreError::Home.line().starts_with("오류: "));
    }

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
            prepare_folders(&document.folder, &document.path).unwrap();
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
        assert!(asked >= 2);
    }

    const NO_HARD_LINKS: i32 = if cfg!(target_os = "macos") { 45 } else { 1 };

    fn temporary_in(folder: &tempfile::TempDir) -> [PathBuf; 2] {
        let real = folder.path().canonicalize().unwrap();
        let [temporary, target] = ["new.tmp", "new.json"].map(|name| real.join(name));
        fs::write(&temporary, "ours").unwrap();
        [temporary, target]
    }

    fn no_hard_links(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::from_raw_os_error(NO_HARD_LINKS))
    }

    #[test]
    fn a_new_file_is_placed_without_hard_links() {
        let folder = tempfile::TempDir::new().unwrap();
        let [temporary, target] = temporary_in(&folder);
        create(&temporary, &target, &target, no_hard_links).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "ours");
    }

    #[test]
    fn a_file_that_appears_is_kept_without_hard_links() {
        for theirs in ["theirs", ""] {
            let folder = tempfile::TempDir::new().unwrap();
            let [temporary, target] = temporary_in(&folder);
            let result = create(&temporary, &target, &target, |from, to| {
                fs::write(to, theirs).unwrap();
                no_hard_links(from, to)
            });
            assert!(matches!(result, Err(StoreError::FileChanged { .. })));
            assert_eq!(fs::read_to_string(&target).unwrap(), theirs);
        }
    }

    #[test]
    fn content_written_into_the_taken_place_is_kept() {
        let folder = tempfile::TempDir::new().unwrap();
        let [temporary, target] = temporary_in(&folder);
        fs::write(&target, "theirs").unwrap();
        let result = fill(&temporary, &target, &target);
        assert!(matches!(result, Err(StoreError::FileChanged { .. })));
        assert_eq!(fs::read_to_string(&target).unwrap(), "theirs");
    }

    #[test]
    fn a_failure_after_taking_the_place_leaves_no_empty_file() {
        let folder = tempfile::TempDir::new().unwrap();
        let [temporary, target] = temporary_in(&folder);
        let result = create(&temporary, &target, &target, |from, to| {
            fs::remove_file(from).unwrap();
            no_hard_links(from, to)
        });
        assert!(matches!(result, Err(StoreError::Io { .. })));
        assert!(!target.exists());
    }

    #[test]
    fn a_link_moved_after_taking_the_place_leaves_no_empty_file() {
        let folder = tempfile::TempDir::new().unwrap();
        let real = folder.path().canonicalize().unwrap();
        let [old, new, link] = ["old", "new", "link"].map(|name| real.join(name));
        fs::create_dir(&old).unwrap();
        fs::create_dir(&new).unwrap();
        std::os::unix::fs::symlink(&old, &link).unwrap();
        let [temporary, target] = ["new.tmp", "new.json"].map(|name| old.join(name));
        fs::write(&temporary, "ours").unwrap();
        fs::write(new.join("new.json"), "theirs").unwrap();

        let result = create(&temporary, &link.join("new.json"), &target, |from, to| {
            fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(&new, &link).unwrap();
            no_hard_links(from, to)
        });

        assert!(matches!(result, Err(StoreError::FileChanged { .. })));
        assert!(!target.exists());
        assert_eq!(fs::read_to_string(link.join("new.json")).unwrap(), "theirs");
    }

    #[test]
    fn another_link_failure_is_not_a_missing_feature() {
        let folder = tempfile::TempDir::new().unwrap();
        let [temporary, target] = temporary_in(&folder);
        for kind in [ErrorKind::PermissionDenied, ErrorKind::StorageFull] {
            let result = create(&temporary, &target, &target, |_, _| Err(kind.into()));
            assert!(matches!(result, Err(StoreError::Io { .. })), "{kind:?}");
            assert!(!target.exists());
        }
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
