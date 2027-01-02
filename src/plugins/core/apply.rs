//! Carrying out a plan. It can stop after any step: running the same command
//! again goes on from what is there.

use crate::drift::core::artifact::BackupClock;
use crate::plugins::core::claude::write_folder;
use crate::plugins::core::folder::{other_folders, PlacedFolder, PluginFiles};
use crate::plugins::core::layout::Layout;
use crate::plugins::core::plan::{Edit, FolderChange, Plan};
use crate::plugins::core::record::{self, Moved, Record};
use crate::plugins::core::state::{made_by_others, Link};
use crate::shared::access::{check_change, Change};
use crate::shared::backup::{back_up, write_as_private_as};
use crate::shared::replace::{create_file, replace_file, sibling};
use crate::shared::store::Document;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

/// In the name of a folder that was not placed or removed as a whole.
const UNFINISHED: &str = ".new-";

/// Every write of the commands.
pub trait Disk {
    /// Keeps `content`, read from `file`, beside the real file. Fails when the
    /// file cannot be written.
    fn back_up(&self, file: &Path, content: &str) -> Result<PathBuf, String>;
    /// Fails without writing when the file no longer holds `before`.
    fn replace(&self, file: &Path, before: Option<&str>, after: &str) -> Result<(), String>;
    /// Makes the file with the permissions of `like`. Fails when it is there.
    fn create(&self, file: &Path, like: &Path, content: &str) -> Result<(), String>;
    /// Fails without removing when the file no longer holds `before`.
    fn remove_file(&self, file: &Path, before: &str) -> Result<(), String>;
    /// Nothing is at `folder` until it has every file.
    fn place_folder(&self, folder: &Path, files: &PluginFiles) -> Result<(), String>;
    fn remove_folder(&self, folder: &Path) -> Result<(), String>;
    /// Makes `link` lead to `target`, in place of a link that is there.
    fn point(&self, link: &Path, target: &Path) -> Result<(), String>;
    fn remove_link(&self, link: &Path) -> Result<(), String>;
    /// It stays while something is in it.
    fn remove_empty_folder(&self, folder: &Path);
    fn save(&self, record: Option<&Record>) -> Result<(), String>;
}

pub struct RealDisk<'a> {
    pub document: &'a Document,
    pub clock: &'a dyn BackupClock,
}

fn is_unfinished(folder: &Path) -> bool {
    let name = folder.file_name().unwrap_or_default();
    name.to_string_lossy().contains(UNFINISHED)
}

fn told(path: &Path) -> impl Fn(io::Error) -> String + '_ {
    move |error| format!("{}: {error}", path.display())
}

impl Disk for RealDisk<'_> {
    fn back_up(&self, file: &Path, content: &str) -> Result<PathBuf, String> {
        let real = fs::canonicalize(file).map_err(told(file))?;
        // A rename does not need write permission on the file it replaces.
        let opened = OpenOptions::new().write(true).open(&real);
        opened.map_err(told(file))?;
        back_up(&real, &self.clock.backup_timestamp(), |backup| {
            write_as_private_as(&real, backup, content.as_bytes()).map_err(told(backup))
        })
    }

    fn replace(&self, file: &Path, before: Option<&str>, after: &str) -> Result<(), String> {
        replace_file(file, before, after).map_err(|error| error.to_string())
    }

    fn create(&self, file: &Path, like: &Path, content: &str) -> Result<(), String> {
        create_file(file, like, content).map_err(|error| error.to_string())
    }

    fn remove_file(&self, file: &Path, before: &str) -> Result<(), String> {
        if fs::read_to_string(file).map_err(told(file))? != before {
            return Err(format!(
                "{}: 지우는 사이에 다른 프로그램이 파일을 바꿔서 지우지 않았습니다",
                file.display()
            ));
        }
        fs::remove_file(file).map_err(told(file))
    }

    fn place_folder(&self, folder: &Path, files: &PluginFiles) -> Result<(), String> {
        let staged = sibling(folder, &format!("{UNFINISHED}{}", std::process::id()));
        if let Some(own) = folder.parent() {
            fs::create_dir_all(own).map_err(told(own))?;
        }
        let placed = write_folder(&staged, files).and_then(|()| fs::rename(&staged, folder));
        if placed.is_err() {
            let _ = fs::remove_dir_all(&staged);
        }
        placed.map_err(told(folder))
    }

    fn remove_folder(&self, folder: &Path) -> Result<(), String> {
        if is_unfinished(folder) {
            return fs::remove_dir_all(folder).map_err(told(folder));
        }
        // A part of it would look like something that the user changed.
        let unfinished = sibling(folder, &format!("{UNFINISHED}{}", std::process::id()));
        fs::rename(folder, &unfinished).map_err(told(folder))?;
        fs::remove_dir_all(&unfinished).map_err(told(&unfinished))
    }

    fn point(&self, link: &Path, target: &Path) -> Result<(), String> {
        if let Some(folder) = link.parent() {
            fs::create_dir_all(folder).map_err(told(folder))?;
        }
        let staged = sibling(link, &format!(".atelier-tmp-{}", std::process::id()));
        let _ = fs::remove_file(&staged);
        let pointed = symlink(target, &staged).and_then(|()| fs::rename(&staged, link));
        if pointed.is_err() {
            let _ = fs::remove_file(&staged);
        }
        pointed.map_err(told(link))
    }

    fn remove_link(&self, link: &Path) -> Result<(), String> {
        match fs::remove_file(link) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(told(link)(error)),
            _ => Ok(()),
        }
    }

    fn remove_empty_folder(&self, folder: &Path) {
        let _ = fs::remove_dir(folder);
    }

    fn save(&self, record: Option<&Record>) -> Result<(), String> {
        record::save(self.document, record).map_err(|error| error.to_string())
    }
}

/// The files that permissions keep from being changed by `record`'s migration,
/// and why.
pub fn denied(edits: &[Edit], record: &Record) -> Vec<String> {
    let changed = edits.iter().filter(|edit| edit.is_change());
    changed
        .filter_map(|edit| {
            let is_only_removed = edit.after.is_none() && lacking(edit, record).is_none();
            let checked = match is_only_removed {
                true => check_change(&edit.path, Change::Remove),
                false => check_writable(&edit.path),
            };
            let why = checked.err()?;
            Some(format!("{}: 바꿀 수 없습니다 ({why})", edit.path.display()))
        })
        .collect()
}

/// The block or the rule that the migration has to keep before the change.
fn lacking(edit: &Edit, record: &Record) -> Option<&'static str> {
    let moved = record.moved.as_ref()?;
    let name = edit.wrote.rule_name();
    name.filter(|name| moved.needs_backup(name))
}

/// A backup and a new version are made beside the real file.
fn check_writable(path: &Path) -> io::Result<()> {
    let real = match fs::canonicalize(path) {
        Ok(real) => {
            check_change(&real, Change::Write)?;
            real
        }
        Err(_) => path.to_path_buf(),
    };
    let folder = real.ancestors().skip(1).find(|folder| folder.is_dir());
    folder.map_or(Ok(()), |folder| check_change(folder, Change::AddFiles))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub backups: Vec<PathBuf>,
    /// Folders that stay because the user changed them.
    pub kept_folders: Vec<PathBuf>,
}

pub struct Applier<'a> {
    pub layout: &'a Layout,
    pub disk: &'a dyn Disk,
}

impl Applier<'_> {
    /// `record` is the one before the command, or a new one.
    pub fn install(&self, plan: Plan, mut record: Record) -> Result<Done, String> {
        self.place(&plan, &mut record)?;
        self.finish(plan, record)
    }

    /// Only the skills and the choice.
    pub fn place(&self, plan: &Plan, record: &mut Record) -> Result<(), String> {
        record.choose(&plan.items);
        record.is_removed = false;
        self.disk.save(Some(record))?;
        match &plan.folder {
            FolderChange::Use(files) => {
                self.use_folder(files, record)?;
                record.written.folder = Some(files.folder_name());
                self.disk.save(Some(record))?;
            }
            FolderChange::Keep(name) => record.written.folder = Some(name.clone()),
            FolderChange::Unlink | FolderChange::Leave => {}
        }
        Ok(())
    }

    /// What is outside of the skills folder.
    pub fn finish(&self, plan: Plan, mut record: Record) -> Result<Done, String> {
        let mut done = Done::default();
        record.written.kept = plan.kept;
        self.edit(plan.edits, &mut record, &mut done, true)?;
        if let Some(moved) = &mut record.moved {
            moved.is_under_way = false;
            moved.before = None;
        }
        self.disk.save(Some(&record))?;
        Ok(done)
    }

    /// Nothing is recorded without a `record`.
    pub fn uninstall(&self, plan: Plan, record: Option<Record>) -> Result<Done, String> {
        let mut done = Done::default();
        let is_recorded = record.is_some();
        let mut record = record.unwrap_or_default();
        record.choose(&plan.items);
        // An earlier run can have set it, and only an install ends it. What a
        // migration takes over is then chosen again.
        record.is_removed |= plan.keeps_record || record.is_moving();
        if plan.is_beside_old {
            record.written.forget_what_is_known_without();
        }
        if is_recorded {
            self.disk.save(Some(&record))?;
        }
        self.edit(plan.edits, &mut record, &mut done, is_recorded)?;
        if plan.folder == FolderChange::Unlink {
            self.check_link()?;
            self.disk.remove_link(&self.layout.link())?;
        }
        self.disk.remove_link(&self.layout.current())?;
        done.kept_folders = self.remove_folders(&[])?;
        let of_rules = [self.layout.policy_rules()];
        let own = self.layout.own().ancestors().take(2);
        for folder in of_rules.iter().map(PathBuf::as_path).chain(own) {
            self.disk.remove_empty_folder(folder);
        }
        if is_recorded {
            record.moved = None;
            record.written.folder = None;
            record.written.forget_what_is_known_without();
            self.disk.save(plan.keeps_record.then_some(&record))?;
        }
        Ok(done)
    }

    fn edit(
        &self,
        edits: Vec<Edit>,
        record: &mut Record,
        done: &mut Done,
        is_recorded: bool,
    ) -> Result<(), String> {
        for edit in edits {
            let is_change = edit.is_change();
            if is_change {
                self.write(&edit, record, done)?;
            }
            edit.wrote.put_in(&mut record.written);
            if is_change && is_recorded {
                self.disk.save(Some(record))?;
            }
        }
        Ok(())
    }

    fn write(&self, edit: &Edit, record: &mut Record, done: &mut Done) -> Result<(), String> {
        let before = edit.before.as_deref();
        let name = edit.wrote.rule_name();
        let lacking = lacking(edit, record);
        let backup = match before {
            Some(before) if edit.after.is_some() || lacking.is_some() => {
                Some(self.disk.back_up(&edit.path, before)?)
            }
            _ => None,
        };
        done.backups.extend(backup.clone());
        if let (Some(moved), Some(name)) = (&mut record.moved, lacking) {
            let holds_it = before.is_some_and(|before| edit.wrote.is_in(before));
            let backup = backup.filter(|_| holds_it);
            moved.backups.insert(name.to_string(), backup);
            self.disk.save(Some(record))?;
        }
        let Some(after) = &edit.after else {
            return self
                .disk
                .remove_file(&edit.path, before.unwrap_or_default());
        };
        // Once it is written, the value does not tell who wrote it.
        let claims_value = edit.wrote.turns_on_agent_teams() && !record.written.agent_teams;
        if claims_value {
            record.written.agent_teams = true;
            self.disk.save(Some(record))?;
        }
        let moved = record.moved.as_ref().zip(name);
        let like = moved.and_then(|(moved, name)| moved.backup_of(name));
        let written = match (before, like) {
            (None, Some(like)) => self.disk.create(&edit.path, like, after),
            _ => self.disk.replace(&edit.path, before, after),
        };
        if written.is_err() && claims_value {
            record.written.agent_teams = false;
            self.disk.save(Some(record))?;
        }
        written
    }

    /// The user can have put something there while the command asked.
    fn check_link(&self) -> Result<(), String> {
        match Link::read(self.layout) {
            Link::Other => Err(made_by_others(&self.layout.link())),
            Link::Unreadable(why) => Err(why),
            Link::None | Link::Own(_) | Link::Broken => Ok(()),
        }
    }

    fn use_folder(&self, files: &PluginFiles, record: &Record) -> Result<(), String> {
        let name = files.folder_name();
        let folder = self.layout.folder(&name);
        let previous = fs::read_link(self.layout.current()).ok();
        if !folder.is_dir() {
            self.disk.place_folder(&folder, files)?;
        }
        if !PlacedFolder::read(&folder)?.is_intact {
            return Err(format!(
                "{}: 파일이 atelier가 놓은 것과 다릅니다. 고친 내용을 옮기고 이 폴더를 지운 뒤 다시 실행하세요",
                folder.display()
            ));
        }
        self.disk.point(&self.layout.current(), Path::new(&name))?;
        let link = self.layout.link();
        if fs::read_link(&link).ok() != Some(self.layout.current()) {
            self.check_link()?;
            self.disk.point(&link, &self.layout.current())?;
        }
        let previous = previous.unwrap_or_default();
        let before = record.moved.as_ref().and_then(Moved::folder_before);
        self.remove_folders(&[
            &name,
            &previous.to_string_lossy(),
            before.unwrap_or_default(),
        ])?;
        Ok(())
    }

    /// Gives back the ones that the user changed.
    fn remove_folders(&self, kept: &[&str]) -> Result<Vec<PathBuf>, String> {
        let mut changed = Vec::new();
        for folder in other_folders(self.layout.own(), kept) {
            let is_intact = |folder| PlacedFolder::read(folder).is_ok_and(|found| found.is_intact);
            if is_unfinished(&folder) || is_intact(&folder) {
                self.disk.remove_folder(&folder)?;
            } else {
                changed.push(folder);
            }
        }
        Ok(changed)
    }
}
