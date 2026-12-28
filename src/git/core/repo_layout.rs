use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::shared::access::{is_denied, user_id, Access};
use crate::shared::path::normalize;

/// A relative `path` is anchored at `base`, not the process cwd: the guard runs
/// as a PreToolUse hook whose cwd may differ from the project (worktree /
/// subagent contexts).
pub(crate) fn resolve_against(base: &Path, path: &str) -> PathBuf {
    normalize(&base.join(path))
}

pub(crate) fn resolve_project_dir(project_dir: &str) -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    resolve_against(&cwd, project_dir)
}

pub fn is_inside_project_dir(file_path: &str, project_dir: &str) -> bool {
    inside_project_dir(&resolve_project_dir(project_dir), file_path)
}

fn inside_project_dir(project: &Path, file_path: &str) -> bool {
    is_under(project, &resolve_against(project, file_path))
}

pub fn is_inside_any_git_repo(file_path: &str, project_dir: &str) -> bool {
    inside_any_git_repo(&resolve_project_dir(project_dir), file_path)
}

fn inside_any_git_repo(project: &Path, file_path: &str) -> bool {
    let resolved = resolve_against(project, file_path);
    find_repo_root(&resolved.parent().map(PathBuf::from).unwrap_or(resolved)).is_some()
}

/// Nearest ancestor of `path` (itself included) that holds a `.git` entry — a
/// directory for a main checkout, a file for a linked worktree.
pub fn find_repo_root(path: &Path) -> Option<PathBuf> {
    let fs_root = Path::new("/");
    let mut dir = path.to_path_buf();

    while dir != fs_root && !dir.exists() {
        match dir.parent() {
            Some(parent) if parent != dir => dir = parent.to_path_buf(),
            _ => break,
        }
    }
    while dir != fs_root {
        if dir.join(".git").exists() {
            return Some(dir);
        }
        match dir.parent() {
            Some(parent) if parent != dir => dir = parent.to_path_buf(),
            _ => break,
        }
    }
    None
}

/// The nearest folder at or above `folder` that git could take for a repository:
/// one with a `.git` entry, or a bare repository. Whether it is intact does not
/// matter, and an entry that cannot be looked up counts as present.
pub(crate) fn nearest_repository(folder: &Path) -> Option<PathBuf> {
    let is_bare = |dir: &Path| {
        ["HEAD", "objects", "refs"]
            .iter()
            .all(|name| is_present(&dir.join(name)))
    };
    let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    folder
        .ancestors()
        .find(|dir| is_present(&dir.join(".git")) || is_bare(dir))
        .map(Path::to_path_buf)
}

/// The top of the repository around `folder`, unless `folder` is that top.
pub(crate) fn repository_above(folder: &Path) -> Option<PathBuf> {
    let folder = canonical(std::path::absolute(folder).ok()?);
    nearest_repository(&folder).filter(|top| *top != folder)
}

fn is_present(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(_) => true,
        Err(e) => !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory),
    }
}

pub(crate) fn is_under(base: &Path, path: &Path) -> bool {
    path.strip_prefix(base)
        .is_ok_and(|rel| !rel.starts_with(".."))
}

fn canonical(path: PathBuf) -> PathBuf {
    std::fs::canonicalize(&path).unwrap_or(path)
}

/// `.git/` itself for a main checkout, or the folder a `.git` file names.
fn own_git_dir(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        return Some(canonical(dot_git));
    }
    let text = std::fs::read_to_string(&dot_git).ok()?;
    let gitdir = text
        .lines()
        .find_map(|line| line.strip_prefix("gitdir:"))?
        .trim();
    Some(canonical(resolve_against(root, gitdir)))
}

/// The folder that the worktree with the git folder `gitdir` shares with the
/// others, from its `commondir` or the `<common>/worktrees/<name>` layout.
fn shared_git_dir(gitdir: &Path) -> Option<PathBuf> {
    let common = match std::fs::read_to_string(gitdir.join("commondir")) {
        Ok(rel) => resolve_against(gitdir, rel.trim()),
        Err(_) => {
            let worktrees = gitdir.parent()?;
            if worktrees.file_name()? != "worktrees" {
                return None;
            }
            worktrees.parent()?.to_path_buf()
        }
    };
    Some(canonical(common))
}

/// The git common directory of the repository checked out at `root`.
fn common_git_dir(root: &Path) -> Option<PathBuf> {
    if root.join(".git").is_dir() {
        return own_git_dir(root);
    }
    shared_git_dir(&own_git_dir(root)?)
}

/// The git folder of `repository` alone and the one its worktrees share, which
/// are the same without worktrees. A bare repository is its own git folder.
fn git_dirs(repository: &Path) -> (PathBuf, PathBuf) {
    let dot_git = repository.join(".git");
    let own = match own_git_dir(repository) {
        Some(own) => own,
        None if is_present(&dot_git) => dot_git,
        None => repository.to_path_buf(),
    };
    let common = common_git_dir(repository).unwrap_or_else(|| own.clone());
    (own, common)
}

/// Why this user cannot reach a file git needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    /// The user owns it, and its mode leaves the owner out.
    Mode,
    OtherOwner,
    /// Neither, such as an access list.
    Other,
}

/// The first file or folder on the way to a repository's data that is closed to
/// this user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Closed {
    pub path: PathBuf,
    /// The git folder around `path`, when it is in one.
    pub git_dir: Option<PathBuf>,
    /// Where the content of the repository leads instead of a git folder of its
    /// own. That may not be a repository of the user at all.
    pub led_to: Option<PathBuf>,
    pub denial: Denial,
}

pub(crate) fn closed_part(repository: &Path) -> Option<Closed> {
    let dot_git = repository.join(".git");
    let entry_access = if dot_git.is_dir() {
        Access::Exists
    } else {
        Access::Read
    };
    let dirs = git_dirs(repository);
    let (own, common) = &dirs;
    closed_among(
        &[
            (dot_git, entry_access),
            (own.join("HEAD"), Access::Read),
            (common.join("config"), Access::Read),
            (common.join("packed-refs"), Access::Read),
            (common.join("objects"), Access::Execute),
            (common.join("refs"), Access::Execute),
        ],
        repository,
        &dirs,
    )
}

/// What keeps git from telling the default branch of `origin` in a repository
/// it can read otherwise.
pub(crate) enum OriginHeadProblem {
    Closed(Closed),
    Broken(BrokenRef),
}

/// A file that does not hold what git writes there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokenRef {
    pub file: PathBuf,
    /// Where the file really is, when that is not where git keeps such files.
    pub led_to: Option<PathBuf>,
}

impl BrokenRef {
    /// `refs` is the folder for the branches of `origin` in the git folder
    /// `common`.
    fn new(repository: &Path, common: &Path, refs: &Path, file: PathBuf) -> Self {
        let folder = file.parent().unwrap_or(&file);
        let is_in_place =
            not_own_git_dir(repository, common).is_none() && outside(refs, folder).is_none();
        let real = canonical(folder.to_path_buf()).join(file.file_name().unwrap_or_default());
        BrokenRef {
            led_to: (!is_in_place).then_some(real),
            file,
        }
    }
}

/// The place `path` really is at, unless that is in `folder`, which has to be
/// spelled without links. A path that cannot be resolved counts as outside.
fn outside(folder: &Path, path: &Path) -> Option<PathBuf> {
    match std::fs::canonicalize(path) {
        Ok(real) => (!real.starts_with(folder)).then_some(real),
        Err(_) => Some(match (std::fs::read_link(path), path.parent()) {
            (Ok(target), Some(folder)) => normalize(&folder.join(target)),
            _ => path.to_path_buf(),
        }),
    }
}

/// The place `git_dir` really is at, unless it is a git folder in `repository`.
/// The folder of the repository itself is one only when it is bare.
fn not_own_git_dir(repository: &Path, git_dir: &Path) -> Option<PathBuf> {
    outside(repository, git_dir).or_else(|| {
        let is_whole = canonical(git_dir.to_path_buf()) == repository;
        (is_whole && is_present(&repository.join(".git"))).then(|| repository.to_path_buf())
    })
}

pub(crate) fn origin_head_problem(repository: &Path) -> Option<OriginHeadProblem> {
    let dirs = git_dirs(repository);
    let refs = dirs.1.join("refs/remotes/origin");
    let broken = |file| BrokenRef::new(repository, &dirs.1, &refs, file);
    let head = refs.join("HEAD");
    let mut files = vec![(head.clone(), Access::Read)];
    if let Some(closed) = closed_among(&files, repository, &dirs) {
        return Some(OriginHeadProblem::Closed(closed));
    }
    let text = std::fs::read(&head).ok()?;
    let text = String::from_utf8_lossy(&text);
    let named = text
        .strip_prefix("ref: refs/remotes/origin/")
        .map(|name| normalize(&refs.join(name.trim())))
        .filter(|file| file.starts_with(&refs) && *file != refs);
    let Some(named) = named else {
        return Some(OriginHeadProblem::Broken(broken(head)));
    };
    files.push((named.clone(), Access::Read));
    if let Some(closed) = closed_among(&files, repository, &dirs) {
        return Some(OriginHeadProblem::Closed(closed));
    }
    let id = std::fs::read(&named).ok()?;
    let is_id = id.len() >= 40 && id.trim_ascii_end().iter().all(u8::is_ascii_hexdigit);
    (!is_id).then(|| OriginHeadProblem::Broken(broken(named)))
}

fn closed_among(
    needed: &[(PathBuf, Access)],
    repository: &Path,
    (own, common): &(PathBuf, PathBuf),
) -> Option<Closed> {
    let (path, access) = needed
        .iter()
        .find_map(|(path, access)| first_closed(path, *access))?;
    let git_dir = [common, own].into_iter().find(|dir| path.starts_with(dir));
    let led_to = git_dir
        .and_then(|git_dir| not_own_git_dir(repository, git_dir))
        .or_else(|| outside(repository, &path));
    Some(Closed {
        denial: denial(&path, access, user_id()),
        git_dir: git_dir.cloned(),
        led_to,
        path,
    })
}

fn first_closed(path: &Path, access: Access) -> Option<(PathBuf, Access)> {
    if !is_denied(path, access) {
        return None;
    }
    let mut folders: Vec<&Path> = path.ancestors().skip(1).collect();
    folders.reverse();
    let folder = folders
        .into_iter()
        .find(|folder| is_denied(folder, Access::Execute));
    Some(match folder {
        Some(folder) => (folder.to_path_buf(), Access::Execute),
        None => (path.to_path_buf(), access),
    })
}

fn denial(path: &Path, access: Access, user: u32) -> Denial {
    let owner_bit = match access {
        Access::Exists => 0,
        Access::Read => 0o400,
        Access::Write => 0o200,
        Access::Execute => 0o100,
    };
    match std::fs::metadata(path) {
        Ok(meta) if meta.uid() != user => Denial::OtherOwner,
        Ok(meta) if meta.mode() & owner_bit != owner_bit => Denial::Mode,
        _ => Denial::Other,
    }
}

pub(crate) fn same_repository(root: &Path, project_root: Option<&Path>) -> bool {
    let Some(project_root) = project_root else {
        return false;
    };
    match (common_git_dir(root), common_git_dir(project_root)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_folder_that_cannot_be_looked_into_may_be_a_repository() {
        let folder = tempfile::TempDir::new().unwrap();
        let closed = folder.path().canonicalize().unwrap().join("closed");
        std::fs::create_dir(&closed).unwrap();
        assert_ne!(nearest_repository(&closed).as_ref(), Some(&closed));
        std::fs::set_permissions(&closed, Permissions::from_mode(0o000)).unwrap();
        let is_root = user_id() == 0;
        let found = nearest_repository(&closed);
        assert_eq!(found.as_ref() == Some(&closed), !is_root);
    }

    fn set_mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn the_owner_is_told_apart_from_the_mode() {
        let folder = tempfile::TempDir::new().unwrap();
        let file = folder.path().join("HEAD");
        std::fs::write(&file, "").unwrap();
        let owner = std::fs::metadata(&file).unwrap().uid();
        for (mode, access, own) in [
            (0o077, Access::Read, Denial::Mode),
            (0o477, Access::Execute, Denial::Mode),
            (0o400, Access::Read, Denial::Other),
            (0o100, Access::Execute, Denial::Other),
        ] {
            set_mode(&file, mode);
            assert_eq!(denial(&file, access, owner), own, "{mode:o}");
            assert_eq!(denial(&file, access, owner + 1), Denial::OtherOwner);
        }
    }

    #[test]
    fn the_outermost_closed_folder_is_named() {
        let folder = tempfile::TempDir::new().unwrap();
        let (outer, inner) = (folder.path().join("a"), folder.path().join("a/b"));
        std::fs::create_dir_all(&inner).unwrap();
        let file = inner.join("HEAD");
        std::fs::write(&file, "").unwrap();
        let name = |mode| {
            set_mode(&file, 0o000);
            set_mode(&inner, mode);
            set_mode(&outer, mode);
            let found = first_closed(&file, Access::Read);
            set_mode(&outer, 0o700);
            set_mode(&inner, 0o700);
            found
        };
        if user_id() != 0 {
            assert_eq!(name(0o000), Some((outer.clone(), Access::Execute)));
            assert_eq!(name(0o700), Some((file.clone(), Access::Read)));
            set_mode(&file, 0o600);
            assert_eq!(first_closed(&file, Access::Read), None);
        }
    }
}
