use crate::shared::text::escape_unprintable;
use std::fs;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

/// Why the install record cannot be read although something is in its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Obstacle {
    BrokenLink {
        link: PathBuf,
        target: PathBuf,
        missing: Missing,
    },
    NotAFile(PathBuf),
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

impl Obstacle {
    /// What `error` met on the way to `file`, or `None` when nothing is there.
    pub fn find(file: &Path, error: &Error) -> Option<Self> {
        Some(match error.kind() {
            ErrorKind::NotFound => {
                let link = nearest_entry(file)?;
                if fs::metadata(link).is_ok() {
                    return None;
                }
                match fs::read_link(link) {
                    Ok(target) => Obstacle::BrokenLink {
                        link: link.to_path_buf(),
                        target,
                        missing: Stop::on_the_way_to(file).missing(),
                    },
                    Err(e) => Obstacle::Failed {
                        path: link.to_path_buf(),
                        message: e.to_string(),
                    },
                }
            }
            ErrorKind::NotADirectory => Obstacle::NotAFolder(Stop::on_the_way_to(file).entry),
            ErrorKind::PermissionDenied => Obstacle::Denied(Stop::on_the_way_to(file).entry),
            _ => Obstacle::Failed {
                path: file.to_path_buf(),
                message: error.to_string(),
            },
        })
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
            Obstacle::NotAFile(path) => format!("{} is not a regular file", shown(path)),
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
            Obstacle::NotAFile(_) | Obstacle::Denied(_) | Obstacle::Failed { .. } => None,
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
            Obstacle::NotAFile(_) => {
                "Move it away and put the record back, then re-run. \
                 Or move it away and run install."
            }
            Obstacle::NotAFolder(_) => {
                "Move it away and put the folder back with the record in it, then re-run. \
                 Or move it away and run install."
            }
            Obstacle::Denied(_) => {
                "Give your user permission to read and write it, \
                 and to open it if it is a folder, then re-run."
            }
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

    fn missing(self) -> Missing {
        if self.is_whole_path {
            Missing::File(self.beyond)
        } else {
            Missing::Folder(self.beyond)
        }
    }
}

fn shown(path: &Path) -> String {
    escape_unprintable(&path.to_string_lossy())
}
