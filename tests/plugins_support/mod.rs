//! A home folder with a Claude Code and an atelier that are not real.
#![allow(dead_code)]

use atelier::drift::core::artifact::create_backup_clock;
use atelier::git::commands::user_folders::UserFolders;
use atelier::git::core::installed_cli::InstalledCli;
use atelier::plugins::commands::change::Ending;
use atelier::plugins::commands::place::{layout, Tools};
use atelier::plugins::commands::{install, restore, status, uninstall, update};
use atelier::plugins::core::apply::{Disk, RealDisk};
use atelier::plugins::core::claude::ClaudeCode;
use atelier::plugins::core::folder::PluginFiles;
use atelier::plugins::core::item::{Item, Items};
use atelier::plugins::core::layout::Layout;
use atelier::plugins::core::record::Record;
use atelier::shared::dialog::Mode;
use atelier::shared::output::Output;
use atelier::shared::store::{AtelierHome, Document};
use atelier::status::core::claude_cli::ListError;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tempfile::TempDir;

pub const OLD_PLUGIN: &str = "atelier@kys-claude-plugin";

/// A plugin from a marketplace.
#[derive(Clone)]
pub struct Installed {
    pub id: &'static str,
    pub scope: &'static str,
    pub is_on: bool,
    /// The folder of a project.
    pub folder: Option<&'static str>,
    pub version: &'static str,
    /// Why it is not loaded, although it is on.
    pub error: Option<&'static str>,
}

pub const OLD: Installed = Installed {
    id: OLD_PLUGIN,
    scope: "user",
    is_on: true,
    folder: None,
    version: "0.68.3",
    error: None,
};

/// With this error alone, the one in the skills folder is loaded.
pub const NO_FOLDER: &str = "Plugin directory not found at path: /gone";

/// What `claude plugin install` and `uninstall` do besides what they say.
#[derive(Clone, Copy, PartialEq)]
pub enum Fault {
    /// It does its work and fails.
    UninstallFails,
    /// It does nothing and succeeds.
    UninstallDoesNothing,
    UninstallTurnsOwnOff,
    /// As if the command was killed after it.
    UninstallEndsTheLists,
    UninstallBreaksClaudeMd,
    InstallDoesNothing,
    InstallDoesNotLoad,
    InstallFindsNoFolder,
    /// It installs, and leaves the options out without failing.
    InstallIgnoresOptions,
    /// As if the command was killed after it.
    InstallEndsTheLists,
}

/// Lists what a real one does for the folders that are there.
#[derive(Default)]
pub struct FakeClaude {
    pub fails: Option<ListError>,
    /// Plugins from a marketplace.
    pub installed: RefCell<Vec<Installed>>,
    pub is_own_off: Cell<bool>,
    /// Why the plugin in the skills folder is not loaded as a whole.
    pub own_errors: Value,
    /// Does not know plugins in the skills folder.
    pub is_old: bool,
    /// Does not see the folder in the settings of the user.
    pub is_own_unseen: bool,
    pub has_no_marketplace: bool,
    /// It is known and its folder is gone.
    pub has_no_marketplace_folder: bool,
    pub fault: Cell<Option<Fault>>,
    /// The commands that change something.
    pub calls: RefCell<Vec<String>>,
    are_lists_over: Cell<bool>,
    /// The settings of the user.
    usual: PathBuf,
}

impl FakeClaude {
    pub fn add(&self, plugin: Installed) {
        if plugin.scope == "user" {
            self.change_settings(|settings| {
                settings["enabledPlugins"][plugin.id] = json!(plugin.is_on);
            });
        }
        self.installed.borrow_mut().push(plugin);
    }

    pub fn has_old(&self) -> bool {
        let installed = self.installed.borrow();
        installed.iter().any(|plugin| plugin.id == OLD_PLUGIN)
    }

    /// The next command starts as usual.
    pub fn recover(&self) {
        self.fault.set(None);
        self.are_lists_over.set(false);
        self.is_own_off.set(false);
    }

    fn change_settings(&self, change: impl FnOnce(&mut Value)) {
        let path = self.usual.join("settings.json");
        let text = fs::read_to_string(&path).unwrap_or("{}".to_string());
        let mut settings = serde_json::from_str(&text).unwrap();
        change(&mut settings);
        fs::write(path, format!("{settings:#}")).unwrap();
    }

    fn is_taken(&self) -> bool {
        let text = fs::read_to_string(self.usual.join("settings.json"));
        let settings = serde_json::from_str::<Value>(&text.unwrap_or("{}".to_string()));
        let is_named = |id: &str| match &settings {
            Ok(settings) => settings["enabledPlugins"].get(id).is_some(),
            Err(_) => true,
        };
        let installed = self.installed.borrow();
        let mut named = installed.iter().filter(|plugin| is_named(plugin.id));
        let has_marketplace = !self.has_no_marketplace && !self.has_no_marketplace_folder;
        named.any(|plugin| plugin.error != Some(NO_FOLDER))
            || installed.is_empty() && is_named(OLD_PLUGIN) && has_marketplace
    }

    fn is_own_loaded(&self) -> bool {
        !self.is_taken() && !self.is_own_off.get()
    }
}

impl ClaudeCode for FakeClaude {
    fn list(&self, config_dir: Option<&Path>) -> Result<Vec<u8>, ListError> {
        if let Some(error) = &self.fails {
            return Err(error.clone());
        }
        if self.are_lists_over.get() {
            return Err(ListError::Failed(None));
        }
        let is_usual = config_dir.is_none();
        let installed = self.installed.borrow();
        let installed = installed.iter().filter(|_| is_usual);
        let mut plugins: Vec<Value> = installed
            .map(|plugin| {
                let mut listed = json!({
                    "id": plugin.id,
                    "scope": plugin.scope,
                    "enabled": plugin.is_on,
                    "version": plugin.version,
                    "installPath": "/cache/kys-claude-plugin/atelier/0.68.3",
                });
                if let Some(folder) = plugin.folder {
                    listed["projectPath"] = json!(folder);
                }
                if let Some(error) = plugin.error {
                    listed["errors"] = json!([error]);
                }
                listed
            })
            .collect();
        let config_dir = config_dir.unwrap_or(&self.usual);
        let manifest = config_dir.join("skills/atelier/.claude-plugin/plugin.json");
        let is_seen = !(self.is_old || is_usual && self.is_own_unseen);
        if let (Ok(manifest), true) = (fs::read_to_string(manifest), is_seen) {
            let manifest: Value = serde_json::from_str(&manifest).unwrap();
            let mut own = json!({
                "id": format!("{}@skills-dir", manifest["name"].as_str().unwrap()),
                "scope": "user",
                "enabled": !is_usual || self.is_own_loaded(),
                "version": manifest["version"],
            });
            if is_usual && self.is_taken() {
                own["errors"] = json!(["name \"atelier\" is already taken"]);
            }
            if !self.own_errors.is_null() {
                own["errors"] = self.own_errors.clone();
            }
            plugins.push(own);
        }
        Ok(serde_json::to_vec(&plugins).unwrap())
    }

    fn marketplaces(&self) -> Result<Vec<u8>, ListError> {
        let marketplace = json!({
            "name": "kys-claude-plugin",
            "installLocation": match self.has_no_marketplace_folder {
                true => self.usual.join("gone"),
                false => self.usual.clone(),
            },
        });
        let marketplaces = match self.has_no_marketplace {
            true => vec![],
            false => vec![marketplace],
        };
        Ok(serde_json::to_vec(&marketplaces).unwrap())
    }

    fn uninstall(&self, id: &str) -> Result<(), ListError> {
        self.calls.borrow_mut().push(format!("uninstall {id}"));
        if self.fault.get() == Some(Fault::UninstallDoesNothing) {
            return Ok(());
        }
        let is_it = |plugin: &Installed| plugin.id == id && plugin.scope == "user";
        self.installed.borrow_mut().retain(|plugin| !is_it(plugin));
        self.change_settings(|settings| {
            for key in ["enabledPlugins", "pluginConfigs"] {
                let plugins = settings.get_mut(key).and_then(Value::as_object_mut);
                plugins.map(|plugins| plugins.shift_remove(id));
            }
        });
        match self.fault.get() {
            Some(Fault::UninstallFails) => return Err(ListError::Failed(Some(1))),
            Some(Fault::UninstallTurnsOwnOff) => self.is_own_off.set(true),
            Some(Fault::UninstallEndsTheLists) => self.are_lists_over.set(true),
            Some(Fault::UninstallBreaksClaudeMd) => {
                let path = self.usual.join("CLAUDE.md");
                fs::write(path, b"\xff").unwrap();
            }
            _ => {}
        }
        Ok(())
    }

    fn install(&self, arguments: &[&str]) -> Result<(), ListError> {
        let call = format!("install {}", arguments.join(" "));
        self.calls.borrow_mut().push(call);
        let fault = self.fault.get();
        if fault != Some(Fault::InstallDoesNothing) && !self.has_old() {
            let error = match fault {
                Some(Fault::InstallDoesNotLoad) => Some("Hook load failed"),
                Some(Fault::InstallFindsNoFolder) => Some(NO_FOLDER),
                _ => None,
            };
            self.add(Installed { error, ..OLD });
        }
        let has_options = arguments.contains(&"agent_teams=false");
        if has_options && fault != Some(Fault::InstallIgnoresOptions) {
            self.change_settings(|settings| {
                settings["pluginConfigs"][OLD_PLUGIN]["options"]["agent_teams"] = json!(false);
            });
        }
        self.are_lists_over
            .set(fault == Some(Fault::InstallEndsTheLists));
        Ok(())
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
    /// Goes back to the old plugin.
    Restore,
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
    /// Where the commands run, below the home folder.
    pub folder: &'static str,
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
            folder: "",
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
            folder: &self.path(self.folder),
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
                Act::Restore => restore::run(&tools, mode, ask, output),
            };
            match ended {
                Ok(code) | Err(Ending::Code(code)) => Some(code),
                Err(Ending::Declined) => None,
            }
        })
    }

    pub fn status(&self) -> Ran {
        self.reading(|tools, output| Some(status::run(tools, output)))
    }

    /// The part of `atelier status`.
    pub fn summary(&self) -> String {
        let told = self.reading(|tools, output| {
            output.print(&status::summary(tools, Some(self.claude.has_old())));
            None
        });
        told.text
    }

    fn reading(&self, act: impl FnOnce(&Tools, &mut Output) -> Option<i32>) -> Ran {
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
            folder: &self.path(self.folder),
        };
        self.captured(|output| act(&tools, output))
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
            *content = without_times(&content.replace(root, "~"));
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

/// The names of backups end with the time.
fn without_times(content: &str) -> String {
    let name = regex::Regex::new(r"\.bak-[0-9A-Za-z.-]+").unwrap();
    name.replace_all(content, ".bak-time").into_owned()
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

/// Does nothing more after a number of writes, as if it was killed.
pub struct Killed<'a> {
    pub disk: RealDisk<'a>,
    pub left: Rc<Cell<usize>>,
}

impl Killed<'_> {
    fn next<T>(&self, act: impl FnOnce(&RealDisk) -> Result<T, String>) -> Result<T, String> {
        match self.left.get() {
            0 => Err("killed".to_string()),
            left => {
                self.left.set(left - 1);
                act(&self.disk)
            }
        }
    }
}

impl Disk for Killed<'_> {
    fn back_up(&self, file: &Path, content: &str) -> Result<PathBuf, String> {
        self.next(|disk| disk.back_up(file, content))
    }
    fn replace(&self, file: &Path, before: Option<&str>, after: &str) -> Result<(), String> {
        self.next(|disk| disk.replace(file, before, after))
    }
    fn create(&self, file: &Path, like: &Path, content: &str) -> Result<(), String> {
        self.next(|disk| disk.create(file, like, content))
    }
    fn remove_file(&self, file: &Path, before: &str) -> Result<(), String> {
        self.next(|disk| disk.remove_file(file, before))
    }
    fn place_folder(&self, folder: &Path, files: &PluginFiles) -> Result<(), String> {
        self.next(|disk| disk.place_folder(folder, files))
    }
    fn remove_folder(&self, folder: &Path) -> Result<(), String> {
        self.next(|disk| disk.remove_folder(folder))
    }
    fn point(&self, link: &Path, target: &Path) -> Result<(), String> {
        self.next(|disk| disk.point(link, target))
    }
    fn remove_link(&self, link: &Path) -> Result<(), String> {
        self.next(|disk| disk.remove_link(link))
    }
    fn remove_empty_folder(&self, folder: &Path) {
        let _ = self.next(|disk| {
            disk.remove_empty_folder(folder);
            Ok(())
        });
    }
    fn save(&self, record: Option<&Record>) -> Result<(), String> {
        self.next(|disk| disk.save(record))
    }
}
