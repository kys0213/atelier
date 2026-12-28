pub mod check;
pub mod cli;
pub mod install;
pub mod restore;
pub mod uninstall;
pub mod update;

use crate::code_style::core::record::InstallRecord;
use crate::code_style::core::rule_fs::RuleTreeFs;
use crate::code_style::core::types::{
    rule_name, AppliedChange, ApplyAction, ApplyReport, CodeStylePaths, Group, InstalledError,
    RuleFinding, RuleStatus, Selection, RULE_EXT,
};
use crate::drift::core::artifact::BackupClock;
use crate::drift::core::types::ArtifactContent;
use crate::shared::text::escape_unprintable;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub struct CodeStyleDeps<'a> {
    pub fs: &'a dyn RuleTreeFs,
    pub clock: &'a dyn BackupClock,
}

struct JudgedRule {
    finding: RuleFinding,
    copy: String,
    fix: Fix,
}

/// What applying a judged rule does to its copy.
enum Fix {
    Keep,
    Install(String),
    Sync(String),
    Remove,
    /// Takes away the link to a rule, with a backup of the rule.
    UnlinkRule {
        target: String,
    },
    /// Takes away the link to a folder of rules, whatever is in there.
    UnlinkGroup {
        target: String,
    },
}

/// The plugin's sources and the project's install as one command sees them.
struct Workspace<'w> {
    deps: &'w CodeStyleDeps<'w>,
    paths: &'w CodeStylePaths,
    langs: BTreeSet<String>,
    apps: BTreeSet<String>,
    installed: BTreeSet<Group>,
    record: Option<InstallRecord>,
}

impl<'w> Workspace<'w> {
    fn load(deps: &'w CodeStyleDeps<'w>, paths: &'w CodeStylePaths) -> Result<Self, String> {
        for dir in [paths.source_root(), paths.source_dir(&Group::Base)] {
            if !deps.fs.is_dir(&dir) {
                return Err(format!("plugin source directory not found: {dir}"));
            }
        }
        let langs = subdirs(deps, &paths.lang_source_root())?;
        let apps = subdirs(deps, &paths.app_source_root())?;
        if let Some(name) = langs.intersection(&apps).next() {
            return Err(format!(
                "{name} is both a language and an app in the plugin sources"
            ));
        }
        let record = load_record(deps, paths)?;
        let installed = match &record {
            Some(record) => record.groups().into_iter().collect(),
            None => subdirs(deps, &paths.install_root())?
                .into_iter()
                .filter(|dir| dir != Group::Base.name())
                .map(|dir| {
                    let app = Group::App(dir.clone());
                    let is_app = apps.contains(&dir)
                        && !rule_files(deps, &paths.source_dir(&app))?
                            .is_disjoint(&entry_names(deps, &paths.install_dir(&app))?);
                    Ok(if is_app { app } else { Group::Lang(dir) })
                })
                .collect::<Result<_, String>>()?,
        };
        Ok(Workspace {
            deps,
            paths,
            langs,
            apps,
            installed,
            record,
        })
    }

    fn installed_langs(&self) -> BTreeSet<String> {
        self.installed
            .iter()
            .filter_map(|group| match group {
                Group::Lang(name) => Some(name.clone()),
                Group::Base | Group::App(_) => None,
            })
            .collect()
    }

    fn installed_apps(&self) -> BTreeSet<String> {
        self.installed
            .iter()
            .filter_map(|group| match group {
                Group::App(name) => Some(name.clone()),
                Group::Base | Group::Lang(_) => None,
            })
            .collect()
    }

    fn require_installed(&self) -> Result<(), InstalledError> {
        if self.installed_langs().is_empty() {
            return Err(InstalledError::NotInstalled {
                install_root: self.paths.install_root(),
            });
        }
        Ok(())
    }

    fn selected(&self, selection: &Selection) -> Result<BTreeSet<Group>, String> {
        let mut groups = BTreeSet::new();
        for lang in &selection.langs {
            if !self.langs.contains(lang) {
                return Err(format!(
                    "unknown language: {lang} — expected one of: {}",
                    join(&self.langs)
                ));
            }
            groups.insert(Group::Lang(lang.clone()));
        }
        for app in &selection.apps {
            if !self.apps.contains(app) {
                return Err(format!(
                    "unknown app: {app} — expected one of: {}",
                    join(&self.apps)
                ));
            }
            groups.insert(Group::App(app.clone()));
        }
        Ok(groups)
    }

    fn selected_or_installed(
        &self,
        selection: &Selection,
    ) -> Result<BTreeSet<Group>, InstalledError> {
        if selection.is_empty() {
            self.require_installed()?;
            Ok(self.installed.clone())
        } else {
            Ok(self.selected(selection)?)
        }
    }

    fn ships(&self, group: &Group) -> bool {
        match group {
            Group::Base => true,
            Group::Lang(name) => self.langs.contains(name),
            Group::App(name) => self.apps.contains(name),
        }
    }

    fn sources(&self, group: &Group) -> Result<BTreeSet<String>, String> {
        if !self.ships(group) {
            return Ok(BTreeSet::new());
        }
        rule_files(self.deps, &self.paths.source_dir(group))
    }

    /// The copies present, once every rule of `group` is known to be either
    /// readable or missing.
    fn copies(&self, group: &Group) -> Result<BTreeSet<String>, String> {
        self.require_readable_folder(group)?;
        let dir = self.paths.install_dir(group);
        if !self.deps.fs.is_dir(&dir) {
            return Ok(BTreeSet::new());
        }
        let sources = self.sources(group)?;
        for file in entry_names(self.deps, &dir)? {
            if self.knows(group, &file) || sources.contains(&file) {
                self.require_readable_rule(group, &file)?;
            }
        }
        rule_files(self.deps, &dir)
    }

    fn has_copy(&self, group: &Group, file: &str) -> Result<bool, String> {
        self.require_readable_folder(group)?;
        self.require_readable_rule(group, file)?;
        Ok(rule_files(self.deps, &self.paths.install_dir(group))?.contains(file))
    }

    fn require_readable_folder(&self, group: &Group) -> Result<(), String> {
        let dir = self.paths.install_dir(group);
        let Err(obstacle) = self.deps.fs.has_dir(&dir) else {
            return Ok(());
        };
        let name = group.name();
        let sources = self.sources(group)?;
        let once_gone = if sources.is_empty() {
            String::new()
        } else if sources.iter().any(|file| self.knows(group, file)) {
            format!(
                ": the rules of {name} on record then count as left out, \
                 and restore --rule brings each back"
            )
        } else {
            format!(": the rules of {name} then count as new, and install brings them in")
        };
        let link = self.deps.fs.link_target(&dir);
        let problem = obstacle.for_rules(&dir, link.as_deref(), &once_gone);
        Err(format!("cannot read the rules of {name}: {problem}"))
    }

    fn require_readable_rule(&self, group: &Group, file: &str) -> Result<(), String> {
        let copy = self.copy_path(group, file);
        let Err(obstacle) = self.deps.fs.has_file(&copy) else {
            return Ok(());
        };
        let rule = escape_unprintable(&format!("{}/{file}", group.name()));
        let once_gone = if !self.sources(group)?.contains(file) {
            String::new()
        } else if self.knows(group, file) {
            format!(": the rule then counts as left out, and restore --rule {rule} brings it back")
        } else {
            ": the rule then counts as new, and install brings it in".to_string()
        };
        let link = self.deps.fs.link_target(&copy);
        let problem = obstacle.for_rules(&copy, link.as_deref(), &once_gone);
        Err(format!("cannot read the rule {rule}: {problem}"))
    }

    fn copy_path(&self, group: &Group, file: &str) -> String {
        format!("{}/{file}", self.paths.install_dir(group))
    }

    fn knows(&self, group: &Group, file: &str) -> bool {
        self.record
            .as_ref()
            .is_some_and(|record| record.has_rule(group, file))
    }

    fn source_content(&self, group: &Group, file: &str) -> Result<String, String> {
        read_source(
            self.deps,
            &format!("{}/{file}", self.paths.source_dir(group)),
        )
    }

    fn judge(&self, groups: &BTreeSet<Group>) -> Result<Vec<JudgedRule>, String> {
        let mut judged = Vec::new();
        for group in groups {
            let sources = self.sources(group)?;
            let copies = self.copies(group)?;
            for file in sources.union(&copies) {
                let name = rule_name(group, file);
                let copy = self.copy_path(group, file);
                if !sources.contains(file) {
                    judged.push(JudgedRule {
                        finding: finding(name, RuleStatus::Orphaned, Some(copy.clone())),
                        copy,
                        fix: Fix::Remove,
                    });
                    continue;
                }
                let expected = self.source_content(group, file)?;
                let (finding, fix) = if !copies.contains(file) {
                    if self.knows(group, file) {
                        (finding(name, RuleStatus::Excluded, None), Fix::Keep)
                    } else {
                        (
                            finding(name, RuleStatus::New, Some(copy.clone())),
                            Fix::Install(expected),
                        )
                    }
                } else {
                    match self.deps.fs.read(&copy)? {
                        ArtifactContent::Utf8(current) if current == expected => {
                            (finding(name, RuleStatus::Ok, None), Fix::Keep)
                        }
                        ArtifactContent::Utf8(_) => (
                            finding(name, RuleStatus::Drifted, Some(copy.clone())),
                            Fix::Sync(expected),
                        ),
                        ArtifactContent::NonUtf8 => (
                            finding(
                                name,
                                RuleStatus::Drifted,
                                Some("not valid UTF-8".to_string()),
                            ),
                            Fix::Sync(expected),
                        ),
                    }
                };
                judged.push(JudgedRule { finding, copy, fix });
            }
        }
        Ok(judged)
    }

    fn removals(&self, groups: &BTreeSet<Group>) -> Result<Vec<JudgedRule>, String> {
        let mut judged = Vec::new();
        let mut remove = |name: String, copy: String, fix: Fix| {
            judged.push(JudgedRule {
                finding: finding(name, RuleStatus::Orphaned, Some(copy.clone())),
                copy,
                fix,
            });
        };
        for group in groups {
            let folder = self.paths.install_dir(group);
            let target = self.deps.fs.link_target(&folder);
            if let Some(target) = target.filter(|_| self.deps.fs.is_dir(&folder)) {
                let name = group.name().to_string();
                remove(name, folder, Fix::UnlinkGroup { target });
                continue;
            }
            for file in self.copies(group)? {
                let copy = self.copy_path(group, &file);
                let fix = match self.deps.fs.link_target(&copy) {
                    Some(target) => Fix::UnlinkRule { target },
                    None => Fix::Remove,
                };
                remove(rule_name(group, &file), copy, fix);
            }
        }
        Ok(judged)
    }

    /// The record to update: the stored one, or for an install made before
    /// records existed, one rebuilt from the copies present.
    fn base_record(&self) -> Result<InstallRecord, String> {
        if let Some(record) = &self.record {
            return Ok(record.clone());
        }
        let mut record = InstallRecord::default();
        if self.installed.is_empty() {
            return Ok(record);
        }
        for group in self.installed.iter().chain([&Group::Base]) {
            record.add(group);
            record.set_rules(
                group,
                rule_files(self.deps, &self.paths.install_dir(group))?,
            );
        }
        Ok(record)
    }

    fn save_record(&self, record: &InstallRecord) -> Result<(), String> {
        if self.record.as_ref() == Some(record) {
            return Ok(());
        }
        self.deps
            .fs
            .write_creating_parents(&self.paths.record_path(), &record.render())
    }

    fn remove_record(&self) -> Result<(), String> {
        if self.record.is_none() {
            return Ok(());
        }
        self.deps.fs.remove_file(&self.paths.record_path())
    }
}

fn sync(ws: &Workspace, groups: BTreeSet<Group>) -> Result<ApplyReport, String> {
    let groups = with_base(groups);
    let judged = ws.judge(&groups)?;

    let mut record = ws.base_record()?;
    for group in &groups {
        if ws.ships(group) {
            record.add(group);
            record.set_rules(group, ws.sources(group)?);
        } else {
            record.remove(group);
        }
    }

    let report = apply(ws.deps, judged)?;
    ws.save_record(&record)?;
    Ok(report)
}

fn with_base(mut groups: BTreeSet<Group>) -> BTreeSet<Group> {
    groups.insert(Group::Base);
    groups
}

fn finding(name: String, status: RuleStatus, detail: Option<String>) -> RuleFinding {
    RuleFinding {
        name,
        status,
        detail,
    }
}

fn join(items: &BTreeSet<String>) -> String {
    if items.is_empty() {
        return "none".to_string();
    }
    items.iter().cloned().collect::<Vec<_>>().join(", ")
}

fn load_record(
    deps: &CodeStyleDeps,
    paths: &CodeStylePaths,
) -> Result<Option<InstallRecord>, String> {
    let path = paths.record_path();
    let is_there = deps.fs.has_file(&path).map_err(|obstacle| {
        let problem = if deps.fs.is_dir(&paths.project_dir) {
            None
        } else {
            obstacle.for_project_dir()
        };
        format!(
            "cannot read the install record: {}",
            problem.unwrap_or_else(|| obstacle.for_record())
        )
    })?;
    if !is_there {
        return Ok(None);
    }
    let content = read_copy(deps, &path)?;
    InstallRecord::parse(&content)
        .map(Some)
        .map_err(|e| format!("{path}: {e}"))
}

/// Where `folder` really is, unless that is in the project.
fn outside_project(
    deps: &CodeStyleDeps,
    paths: &CodeStylePaths,
    folder: &str,
) -> Result<Option<PathBuf>, String> {
    let project = Path::new(&paths.project_dir);
    let real = deps.fs.real_path(folder)?;
    // macOS can give one folder two real paths, one of them below
    // /System/Volumes/Data.
    let is_inside = real.ancestors().any(|parent| {
        let below = real.strip_prefix(parent).unwrap_or(&real);
        deps.fs.is_same_folder(parent, project)
            && deps.fs.is_same_folder(&project.join(below), &real)
    });
    Ok((!is_inside).then_some(real))
}

fn subdirs(deps: &CodeStyleDeps, dir: &str) -> Result<BTreeSet<String>, String> {
    if !deps.fs.is_dir(dir) {
        return Ok(BTreeSet::new());
    }
    Ok(deps.fs.list_dir(dir)?.dirs.into_iter().collect())
}

fn rule_files(deps: &CodeStyleDeps, dir: &str) -> Result<BTreeSet<String>, String> {
    if !deps.fs.is_dir(dir) {
        return Ok(BTreeSet::new());
    }
    Ok(deps
        .fs
        .list_dir(dir)?
        .files
        .into_iter()
        .filter(|file| file.ends_with(RULE_EXT))
        .collect())
}

fn entry_names(deps: &CodeStyleDeps, dir: &str) -> Result<BTreeSet<String>, String> {
    let entries = deps.fs.list_dir(dir)?;
    Ok([entries.files, entries.dirs, entries.others]
        .into_iter()
        .flatten()
        .collect())
}

enum Job {
    Install {
        copy: String,
        content: String,
    },
    Sync {
        copy: String,
        current: String,
        content: String,
    },
    Remove {
        copy: String,
        current: String,
    },
    Unlink {
        copy: String,
        target: String,
        current: Option<String>,
    },
}

/// Reads every file it needs before the first write, so a refusal (non-UTF-8
/// copy) leaves the project untouched.
fn apply(deps: &CodeStyleDeps, judged: Vec<JudgedRule>) -> Result<ApplyReport, String> {
    let mut jobs = Vec::new();
    let mut report = ApplyReport::default();
    for JudgedRule { finding, copy, fix } in judged {
        match fix {
            Fix::Keep if finding.status == RuleStatus::Excluded => report.excluded += 1,
            Fix::Keep => report.unchanged += 1,
            Fix::Install(content) => jobs.push(Job::Install { copy, content }),
            Fix::Sync(content) => jobs.push(Job::Sync {
                current: read_copy(deps, &copy)?,
                content,
                copy,
            }),
            Fix::Remove => jobs.push(Job::Remove {
                current: read_copy(deps, &copy)?,
                copy,
            }),
            Fix::UnlinkRule { target } => jobs.push(Job::Unlink {
                current: Some(read_copy(deps, &copy)?),
                target,
                copy,
            }),
            Fix::UnlinkGroup { target } => jobs.push(Job::Unlink {
                current: None,
                target,
                copy,
            }),
        }
    }

    let stamp = deps.clock.backup_timestamp();
    for job in jobs {
        let change = match job {
            Job::Install { copy, content } => {
                deps.fs.write_creating_parents(&copy, &content)?;
                AppliedChange {
                    path: copy,
                    action: ApplyAction::Installed,
                }
            }
            Job::Sync {
                copy,
                current,
                content,
            } => {
                let backup = backup(deps, &copy, &current, &stamp)?;
                deps.fs.write(&copy, &content)?;
                AppliedChange {
                    path: copy,
                    action: ApplyAction::Synced { backup },
                }
            }
            Job::Remove { copy, current } => {
                let backup = backup(deps, &copy, &current, &stamp)?;
                deps.fs.remove_file(&copy)?;
                AppliedChange {
                    path: copy,
                    action: ApplyAction::Removed { backup },
                }
            }
            Job::Unlink {
                copy,
                target,
                current,
            } => {
                let backup = current
                    .map(|current| backup(deps, &copy, &current, &stamp))
                    .transpose()?;
                deps.fs.remove_file(&copy)?;
                AppliedChange {
                    path: copy,
                    action: ApplyAction::Unlinked { target, backup },
                }
            }
        };
        report.changes.push(change);
    }
    Ok(report)
}

fn backup(deps: &CodeStyleDeps, copy: &str, current: &str, stamp: &str) -> Result<String, String> {
    let backup_path = format!("{copy}.bak-{stamp}");
    deps.fs.write(&backup_path, current)?;
    Ok(backup_path)
}

fn read_source(deps: &CodeStyleDeps, path: &str) -> Result<String, String> {
    match deps.fs.read(path)? {
        ArtifactContent::Utf8(content) => Ok(content),
        ArtifactContent::NonUtf8 => Err(format!("plugin source file is not valid UTF-8: {path}")),
    }
}

/// Non-UTF-8 bytes cannot go through the `&str` write path, not even into a
/// backup, so such a copy is refused.
fn read_copy(deps: &CodeStyleDeps, path: &str) -> Result<String, String> {
    match deps.fs.read(path)? {
        ArtifactContent::Utf8(content) => Ok(content),
        ArtifactContent::NonUtf8 => Err(format!(
            "{path} is not valid UTF-8 — fix its encoding or remove it, then re-run"
        )),
    }
}
