pub mod check;
pub mod cli;
pub mod install;
pub mod restore;
pub mod uninstall;
pub mod update;

use crate::code_style::core::obstacle::Obstacle;
use crate::code_style::core::record::InstallRecord;
use crate::code_style::core::rule_fs::{DirEntries, RuleTreeFs};
use crate::code_style::core::rule_source::{has_source_dir, list_source_dir};
use crate::code_style::core::types::{
    outside_note, rule_name, AppliedChange, ApplyAction, ApplyReport, ChangedRecord,
    CodeStylePaths, Group, InstalledError, KeptRule, RuleFinding, RuleStatus, Selection,
    APP_SOURCE_DIR, LANG_SOURCE_DIR, RULE_EXT, SOURCE_ROOT_REL,
};
use crate::drift::core::artifact::{back_up, BackupClock};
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
    /// Leaves an orphaned rule outside the project; `note` says why.
    LeaveOutside {
        note: String,
    },
    Unlink {
        target: String,
    },
    UnlinkWithBackup {
        target: String,
    },
}

struct LinkOut {
    target: String,
    real: PathBuf,
}

struct Original {
    content: String,
    outside: Option<String>,
}

/// The plugin's sources and the project's install as one command sees them.
struct Workspace<'w> {
    deps: &'w CodeStyleDeps<'w>,
    paths: &'w CodeStylePaths,
    langs: BTreeSet<String>,
    apps: BTreeSet<String>,
    installed: BTreeSet<Group>,
    stored_record: Option<InstallRecord>,
    record: Option<InstallRecord>,
}

impl<'w> Workspace<'w> {
    fn load(deps: &'w CodeStyleDeps<'w>, paths: &'w CodeStylePaths) -> Result<Self, String> {
        for dir in [SOURCE_ROOT_REL.to_string(), Group::Base.source_dir_rel()] {
            if !has_source_dir(&paths.source, deps.fs, &dir) {
                return Err(format!(
                    "plugin source directory not found: {}",
                    paths.source.locate(&dir)
                ));
            }
        }
        let langs = shipped_names(deps, paths, LANG_SOURCE_DIR)?;
        let apps = shipped_names(deps, paths, APP_SOURCE_DIR)?;
        if let Some(name) = langs.intersection(&apps).next() {
            return Err(format!(
                "{name} is both a language and an app in the plugin sources"
            ));
        }
        let stored_record = load_record(deps, paths)?;
        let record = stored_record
            .clone()
            .map(|record| with_apps_out_of_the_langs(deps, paths, record, &apps))
            .transpose()?;
        let installed = match &record {
            Some(record) => record.groups().into_iter().collect(),
            None => installed_by_its_rules(deps, paths, &apps)?,
        };
        Ok(Workspace {
            deps,
            paths,
            langs,
            apps,
            installed,
            stored_record,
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
        shipped_rules(self.deps, self.paths, group)
    }

    /// The copies present, to judge against the plugin.
    fn copies(&self, group: &Group) -> Result<BTreeSet<String>, String> {
        let sources = self.sources(group)?;
        self.copies_when_readable(group, |file| {
            Ok(sources.contains(file) || !self.deps.fs.exists(&self.copy_path(group, file)))
        })
    }

    fn copies_to_remove(&self, group: &Group) -> Result<BTreeSet<String>, String> {
        self.copies_when_readable(group, |file| Ok(!self.is_file_outside(group, file)?))
    }

    /// The copies present, once every rule of `group` is known to be either
    /// readable or missing. `is_read` tells which ones the command reads.
    fn copies_when_readable(
        &self,
        group: &Group,
        is_read: impl Fn(&str) -> Result<bool, String>,
    ) -> Result<BTreeSet<String>, String> {
        self.require_readable_folder(group)?;
        let dir = self.paths.install_dir(group);
        if !self.deps.fs.is_dir(&dir) {
            return Ok(BTreeSet::new());
        }
        let sources = self.sources(group)?;
        for file in entry_names(self.deps, &dir)? {
            let is_rule = self.knows(group, &file) || sources.contains(&file);
            if is_rule && is_read(&file)? {
                self.require_readable_rule(group, &file)?;
            }
        }
        rule_files(self.deps, &dir)
    }

    fn is_file_outside(&self, group: &Group, file: &str) -> Result<bool, String> {
        let copy = self.copy_path(group, file);
        Ok(self.deps.fs.exists(&copy) && outside_project(self.deps, self.paths, &copy)?.is_some())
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
        let problem = if obstacle.is_missing_file() && self.leads_out_to_another_name(&copy)? {
            obstacle.for_misnamed_rule(file, &once_gone)
        } else {
            let link = self.deps.fs.link_target(&copy);
            obstacle.for_rules(&copy, link.as_deref(), &once_gone)
        };
        Err(format!("cannot read the rule {rule}: {problem}"))
    }

    fn leads_out_to_another_name(&self, copy: &str) -> Result<bool, String> {
        let real = self.deps.fs.written_path(copy)?;
        Ok(real.file_name() != Path::new(copy).file_name() && self.is_outside(&real)?)
    }

    /// Whether a file, or a missing one that would be made, is not in the project.
    fn is_outside(&self, real: &Path) -> Result<bool, String> {
        let project = self.deps.fs.real_path(&self.paths.project_dir)?;
        let is_there = self.deps.fs.exists(&real.to_string_lossy());
        let known = real.parent().filter(|_| !is_there).unwrap_or(real);
        Ok(!is_in(self.deps, &project, known))
    }

    fn folder_outside(&self, group: &Group) -> Result<Option<PathBuf>, String> {
        outside_project(self.deps, self.paths, &self.paths.install_dir(group))
    }

    fn link_out(&self, copy: &str) -> Result<Option<LinkOut>, String> {
        let Some(target) = self.deps.fs.link_target(copy) else {
            return Ok(None);
        };
        let real = outside_project(self.deps, self.paths, copy)?;
        Ok(real.map(|real| LinkOut { target, real }))
    }

    fn original(&self, copy: &str) -> Result<Original, String> {
        let content = read_copy(self.deps, copy)?;
        let real = self.link_out(copy)?.map(|link| link.real.into_os_string());
        let outside = real.map(|real| real.into_string()).transpose();
        let outside = outside.map_err(|real| {
            escape_unprintable(&format!(
                "nothing was changed: {copy} leads to {}, which is not valid UTF-8 — \
                 rename it, then re-run",
                real.to_string_lossy()
            ))
        })?;
        Ok(Original { content, outside })
    }

    /// The rules the plugin has for any group that installs into `folder`.
    fn shipped_into(&self, folder: &Path) -> Result<BTreeSet<String>, String> {
        let langs = self.langs.iter().cloned().map(Group::Lang);
        let apps = self.apps.iter().cloned().map(Group::App);
        let mut shipped = BTreeSet::new();
        for group in langs.chain(apps).chain([Group::Base]) {
            let real = self.deps.fs.real_path(&self.paths.install_dir(&group));
            if real.is_ok_and(|real| real == folder) {
                shipped.extend(self.sources(&group)?);
            }
        }
        Ok(shipped)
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
        self.paths
            .source
            .read(self.deps.fs, &format!("{}/{file}", group.source_dir_rel()))
    }

    fn judge(&self, groups: &BTreeSet<Group>) -> Result<Vec<JudgedRule>, String> {
        let mut judged = Vec::new();
        for group in groups {
            let sources = self.sources(group)?;
            let copies = self.copies(group)?;
            let outside = if copies.is_subset(&sources) {
                None
            } else {
                self.folder_outside(group)?
            };
            let shipped = match &outside {
                Some(folder) => self.shipped_into(folder)?,
                None => BTreeSet::new(),
            };
            for file in sources.union(&copies) {
                let name = rule_name(group, file);
                let copy = self.copy_path(group, file);
                if !sources.contains(file) {
                    let (detail, fix) = match &outside {
                        Some(folder) => {
                            let real = folder.join(file).to_string_lossy().into_owned();
                            let note = outside_note(&real, shipped.contains(file));
                            (format!("{copy} — {note}"), Fix::LeaveOutside { note })
                        }
                        None => {
                            let fix = match self.link_out(&copy)? {
                                Some(link) => Fix::Unlink {
                                    target: link.target,
                                },
                                None => Fix::Remove,
                            };
                            (copy.clone(), fix)
                        }
                    };
                    judged.push(JudgedRule {
                        finding: finding(name, RuleStatus::Orphaned, Some(detail)),
                        copy,
                        fix,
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
                remove(name, folder, Fix::Unlink { target });
                continue;
            }
            for file in self.copies_to_remove(group)? {
                let copy = self.copy_path(group, &file);
                let fix = match (self.link_out(&copy)?, self.deps.fs.link_target(&copy)) {
                    (Some(LinkOut { target, .. }), _) => Fix::Unlink { target },
                    (None, Some(target)) => Fix::UnlinkWithBackup { target },
                    (None, None) => Fix::Remove,
                };
                remove(rule_name(group, &file), copy, fix);
            }
        }
        Ok(judged)
    }

    /// Refuses a rule that is a link out of the project to anything but a file
    /// with the name of the rule. Orphaned rules are not written.
    fn require_links_to_the_same_rule(&self, judged: &[JudgedRule]) -> Result<(), String> {
        let fs = self.deps.fs;
        for JudgedRule { finding, copy, .. } in judged {
            if finding.status == RuleStatus::Orphaned || fs.link_target(copy).is_none() {
                continue;
            }
            let name = Path::new(copy).file_name().unwrap_or_default();
            let (problem, advice) = match fs.written_path(copy) {
                Err(e) => (format!("that cannot be followed ({e})"), "fix it"),
                Ok(real) => {
                    let shown = real.to_string_lossy();
                    let wrong = if !self.is_outside(&real)? {
                        continue;
                    } else if real.file_name() != Some(name) {
                        format!("is not named {}", name.to_string_lossy())
                    } else if !fs.exists(&shown) {
                        "is not a file".to_string()
                    } else {
                        continue;
                    };
                    (
                        format!("to {shown}, which is outside the project and {wrong}"),
                        "point it to a file with the name of the rule",
                    )
                }
            };
            return Err(escape_unprintable(&format!(
                "nothing was changed: {copy} is a symbolic link {problem}. \
                 Remove the link or {advice}, then re-run"
            )));
        }
        Ok(())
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

    fn changes_record(&self, record: &InstallRecord) -> bool {
        self.stored_record.as_ref() != Some(record)
    }

    /// The file outside the project that saving `record` changes, when the
    /// path of the record is a link to it.
    fn record_to_change_outside(&self, record: &InstallRecord) -> Result<Option<Original>, String> {
        let path = self.paths.record_path();
        if !self.changes_record(record) || self.link_out(&path)?.is_none() {
            return Ok(None);
        }
        self.original(&path).map(Some)
    }

    fn back_up_record(
        &self,
        record: &InstallRecord,
        stamp: &str,
    ) -> Result<Option<ChangedRecord>, String> {
        let Some(Original {
            content,
            outside: Some(real),
        }) = self.record_to_change_outside(record)?
        else {
            return Ok(None);
        };
        Ok(Some(ChangedRecord {
            path: self.paths.record_path(),
            backup: back_up(self.deps.fs, &real, &content, stamp)?,
        }))
    }

    fn save_record(&self, record: &InstallRecord) -> Result<(), String> {
        if !self.changes_record(record) {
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
    ws.require_links_to_the_same_rule(&judged)?;

    let mut record = ws.base_record()?;
    for group in &groups {
        if ws.ships(group) {
            record.add(group);
            record.set_rules(group, ws.sources(group)?);
        } else if ws.copies(group)?.is_empty() || ws.folder_outside(group)?.is_none() {
            record.remove(group);
        }
    }

    apply(ws, judged, Some(&record))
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

fn with_apps_out_of_the_langs(
    deps: &CodeStyleDeps,
    paths: &CodeStylePaths,
    mut record: InstallRecord,
    apps: &BTreeSet<String>,
) -> Result<InstallRecord, String> {
    let misplaced: Vec<String> = record.langs().intersection(apps).cloned().collect();
    for name in misplaced {
        let app = Group::App(name.clone());
        if record.has_rules(&app) || may_have_a_shipped_rule(deps, paths, &app)? {
            record.add(&app);
        } else if record.apps().contains(&name)
            || !counts_as_a_language(deps, &paths.install_dir(&app))?
        {
            record.drop_lang(&name);
        }
    }
    Ok(record)
}

fn installed_by_its_rules(
    deps: &CodeStyleDeps,
    paths: &CodeStylePaths,
    apps: &BTreeSet<String>,
) -> Result<BTreeSet<Group>, String> {
    let mut installed = BTreeSet::new();
    for name in subdirs(deps, &paths.install_root())? {
        if name == Group::Base.name() {
            continue;
        }
        let app = Group::App(name.clone());
        let lang = Group::Lang(name.clone());
        if apps.contains(&name) && may_have_a_shipped_rule(deps, paths, &app)? {
            installed.insert(app);
        } else if counts_as_a_language(deps, &paths.install_dir(&lang))? {
            installed.insert(lang);
        }
    }
    Ok(installed)
}

fn counts_as_a_language(deps: &CodeStyleDeps, folder: &str) -> Result<bool, String> {
    let is_link = deps.fs.link_target(folder).is_some();
    Ok(is_link
        || entries_when_readable(deps, folder)?
            .is_none_or(|entries| entries.iter().any(|name| name.ends_with(RULE_EXT))))
}

fn may_have_a_shipped_rule(
    deps: &CodeStyleDeps,
    paths: &CodeStylePaths,
    group: &Group,
) -> Result<bool, String> {
    Ok(finds_a_shipped_rule(deps, paths, group)?.unwrap_or(true))
}

/// `None` when the folder of `group` cannot be looked into.
fn finds_a_shipped_rule(
    deps: &CodeStyleDeps,
    paths: &CodeStylePaths,
    group: &Group,
) -> Result<Option<bool>, String> {
    let sources = shipped_rules(deps, paths, group)?;
    let entries = entries_when_readable(deps, &paths.install_dir(group))?;
    Ok(entries.map(|entries| !entries.is_disjoint(&sources)))
}

/// The names in `folder`, none when it is missing. `None` when it cannot be
/// looked into.
fn entries_when_readable(
    deps: &CodeStyleDeps,
    folder: &str,
) -> Result<Option<BTreeSet<String>>, String> {
    match deps.fs.has_dir(folder) {
        Ok(true) => entry_names(deps, folder).map(Some),
        Ok(false) => Ok(Some(BTreeSet::new())),
        Err(_) => Ok(None),
    }
}

/// Where `path` really is, unless that is in the project.
fn outside_project(
    deps: &CodeStyleDeps,
    paths: &CodeStylePaths,
    path: &str,
) -> Result<Option<PathBuf>, String> {
    let project = deps.fs.real_path(&paths.project_dir)?;
    let real = deps.fs.real_path(path)?;
    Ok((!is_in(deps, &project, &real)).then_some(real))
}

/// Whether `real` is `project` or below it. Both have every symbolic link on
/// them followed.
fn is_in(deps: &CodeStyleDeps, project: &Path, real: &Path) -> bool {
    usual_path(deps, real).starts_with(usual_path(deps, project))
}

/// `real` as it is usually written. macOS shows what is on its data volume
/// both there and below `/`, and following links keeps either way to write it.
/// A link at the usual path is not the same place, though it leads to one.
fn usual_path(deps: &CodeStyleDeps, real: &Path) -> PathBuf {
    const DATA_VOLUME: &str = "/System/Volumes/Data";
    let below = real.strip_prefix(DATA_VOLUME).ok();
    let usual = below
        .filter(|_| cfg!(target_os = "macos"))
        .map(|below| Path::new("/").join(below));
    usual
        .filter(|usual| has_no_link(deps, usual) && deps.fs.is_same_entry(usual, real))
        .unwrap_or_else(|| real.to_path_buf())
}

fn has_no_link(deps: &CodeStyleDeps, path: &Path) -> bool {
    path.to_str()
        .is_some_and(|text| deps.fs.real_path(text).is_ok_and(|real| real == path))
}

/// The languages or the apps the plugin has rules for, by the folder that
/// holds one folder for each.
fn shipped_names(
    deps: &CodeStyleDeps,
    paths: &CodeStylePaths,
    kind: &str,
) -> Result<BTreeSet<String>, String> {
    let entries = list_source_dir(&paths.source, deps.fs, &format!("{SOURCE_ROOT_REL}/{kind}"))?;
    Ok(entries.dirs.into_iter().collect())
}

fn shipped_rules(
    deps: &CodeStyleDeps,
    paths: &CodeStylePaths,
    group: &Group,
) -> Result<BTreeSet<String>, String> {
    list_source_dir(&paths.source, deps.fs, &group.source_dir_rel()).map(rules_among)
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
    deps.fs.list_dir(dir).map(rules_among)
}

fn rules_among(entries: DirEntries) -> BTreeSet<String> {
    let files = entries.files.into_iter();
    files.filter(|file| file.ends_with(RULE_EXT)).collect()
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
        /// What is in the way, unless an earlier job removes it.
        original: Option<Original>,
        content: String,
    },
    Sync {
        copy: String,
        original: Original,
        content: String,
        backup: Option<String>,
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
/// copy) leaves the project untouched. Without a `record`, the one in the
/// project is removed.
fn apply(
    ws: &Workspace,
    judged: Vec<JudgedRule>,
    record: Option<&InstallRecord>,
) -> Result<ApplyReport, String> {
    let deps = ws.deps;
    let mut jobs = Vec::new();
    let mut report = ApplyReport::default();
    for JudgedRule { finding, copy, fix } in judged {
        match fix {
            Fix::Keep if finding.status == RuleStatus::Excluded => report.excluded += 1,
            Fix::Keep => report.unchanged += 1,
            Fix::Install(content) => {
                let original = if has_file_to_replace(deps, &finding.name, &copy)? {
                    Some(ws.original(&copy)?)
                } else {
                    None
                };
                jobs.push(Job::Install {
                    copy,
                    original,
                    content,
                });
            }
            Fix::Sync(content) => jobs.push(Job::Sync {
                original: ws.original(&copy)?,
                content,
                copy,
                backup: None,
            }),
            Fix::Remove => jobs.push(Job::Remove {
                current: read_copy(deps, &copy)?,
                copy,
            }),
            Fix::LeaveOutside { note } => report.kept.push(KeptRule { path: copy, note }),
            Fix::UnlinkWithBackup { target } => jobs.push(Job::Unlink {
                current: Some(read_copy(deps, &copy)?),
                target,
                copy,
            }),
            Fix::Unlink { target } => jobs.push(Job::Unlink {
                current: None,
                target,
                copy,
            }),
        }
    }

    let written_under_another_name = |rule: &KeptRule| {
        jobs.iter().any(|job| match job {
            Job::Install {
                copy,
                original: Some(_),
                ..
            } => is_same_name_in_another_case(deps, Path::new(copy), Path::new(&rule.path)),
            _ => false,
        })
    };
    report.kept.retain(|rule| !written_under_another_name(rule));

    let stamp = deps.clock.backup_timestamp();
    if let Some(record) = record {
        report.record = ws.back_up_record(record, &stamp)?;
    }
    for job in &mut jobs {
        if let Job::Sync {
            original:
                Original {
                    content,
                    outside: Some(real),
                },
            backup: made,
            ..
        } = job
        {
            *made = Some(back_up(deps.fs, real, content, &stamp)?);
        }
    }
    for job in jobs {
        let change = match job {
            Job::Install {
                copy,
                original,
                content,
            } => {
                let action = match original.filter(|_| deps.fs.exists(&copy)) {
                    Some(Original {
                        content: current,
                        outside,
                    }) => ApplyAction::Synced {
                        backup: back_up(
                            deps.fs,
                            &outside.unwrap_or(copy.clone()),
                            &current,
                            &stamp,
                        )?,
                    },
                    None => ApplyAction::Installed,
                };
                deps.fs.write_creating_parents(&copy, &content)?;
                AppliedChange { path: copy, action }
            }
            Job::Sync {
                copy,
                original,
                content,
                backup: made,
            } => {
                let backup = match made {
                    Some(backup) => backup,
                    None => back_up(deps.fs, &copy, &original.content, &stamp)?,
                };
                deps.fs.write(&copy, &content)?;
                AppliedChange {
                    path: copy,
                    action: ApplyAction::Synced { backup },
                }
            }
            Job::Remove { copy, current } => {
                let backup = back_up(deps.fs, &copy, &current, &stamp)?;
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
                    .map(|current| back_up(deps.fs, &copy, &current, &stamp))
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
    match record {
        Some(record) => ws.save_record(record)?,
        None => ws.remove_record()?,
    }
    Ok(report)
}

/// Whether writing the rule to `copy` replaces a file. Anything else there is
/// an error, except a broken link, which the rule is written through.
fn has_file_to_replace(deps: &CodeStyleDeps, rule: &str, copy: &str) -> Result<bool, String> {
    match deps.fs.has_file(copy) {
        Ok(is_there) => Ok(is_there),
        Err(Obstacle::BrokenLink { .. }) => Ok(false),
        Err(obstacle) => {
            let link = deps.fs.link_target(copy);
            let once_gone = ": the rule then counts as new, and install brings it in";
            let problem = obstacle.for_rules(copy, link.as_deref(), once_gone);
            Err(format!("cannot read the rule {rule}: {problem}"))
        }
    }
}

/// Whether both paths are one file on a volume that ignores the case of names.
/// Two names for one file, such as a hard link, are not.
fn is_same_name_in_another_case(deps: &CodeStyleDeps, a: &Path, b: &Path) -> bool {
    let name = |path: &Path| Some(path.file_name()?.to_str()?.to_lowercase());
    name(a) == name(b) && deps.fs.is_same_entry(a, b)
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
