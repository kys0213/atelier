//! The git reads the guards and `session push-check` need.

use crate::git::core::repo_layout::{
    closed_part, nearest_repository, origin_head_problem, BrokenRef, Closed, OriginHeadProblem,
};
use crate::git::types::{Divergence, GitSpecialState};
use crate::shared::shell::{exec, ExecOptions, ExecResult};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The one repo mutation, kept off the read-only `GitService`.
pub trait OriginHeadWarmer {
    /// Fills the cached `refs/remotes/origin/HEAD`. Returns whether it succeeded.
    fn warm_origin_head(&self) -> bool;
}

/// git did not tell what the guards need to know about a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitFailure {
    /// It was not found, could not start, or was killed. Holds the reason.
    NotRun(String),
    /// It did not accept the arguments. Holds the first line of its error and
    /// what `git --version` said.
    BadUsage {
        error: String,
        version: Option<String>,
    },
    Refused(Box<Refusal>),
}

/// git ran and refused to work with `repository`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub error: String,
    pub repository: PathBuf,
    pub cause: RefusalCause,
}

/// What was found without git.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefusalCause {
    Closed(Closed),
    /// The value of the variable git took the repository from.
    GitDirVariable(String),
    /// A file with the default branch of `origin`, or with where that branch is.
    OriginHead(BrokenRef),
    Unknown,
}

pub trait GitService {
    /// Must not change the repository: it runs on every tool call.
    fn detect_default_branch(&self) -> Result<Option<String>, GitFailure>;
    /// `false` only when the folder is certainly outside any repository.
    fn is_inside_work_tree(&self) -> Result<bool, GitFailure>;
    fn get_special_state(&self) -> Result<GitSpecialState, GitFailure>;
    /// Drift against `@{upstream}`. `None` whenever the read cannot answer at
    /// all — no upstream configured, an empty repo, a detached HEAD, a
    /// directory outside any work tree. Absence is "unknown", never zero drift.
    fn upstream_divergence(&self) -> Option<Divergence>;
}

/// Builds a `GitService` anchored at a repository root, so the guard can judge
/// a write by the repository it lands in rather than only the project's.
pub trait GitServiceFactory {
    fn at(&self, root: &Path) -> Box<dyn GitService>;
}

pub struct RealGitServiceFactory;

impl GitServiceFactory for RealGitServiceFactory {
    fn at(&self, root: &Path) -> Box<dyn GitService> {
        Box::new(create_git_service(Some(root.to_string_lossy().to_string())))
    }
}

/// Parses `git rev-list --left-right --count <upstream>...HEAD` output — two
/// counts, left (behind) then right (ahead), separated by whitespace.
fn parse_divergence(raw: &str) -> Option<Divergence> {
    let mut fields = raw.split_whitespace();
    let behind = fields.next()?.parse().ok()?;
    let ahead = fields.next()?.parse().ok()?;
    Some(Divergence { behind, ahead })
}

pub struct RealGitService {
    cwd: Option<String>,
}

pub fn create_git_service(cwd: Option<String>) -> RealGitService {
    RealGitService { cwd }
}

/// What git ends with when it refuses to work, for example outside a repository.
const GIT_FATAL: i32 = 128;

/// What git ends with for an option it does not know.
const GIT_USAGE: i32 = 129;

/// git's answer when its search found nothing. A `.git` that leads nowhere gets
/// a different answer.
const NOTHING_FOUND: &str = "not a git repository (or any ";

/// What `exec` reports for a program that did not start or was killed.
const NO_EXIT_CODE: i32 = -1;

impl RealGitService {
    fn git(&self, args: &[&str]) -> ExecResult {
        let mut full = vec!["git"];
        full.extend_from_slice(args);
        // git translates its errors. gettext ignores LANGUAGE under LC_ALL=C.
        let english = HashMap::from([("LC_ALL".to_string(), "C".to_string())]);
        let options = ExecOptions {
            cwd: self.cwd.clone(),
            env: Some(english),
        };
        exec(&full, Some(&options))
    }

    /// The trimmed stdout of a command that cannot end with "no".
    fn read(&self, args: &[&str]) -> Result<String, GitFailure> {
        let result = self.git(args);
        match result.exit_code {
            0 => Ok(result.stdout),
            _ => Err(self.failure(result)),
        }
    }

    /// Like `read`, for commands that end with 1 when the ref does not exist.
    fn read_ref(&self, args: &[&str]) -> Result<Option<String>, GitFailure> {
        let result = self.git(args);
        match result.exit_code {
            0 => Ok(Some(result.stdout)),
            1 => Ok(None),
            _ => Err(self.failure(result)),
        }
    }

    fn failure(&self, result: ExecResult) -> GitFailure {
        match result.exit_code {
            GIT_FATAL => {
                let repository = self.repository().unwrap_or_else(|| self.folder());
                GitFailure::Refused(Box::new(Refusal {
                    cause: refusal_cause(&repository),
                    error: result.stderr,
                    repository,
                }))
            }
            GIT_USAGE => GitFailure::BadUsage {
                error: result.stderr.lines().next().unwrap_or_default().into(),
                version: self.version(),
            },
            _ => not_run(result),
        }
    }

    fn version(&self) -> Option<String> {
        let result = self.git(&["--version"]);
        let version = result.stdout.strip_prefix("git version ")?;
        (result.exit_code == 0).then(|| version.to_string())
    }

    /// The repository on disk, found without git.
    fn repository(&self) -> Option<PathBuf> {
        if git_dir_variable().is_some() {
            return Some(self.folder());
        }
        nearest_repository(&self.folder())
    }

    fn read_origin_head(&self) -> Result<Option<String>, GitFailure> {
        let head = self
            .read_ref(&["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"])
            .map_err(blame_origin_head)?;
        Ok(head
            .filter(|head| !head.is_empty())
            .map(|head| head.replace("refs/remotes/origin/", "")))
    }

    fn probe_common_default(&self) -> Result<Option<String>, GitFailure> {
        for name in ["main", "develop", "master"] {
            let remote = format!("refs/remotes/origin/{name}");
            let found = self.read_ref(&["show-ref", "--verify", "--quiet", &remote])?;
            if found.is_some() {
                return Ok(Some(name.to_string()));
            }
        }
        Ok(None)
    }

    fn folder(&self) -> PathBuf {
        match &self.cwd {
            Some(cwd) => PathBuf::from(cwd),
            None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        }
    }
}

fn git_dir_variable() -> Option<String> {
    std::env::var_os("GIT_DIR").map(|value| value.to_string_lossy().into())
}

fn refusal_cause(repository: &Path) -> RefusalCause {
    match git_dir_variable() {
        Some(value) => RefusalCause::GitDirVariable(value),
        None => closed_part(repository).map_or(RefusalCause::Unknown, RefusalCause::Closed),
    }
}

/// For a failed read of the default branch, which follows a read that worked.
fn blame_origin_head(mut failure: GitFailure) -> GitFailure {
    if let GitFailure::Refused(refusal) = &mut failure {
        if refusal.cause == RefusalCause::Unknown {
            refusal.cause = match origin_head_problem(&refusal.repository) {
                Some(OriginHeadProblem::Closed(closed)) => RefusalCause::Closed(closed),
                Some(OriginHeadProblem::Broken(file)) => RefusalCause::OriginHead(file),
                None => RefusalCause::Unknown,
            };
        }
    }
    failure
}

fn not_run(result: ExecResult) -> GitFailure {
    GitFailure::NotRun(match (result.exit_code, result.stderr.as_str()) {
        (NO_EXIT_CODE, "") => "git 이 신호를 받고 끝났습니다".to_string(),
        (NO_EXIT_CODE, stderr) => stderr.to_string(),
        (code, stderr) => format!("git 이 종료 코드 {code} 로 끝났습니다 {stderr}")
            .trim_end()
            .to_string(),
    })
}

impl OriginHeadWarmer for RealGitService {
    fn warm_origin_head(&self) -> bool {
        self.git(&["remote", "set-head", "origin", "--auto"])
            .exit_code
            == 0
    }
}

impl GitService for RealGitService {
    fn detect_default_branch(&self) -> Result<Option<String>, GitFailure> {
        match self.read_origin_head()? {
            Some(branch) => Ok(Some(branch)),
            None => self.probe_common_default(),
        }
    }

    fn is_inside_work_tree(&self) -> Result<bool, GitFailure> {
        // Starting a program in a missing folder fails like a missing program.
        if !self.folder().is_dir() {
            return Ok(false);
        }
        let question = ["rev-parse", "--is-inside-work-tree"];
        let result = self.git(&question);
        if result.exit_code == 0 {
            return Ok(true);
        }
        let Some(repository) = self.repository() else {
            return Ok(false);
        };
        // git stops its search at GIT_CEILING_DIRECTORIES and at another file
        // system, but not at the folder it starts in.
        let stopped_before = result.stderr.contains(NOTHING_FOUND)
            && create_git_service(Some(repository.to_string_lossy().into()))
                .git(&question)
                .exit_code
                == 0;
        if stopped_before {
            return Ok(false);
        }
        Err(self.failure(result))
    }

    fn get_special_state(&self) -> Result<GitSpecialState, GitFailure> {
        let git_dir = self.read(&["rev-parse", "--git-dir"])?;
        // git prints a git-dir relative to its own cwd.
        let git_dir = match &self.cwd {
            Some(cwd) => Path::new(cwd).join(git_dir),
            None => PathBuf::from(git_dir),
        };
        let holds = |name: &str| git_dir.join(name).exists();
        Ok(GitSpecialState {
            rebase: holds("rebase-merge") || holds("rebase-apply"),
            merge: holds("MERGE_HEAD"),
            current_branch: self.read(&["branch", "--show-current"])?,
        })
    }

    fn upstream_divergence(&self) -> Option<Divergence> {
        let result = self.git(&["rev-list", "--left-right", "--count", "@{upstream}...HEAD"]);
        if result.exit_code != 0 {
            return None;
        }
        parse_divergence(&result.stdout)
    }
}

#[cfg(test)]
mod tests {
    use super::parse_divergence;
    use crate::git::types::{DetectedBranch, Divergence};

    #[test]
    fn parses_behind_then_ahead() {
        assert_eq!(
            parse_divergence("2\t3\n"),
            Some(Divergence {
                behind: 2,
                ahead: 3
            })
        );
        assert_eq!(
            parse_divergence("0 0"),
            Some(Divergence {
                behind: 0,
                ahead: 0
            })
        );
    }

    #[test]
    fn rejects_incomplete_or_non_numeric_output() {
        assert_eq!(parse_divergence(""), None);
        assert_eq!(parse_divergence("3"), None);
        assert_eq!(parse_divergence("a\tb"), None);
    }

    #[test]
    fn detected_branch_rejects_empty_and_whitespace() {
        assert_eq!(DetectedBranch::new(""), None);
        assert_eq!(DetectedBranch::new("   "), None);
        assert_eq!(DetectedBranch::new("\n\t "), None);
    }

    #[test]
    fn detected_branch_trims() {
        assert_eq!(
            DetectedBranch::new("  main\n").map(|b| b.as_str().to_string()),
            Some("main".to_string())
        );
    }
}
