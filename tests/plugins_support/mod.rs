//! A home folder with a Claude Code and an atelier that are not real.
#![allow(dead_code)]

use atelier::drift::core::artifact::create_backup_clock;
use atelier::git::commands::user_folders::UserFolders;
use atelier::git::core::installed_cli::InstalledCli;
use atelier::plugins::commands::change::Ending;
use atelier::plugins::commands::place::{layout, Tools};
use atelier::plugins::commands::{install, status, uninstall, update};
use atelier::plugins::core::apply::{Disk, RealDisk};
use atelier::plugins::core::claude::ClaudeCode;
use atelier::plugins::core::item::{Item, Items};
use atelier::plugins::core::layout::Layout;
use atelier::shared::dialog::Mode;
use atelier::shared::output::Output;
use atelier::shared::store::{AtelierHome, Document};
use atelier::status::core::claude_cli::ListError;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

pub const OLD_PLUGIN: &str = "atelier@kys-claude-plugin";

/// Lists what a real one does for the folders that are there.
#[derive(Default)]
pub struct FakeClaude {
    pub fails: Option<ListError>,
    /// Plugins from a marketplace that the user installed.
    pub installed: Vec<&'static str>,
    pub is_own_off: bool,
    /// Why the plugin in the skills folder is not loaded as a whole.
    pub own_errors: Vec<&'static str>,
    /// Does not know plugins in the skills folder.
    pub is_old: bool,
    /// The settings of the user.
    usual: PathBuf,
}

impl ClaudeCode for FakeClaude {
    fn list(&self, config_dir: Option<&Path>) -> Result<Vec<u8>, ListError> {
        if let Some(error) = &self.fails {
            return Err(error.clone());
        }
        let installed = match config_dir {
            Some(_) => &[][..],
            None => &self.installed,
        };
        let mut plugins: Vec<Value> = installed
            .iter()
            .map(|id| json!({ "id": id, "scope": "user", "enabled": true, "version": "0.68.3" }))
            .collect();
        let config_dir = config_dir.unwrap_or(&self.usual);
        let manifest = config_dir.join("skills/atelier/.claude-plugin/plugin.json");
        if let (Ok(manifest), false) = (fs::read_to_string(manifest), self.is_old) {
            let manifest: Value = serde_json::from_str(&manifest).unwrap();
            let mut own = json!({
                "id": format!("{}@skills-dir", manifest["name"].as_str().unwrap()),
                "scope": "user",
                "enabled": installed.is_empty() && !self.is_own_off,
                "version": manifest["version"],
            });
            if !self.own_errors.is_empty() {
                own["errors"] = json!(self.own_errors);
            }
            plugins.push(own);
        }
        Ok(serde_json::to_vec(&plugins).unwrap())
    }
}

pub struct FakeCli(pub Result<(), String>);

impl InstalledCli for FakeCli {
    fn check(&self) -> Result<(), String> {
        self.0.clone()
    }
}

#[derive(Clone)]
pub enum Act {
    Install {
        with: &'static [Item],
        without: &'static [Item],
    },
    Update,
    Uninstall,
}

pub const SKILLS_ONLY: Act = Act::Install {
    with: &[],
    without: &[],
};
pub const EVERYTHING: Act = with(&Item::ALL);

pub const fn with(items: &'static [Item]) -> Act {
    Act::Install {
        with: items,
        without: &[],
    }
}

pub const fn without(items: &'static [Item]) -> Act {
    Act::Install {
        with: &[],
        without: items,
    }
}

#[derive(Debug, PartialEq)]
pub struct Ran {
    /// `None` when the user declined.
    pub code: Option<i32>,
    pub text: String,
}

pub struct Computer {
    root: TempDir,
    pub claude: FakeClaude,
    pub cli: FakeCli,
    /// The environment variable, as a path below the home folder.
    pub config_dir: Option<&'static str>,
}

impl Computer {
    pub fn new() -> Self {
        let root = TempDir::new().unwrap();
        fs::create_dir(root.path().join(".claude")).unwrap();
        Computer {
            claude: FakeClaude {
                usual: root.path().join(".claude"),
                ..FakeClaude::default()
            },
            root,
            cli: FakeCli(Ok(())),
            config_dir: None,
        }
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.root.path().join(rel)
    }

    pub fn use_config_dir(&mut self, rel: &'static str) {
        self.config_dir = Some(rel);
        self.claude.usual = self.path(rel);
    }

    pub fn write(&self, rel: &str, content: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    pub fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    pub fn settings(&self) -> Value {
        serde_json::from_str(&self.read(".claude/settings.json")).unwrap()
    }

    pub fn has(&self, rel: &str) -> bool {
        self.path(rel).symlink_metadata().is_ok()
    }

    pub fn document(&self) -> Document {
        self.atelier_home().document("install.json", 1)
    }

    pub fn atelier_home(&self) -> AtelierHome {
        AtelierHome::new(Some(self.root.path().into())).unwrap()
    }

    pub fn layout(&self) -> Layout {
        let user = UserFolders {
            home: Some(self.root.path().into()),
            claude_config_dir: self.config_dir.map(|dir| self.path(dir).into()),
        };
        layout(&self.atelier_home(), &user).unwrap()
    }

    /// Applies without asking.
    pub fn run(&self, act: &Act) -> Ran {
        self.run_in(Mode::Apply, act, "")
    }

    /// For a step that has to work.
    pub fn done(&self, act: &Act) {
        let ran = self.run(act);
        assert_eq!(ran.code, Some(0), "{}", ran.text);
    }

    pub fn run_in(&self, mode: Mode, act: &Act, answers: &str) -> Ran {
        self.run_on(|disk| Box::new(disk), mode, act, answers)
    }

    /// `wrap` can put something between the command and the disk.
    pub fn run_on(
        &self,
        wrap: impl for<'a> FnOnce(RealDisk<'a>) -> Box<dyn Disk + 'a>,
        mode: Mode,
        act: &Act,
        answers: &str,
    ) -> Ran {
        let (document, clock, layout) = (self.document(), create_backup_clock(), self.layout());
        let disk = wrap(RealDisk {
            document: &document,
            clock: &clock,
        });
        let tools = Tools {
            layout: &layout,
            document: &document,
            claude: &self.claude,
            cli: &self.cli,
            disk: disk.as_ref(),
        };
        self.captured(|output| {
            let ask = &mut answers.as_bytes();
            let items = |items: &[Item]| items.iter().copied().collect::<Items>();
            let ended = match act {
                Act::Install { with, without } => {
                    let options = install::Options {
                        mode,
                        with: items(with),
                        without: items(without),
                    };
                    install::run(&tools, &options, ask, output)
                }
                Act::Update => update::run(&tools, mode, ask, output),
                Act::Uninstall => uninstall::run(&tools, mode, ask, output),
            };
            match ended {
                Ok(code) | Err(Ending::Code(code)) => Some(code),
                Err(Ending::Declined) => None,
            }
        })
    }

    pub fn status(&self) -> Ran {
        let (document, clock, layout) = (self.document(), create_backup_clock(), self.layout());
        let tools = Tools {
            layout: &layout,
            document: &document,
            claude: &self.claude,
            cli: &self.cli,
            disk: &RealDisk {
                document: &document,
                clock: &clock,
            },
        };
        self.captured(|output| Some(status::run(&tools, output)))
    }

    fn captured(&self, act: impl FnOnce(&mut Output) -> Option<i32>) -> Ran {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = act(&mut Output::new(&mut stdout, &mut stderr));
        assert!(stderr.is_empty());
        Ran {
            code,
            text: String::from_utf8(stdout).unwrap(),
        }
    }

    /// The status of an item, without what is in the parentheses.
    pub fn status_of(&self, name: &str) -> String {
        let told = self.status().text;
        let start = format!("claude-code/{name}=");
        let line = told.lines().find_map(|line| line.strip_prefix(&start));
        let line = line.unwrap_or_else(|| panic!("no {name} in {told}"));
        line.split(' ').next().unwrap().to_string()
    }

    /// Everything that is there except backups, with the target of each link.
    pub fn files(&self) -> BTreeMap<String, String> {
        let mut found = BTreeMap::new();
        collect(self.root.path(), "", &mut found);
        found.retain(|path, _| !path.contains(".bak-") && !path.ends_with(".lock"));
        let root = self.root.path().to_str().unwrap();
        for content in found.values_mut() {
            *content = content.replace(root, "~");
        }
        found
    }

    pub fn backups_of(&self, rel: &str) -> Vec<String> {
        let path = self.path(rel);
        let start = format!("{}.bak-", path.file_name().unwrap().to_str().unwrap());
        let entries = fs::read_dir(path.parent().unwrap()).unwrap();
        entries
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.file_name().to_str().unwrap().starts_with(&start))
            .map(|entry| fs::read_to_string(entry.path()).unwrap())
            .collect()
    }
}

fn collect(folder: &Path, rel: &str, found: &mut BTreeMap<String, String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let (path, kind) = (entry.path(), entry.file_type().unwrap());
        let rel = format!("{rel}{}", entry.file_name().to_str().unwrap());
        if kind.is_symlink() {
            let target = fs::read_link(&path).unwrap();
            found.insert(rel, format!("-> {}", target.display()));
        } else if kind.is_dir() {
            found.insert(format!("{rel}/"), String::new());
            collect(&path, &format!("{rel}/"), found);
        } else {
            found.insert(
                rel,
                String::from_utf8_lossy(&fs::read(&path).unwrap()).into(),
            );
        }
    }
}

/// Names the files that differ, because their contents are long.
pub fn assert_same(
    found: &BTreeMap<String, String>,
    expected: &BTreeMap<String, String>,
    told: &str,
) {
    let paths = found.keys().chain(expected.keys());
    let differs = |path: &&String| found.get(*path) != expected.get(*path);
    let short = |files: &BTreeMap<String, String>, path| {
        let content = files
            .get(path)
            .map(|content| content.chars().take(900).collect::<String>());
        format!("{content:?}")
    };
    let different: std::collections::BTreeSet<&String> = paths.filter(differs).collect();
    let different: Vec<String> = different
        .into_iter()
        .map(|path| {
            format!(
                "{path}\n  {}\n  {}",
                short(found, path),
                short(expected, path)
            )
        })
        .collect();
    assert!(different.is_empty(), "{told}: {}", different.join("\n"));
}
