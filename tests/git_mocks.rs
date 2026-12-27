//! Test doubles for the git commands and core.
#![allow(dead_code, clippy::type_complexity)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use atelier::git::commands::hook::HookFs;
use atelier::git::core::git::{GitFailure, GitService, GitServiceFactory, OriginHeadWarmer};
use atelier::git::core::github::{GitHubService, OpenPr, RepoDefaultBranch, ReviewThreadsResult};
use atelier::git::core::installed_cli::InstalledCli;
use atelier::git::types::{DetectedBranch, Divergence, GitSpecialState};

type R<T> = Result<T, String>;

#[derive(Default)]
pub struct MockFs {
    files: RefCell<HashMap<String, String>>,
    writes: RefCell<usize>,
}

impl MockFs {
    pub fn new() -> Self {
        MockFs::default()
    }
    pub fn set(&self, path: &str, content: &str) {
        self.files
            .borrow_mut()
            .insert(path.to_string(), content.to_string());
    }
    pub fn get(&self, path: &str) -> Option<String> {
        self.files.borrow().get(path).cloned()
    }
    pub fn write_count(&self) -> usize {
        *self.writes.borrow()
    }
}

impl HookFs for MockFs {
    fn read(&self, path: &str) -> R<Option<String>> {
        Ok(self.get(path))
    }
    fn replace(&self, path: &str, before: Option<&str>, after: &str) -> R<()> {
        assert_eq!(self.get(path).as_deref(), before);
        *self.writes.borrow_mut() += 1;
        self.set(path, after);
        Ok(())
    }
}

pub struct MockGit {
    pub is_inside_work_tree: Box<dyn Fn() -> bool>,
    pub current_branch: Box<dyn Fn() -> String>,
    pub detect_default_branch: Box<dyn Fn() -> R<String>>,
    /// `(rebase, merge)`
    pub special_state_flags: Box<dyn Fn() -> (bool, bool)>,
    pub upstream_divergence: Box<dyn Fn() -> Option<Divergence>>,
}

impl Default for MockGit {
    fn default() -> Self {
        MockGit {
            is_inside_work_tree: Box::new(|| true),
            current_branch: Box::new(|| "main".to_string()),
            detect_default_branch: Box::new(|| Ok("main".to_string())),
            special_state_flags: Box::new(|| (false, false)),
            upstream_divergence: Box::new(|| None),
        }
    }
}

impl GitService for MockGit {
    fn detect_default_branch(&self) -> Result<Option<String>, GitFailure> {
        Ok((self.detect_default_branch)().ok())
    }
    fn is_inside_work_tree(&self) -> Result<bool, GitFailure> {
        Ok((self.is_inside_work_tree)())
    }
    fn get_special_state(&self) -> Result<GitSpecialState, GitFailure> {
        let (rebase, merge) = (self.special_state_flags)();
        Ok(GitSpecialState {
            rebase,
            merge,
            current_branch: (self.current_branch)(),
        })
    }
    fn upstream_divergence(&self) -> Option<Divergence> {
        (self.upstream_divergence)()
    }
}

/// Mockable `GitServiceFactory`: maps a repository root to a `MockGit` built on
/// demand. Asking for a root nobody registered panics, so a test fails when the
/// guard consults a repository it was not supposed to.
#[derive(Default)]
pub struct MockGitFactory {
    gits: HashMap<PathBuf, Box<dyn Fn() -> MockGit>>,
    requested: Rc<RefCell<Vec<PathBuf>>>,
}

impl MockGitFactory {
    pub fn new() -> Self {
        MockGitFactory::default()
    }
    /// Registers the git served for `root`.
    pub fn with(mut self, root: &Path, git: impl Fn() -> MockGit + 'static) -> Self {
        self.gits.insert(root.to_path_buf(), Box::new(git));
        self
    }
    /// Roots the guard asked for, in call order; stays readable after the
    /// factory is moved into a guard.
    pub fn requested(&self) -> Rc<RefCell<Vec<PathBuf>>> {
        self.requested.clone()
    }
}

impl GitServiceFactory for MockGitFactory {
    fn at(&self, root: &Path) -> Box<dyn GitService> {
        self.requested.borrow_mut().push(root.to_path_buf());
        match self.gits.get(root) {
            Some(build) => Box::new(build()),
            None => panic!("no git registered for root {}", root.display()),
        }
    }
}

pub struct MockGitHub {
    pub get_review_threads: Box<dyn Fn(i64) -> R<ReviewThreadsResult>>,
    pub detect_current_pr_number: Box<dyn Fn() -> R<Option<i64>>>,
    /// Raw `gh` stdout, or `None` for a non-zero exit.
    pub default_branch: Box<dyn Fn() -> Option<String>>,
}

impl Default for MockGitHub {
    fn default() -> Self {
        MockGitHub {
            get_review_threads: Box::new(|_| {
                Ok(ReviewThreadsResult {
                    pr_title: String::new(),
                    pr_url: String::new(),
                    threads: vec![],
                })
            }),
            detect_current_pr_number: Box::new(|| Ok(None)),
            default_branch: Box::new(|| None),
        }
    }
}

impl GitHubService for MockGitHub {
    fn get_review_threads(&self, pr_number: i64) -> R<ReviewThreadsResult> {
        (self.get_review_threads)(pr_number)
    }
    fn detect_current_pr_number(&self) -> R<Option<i64>> {
        (self.detect_current_pr_number)()
    }
}

impl OpenPr for MockGitHub {
    fn open_pr_number(&self) -> Option<i64> {
        (self.detect_current_pr_number)().ok().flatten()
    }
}

impl RepoDefaultBranch for MockGitHub {
    fn default_branch(&self) -> Option<DetectedBranch> {
        (self.default_branch)()
            .as_deref()
            .and_then(DetectedBranch::new)
    }
}

pub struct MockWarmer {
    pub warm_origin_head: Box<dyn Fn() -> bool>,
}

impl Default for MockWarmer {
    fn default() -> Self {
        MockWarmer {
            warm_origin_head: Box::new(|| true),
        }
    }
}

impl OriginHeadWarmer for MockWarmer {
    fn warm_origin_head(&self) -> bool {
        (self.warm_origin_head)()
    }
}

#[derive(Default)]
pub struct Recorder {
    pub calls: RefCell<Vec<String>>,
}

impl Recorder {
    pub fn push(&self, s: impl Into<String>) {
        self.calls.borrow_mut().push(s.into());
    }
    pub fn snapshot(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

pub struct MockInstalledCli(pub R<()>);

impl InstalledCli for MockInstalledCli {
    fn check(&self) -> R<()> {
        self.0.clone()
    }
}
