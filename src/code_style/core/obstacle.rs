use crate::shared::text::escape_unprintable;
use std::fs;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

const GIVE_PERMISSION: &str =
    "Give your user permission to read and write it, and to open it if it is a folder";

/// Why a file or a folder cannot be read although something is in its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Obstacle {
    BrokenLink {
        link: PathBuf,
        target: PathBuf,
        missing: Missing,
    },
    NotAFile {
        path: PathBuf,
        is_folder: bool,
    },
    NotAFolder(PathBuf),
    Denied(PathBuf),
    Failed {
        path: PathBuf,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    File(PathBuf),
    Folder(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    File,
    Folder,
}

impl Obstacle {
    /// What `error` met on the way to `path`, or `None` when nothing is there.
    pub fn find(path: &Path, wanted: Wanted, error: &Error) -> Option<Self> {
        Some(match error.kind() {
            ErrorKind::NotFound => {
                let link = nearest_entry(path)?;
                if fs::metadata(link).is_ok() {
                    return None;
                }
                match fs::read_link(link) {
                    Ok(target) => Obstacle::BrokenLink {
                        link: link.to_path_buf(),
                        target,
                        missing: Stop::on_the_way_to(path).missing(wanted),
                    },
                    Err(e) => Obstacle::Failed {
                        path: link.to_path_buf(),
                        message: e.to_string(),
                    },
                }
            }
            ErrorKind::NotADirectory => Obstacle::NotAFolder(Stop::on_the_way_to(path).entry),
            ErrorKind::PermissionDenied => Obstacle::Denied(Stop::on_the_way_to(path).entry),
            _ => Obstacle::Failed {
                path: path.to_path_buf(),
                message: error.to_string(),
            },
        })
    }

    /// What to tell about the rule or the folder of rules at `place`. `link` is
    /// where `place` points when it is a symbolic link, and `once_gone` is what
    /// taking `place` away leads to.
    pub fn for_rules(&self, place: &str, link: Option<&str>, once_gone: &str) -> String {
        if let Obstacle::BrokenLink { missing, .. } = self {
            let repair = match missing {
                Missing::File(_) => "Put the file back there or fix the link",
                Missing::Folder(_) => "Put the folder back with what was in it or fix the link",
            };
            let cause = self.cause();
            return format!("{cause}. {repair}, then re-run. Or remove the link{once_gone}.");
        }
        match link {
            Some(target) => self.behind_link(place, target, once_gone),
            None => self.in_place(place, once_gone),
        }
    }

    /// `for_rules` for a broken link that has to lead to a file named `name`.
    pub fn for_misnamed_rule(&self, name: &str, once_gone: &str) -> String {
        format!(
            "{}. Point it to a file named {} to fix the link, then re-run. \
             Or remove the link{once_gone}.",
            self.cause(),
            escape_unprintable(name)
        )
    }

    fn behind_link(&self, place: &str, target: &str, once_gone: &str) -> String {
        let end = match self {
            Obstacle::NotAFile {
                is_folder: true, ..
            } => "which is a folder, not a file".to_string(),
            Obstacle::NotAFile { .. } => "which is not a regular file".to_string(),
            Obstacle::NotAFolder(path) if path == Path::new(place) => {
                "which is not a folder".to_string()
            }
            Obstacle::Denied(path) if path == Path::new(place) => {
                "which your user has no permission to read".to_string()
            }
            Obstacle::Failed { message, .. } => format!("and following it fails: {message}"),
            _ => format!("and {}", self.cause()),
        };
        let repair = match self {
            Obstacle::Denied(_) => format!("{GIVE_PERMISSION}, or fix the link"),
            _ => "Fix the link".to_string(),
        };
        format!(
            "{} is a symbolic link to {}, {end}. {repair}, then re-run. \
             Or remove the link{once_gone}.",
            escape_unprintable(place),
            escape_unprintable(target)
        )
    }

    fn in_place(&self, place: &str, once_gone: &str) -> String {
        let put_back = match self {
            Obstacle::NotAFile { .. } => "put the file back",
            Obstacle::NotAFolder(path) if path == Path::new(place) => {
                "put the folder back with what was in it"
            }
            Obstacle::Denied(_) => {
                return format!("{}. {GIVE_PERMISSION}, then re-run.", self.cause())
            }
            _ => return format!("{}. Check that path, then re-run.", self.cause()),
        };
        let cause = match self {
            Obstacle::NotAFile {
                path,
                is_folder: true,
            } => format!("{} is a folder, not a file", shown(path)),
            _ => self.cause(),
        };
        format!(
            "{cause}. Move it away and {put_back}, then re-run. \
             Or only move it away{once_gone}."
        )
    }

    pub fn is_missing_file(&self) -> bool {
        matches!(
            self,
            Obstacle::BrokenLink {
                missing: Missing::File(_),
                ..
            }
        )
    }

    fn cause(&self) -> String {
        match self {
            Obstacle::BrokenLink {
                link,
                target,
                missing,
            } => {
                let (kind, path) = match missing {
                    Missing::File(path) => ("file", path),
                    Missing::Folder(path) => ("folder", path),
                };
                format!(
                    "{} is a broken symbolic link to {}, and the {kind} {} is missing",
                    shown(link),
                    shown(target),
                    shown(path)
                )
            }
            Obstacle::NotAFile { path, .. } => format!("{} is not a regular file", shown(path)),
            Obstacle::NotAFolder(path) => format!("{} is not a folder", shown(path)),
            Obstacle::Denied(path) => format!("no permission to read {}", shown(path)),
            Obstacle::Failed { path, message } => format!("{}: {message}", shown(path)),
        }
    }

    /// `None` when making the project's folder a folder is not what is needed.
    pub fn for_project_dir(&self) -> Option<String> {
        match self {
            Obstacle::BrokenLink { .. } | Obstacle::NotAFolder(_) => Some(format!(
                "{}. Check that --project-dir is the folder of the project, then re-run.",
                self.cause()
            )),
            Obstacle::NotAFile { .. } | Obstacle::Denied(_) | Obstacle::Failed { .. } => None,
        }
    }

    pub fn for_record(&self) -> String {
        let advice = match self {
            Obstacle::BrokenLink {
                missing: Missing::File(_),
                ..
            } => {
                "Put the record back there or fix the link, then re-run. \
                 Or remove the link and run install."
            }
            Obstacle::BrokenLink {
                missing: Missing::Folder(_),
                ..
            } => {
                "Put the folder back with the record in it or fix the link, then re-run. \
                 Or remove the link and run install."
            }
            Obstacle::NotAFile { .. } => {
                "Move it away and put the record back, then re-run. \
                 Or move it away and run install."
            }
            Obstacle::NotAFolder(_) => {
                "Move it away and put the folder back with the record in it, then re-run. \
                 Or move it away and run install."
            }
            Obstacle::Denied(_) => &format!("{GIVE_PERMISSION}, then re-run."),
            Obstacle::Failed { .. } => "Fix that path so that it leads to the record, then re-run.",
        };
        let cause = self.cause();
        format!(
            "{cause}. {advice} Without the old record, rules you left out on purpose come back."
        )
    }
}

fn nearest_entry(path: &Path) -> Option<&Path> {
    path.ancestors()
        .find(|entry| fs::symlink_metadata(entry).is_ok())
}

/// Where following a path, and the links on it, comes to an end.
struct Stop {
    /// The last entry that is there.
    entry: PathBuf,
    /// The path below `entry` that cannot be reached.
    beyond: PathBuf,
    is_whole_path: bool,
}

impl Stop {
    fn on_the_way_to(file: &Path) -> Self {
        let mut path = file.to_path_buf();
        let mut is_whole_path = true;
        loop {
            let entry = nearest_entry(&path).unwrap_or(&path).to_path_buf();
            let cut_off = fs::metadata(&entry).is_err();
            match fs::read_link(&entry) {
                Ok(target) if cut_off => {
                    is_whole_path &= entry == path;
                    path = entry.parent().unwrap_or(&entry).join(target);
                }
                _ => {
                    let beyond = path
                        .ancestors()
                        .take_while(|part| *part != entry)
                        .last()
                        .unwrap_or(&path)
                        .to_path_buf();
                    is_whole_path &= beyond == path;
                    return Stop {
                        entry,
                        beyond,
                        is_whole_path,
                    };
                }
            }
        }
    }

    fn missing(self, wanted: Wanted) -> Missing {
        if self.is_whole_path && wanted == Wanted::File {
            Missing::File(self.beyond)
        } else {
            Missing::Folder(self.beyond)
        }
    }
}

fn shown(path: &Path) -> String {
    escape_unprintable(&path.to_string_lossy())
}
