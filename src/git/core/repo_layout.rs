use std::io::ErrorKind;
use std::path::{Path, PathBuf};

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
    let present = |path: PathBuf| match std::fs::symlink_metadata(path) {
        Ok(_) => true,
        Err(e) => !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory),
    };
    let is_bare = |dir: &Path| {
        ["HEAD", "objects", "refs"]
            .iter()
            .all(|name| present(dir.join(name)))
    };
    let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    folder
        .ancestors()
        .find(|dir| present(dir.join(".git")) || is_bare(dir))
        .map(Path::to_path_buf)
}

pub(crate) fn is_under(base: &Path, path: &Path) -> bool {
    path.strip_prefix(base)
        .is_ok_and(|rel| !rel.starts_with(".."))
}

/// The git common directory of the repository checked out at `root`, read from
/// plain files: `.git/` itself for a main checkout, the `commondir` (or the
/// `<common>/worktrees/<name>` layout) behind a linked worktree's `.git` file.
fn common_git_dir(root: &Path) -> Option<PathBuf> {
    let canonical = |p: PathBuf| std::fs::canonicalize(&p).unwrap_or(p);
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        return Some(canonical(dot_git));
    }
    let text = std::fs::read_to_string(&dot_git).ok()?;
    let gitdir = text
        .lines()
        .find_map(|line| line.strip_prefix("gitdir:"))?
        .trim();
    let gitdir = resolve_against(root, gitdir);
    let common = match std::fs::read_to_string(gitdir.join("commondir")) {
        Ok(rel) => resolve_against(&gitdir, rel.trim()),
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

pub(crate) fn same_repository(root: &Path, project_root: Option<&Path>) -> bool {
    let Some(project_root) = project_root else {
        return false;
    };
    match (common_git_dir(root), common_git_dir(project_root)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}
