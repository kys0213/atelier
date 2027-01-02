//! Commands that stop after any step, and programs that write at the same time.

mod plugins_support;

use atelier::plugins::core::apply::{Disk, RealDisk};
use atelier::plugins::core::folder::PluginFiles;
use atelier::plugins::core::item::Item;
use atelier::plugins::core::record::Record;
use atelier::shared::dialog::Mode;
use plugins_support::{
    assert_same, with, without, Act, Computer, EVERYTHING, OLD_PLUGIN, SKILLS_ONLY,
};
use std::cell::Cell;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const SETTINGS: &str = ".claude/settings.json";

/// Does nothing more after a number of writes, as if it was killed.
struct Killed<'a> {
    disk: RealDisk<'a>,
    left: Rc<Cell<usize>>,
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

/// Kills `act` after every number of writes from `first` and runs `again`. The
/// files then have to be those after `act` was not killed.
fn assert_goes_on(before: impl Fn(&mut Computer), act: &Act, again: &Act, first: usize) {
    assert_goes_on_after(before, act, |_| {}, again, first);
}

/// `between` runs after the command was killed.
fn assert_goes_on_after(
    before: impl Fn(&mut Computer),
    act: &Act,
    between: impl Fn(&Computer),
    again: &Act,
    first: usize,
) {
    let prepared = || {
        let mut computer = Computer::new();
        computer.write(".claude/CLAUDE.md", "# mine\n");
        computer.write(".claude/settings.json", "{\n  \"a\": 1\n}\n");
        before(&mut computer);
        computer
    };
    let whole = prepared();
    whole.done(act);
    let expected = whole.files();

    for writes in first.. {
        let left = Rc::new(Cell::new(writes));
        let computer = prepared();
        let ran = computer.run_on(|disk| Box::new(Killed { disk, left }), Mode::Apply, act, "");
        let was_killed = ran.text.contains("killed");
        between(&computer);
        let ran = computer.run(again);
        assert_eq!(ran.code, Some(0), "after {writes}: {}", ran.text);
        assert_same(
            &computer.files(),
            &expected,
            &format!("after {writes} writes"),
        );
        if !was_killed {
            assert!(writes > 2, "nothing was written");
            return;
        }
    }
}

#[test]
fn an_install_goes_on() {
    assert_goes_on(|_| {}, &EVERYTHING, &EVERYTHING, 0);
}

#[test]
fn an_install_goes_on_without_the_choice() {
    // The choice is the first write.
    assert_goes_on(|_| {}, &EVERYTHING, &SKILLS_ONLY, 1);
}

fn with_everything(computer: &mut Computer) {
    computer.done(&EVERYTHING);
}

const LESS: Act = without(&[Item::Rules, Item::Guard, Item::AgentTeams, Item::Style]);

#[test]
fn another_choice_goes_on() {
    assert_goes_on(with_everything, &LESS, &LESS, 0);
}

#[test]
fn an_update_goes_on_with_another_choice() {
    assert_goes_on(with_everything, &LESS, &Act::Update, 1);
}

/// An update does not put back the link that the uninstall removed.
fn assert_stays_removed(computer: &Computer) {
    let link = ".claude/skills/atelier";
    let had_link = computer.has(link);
    computer.run(&Act::Update);
    assert!(had_link || !computer.has(link));
}

#[test]
fn an_uninstall_goes_on() {
    assert_goes_on(with_everything, &Act::Uninstall, &Act::Uninstall, 0);
}

#[test]
fn an_uninstall_goes_on_after_an_update() {
    let act = Act::Uninstall;
    assert_goes_on_after(with_everything, &act, assert_stays_removed, &act, 0);
}

fn with_the_old_plugin(computer: &mut Computer) {
    computer.done(&with(&[Item::Style, Item::Rules, Item::AgentTeams]));
    computer.claude.installed = vec![OLD_PLUGIN];
}

#[test]
fn an_uninstall_beside_the_old_plugin_goes_on() {
    let act = Act::Uninstall;
    let without_a_rest = |computer: &mut Computer| {
        computer.done(&with(&[Item::Style, Item::Rules]));
        computer.claude.installed = vec![OLD_PLUGIN];
    };
    assert_goes_on_after(without_a_rest, &act, assert_stays_removed, &act, 0);
}

#[test]
fn an_uninstall_that_leaves_something_goes_on() {
    let act = Act::Uninstall;
    assert_goes_on_after(with_the_old_plugin, &act, assert_stays_removed, &act, 0);
}

#[test]
fn the_rest_of_an_uninstall_goes_on_and_nothing_comes_back() {
    let with_the_rest = |computer: &mut Computer| {
        with_the_old_plugin(computer);
        computer.done(&Act::Uninstall);
        computer.claude.installed.clear();
    };
    let nothing_comes_back = |computer: &Computer| {
        let before = computer.files();
        let ran = computer.status();
        assert_eq!(ran.code, Some(0), "{}", ran.text);
        assert_eq!(computer.status_of("skills"), "NOT_INSTALLED");
        computer.done(&Act::Update);
        assert_same(&computer.files(), &before, "");
    };
    let act = Act::Uninstall;
    assert_goes_on_after(with_the_rest, &act, nothing_comes_back, &act, 0);
}

#[test]
fn leaving_out_what_an_earlier_version_installed_goes_on() {
    let without_a_record = |computer: &mut Computer| {
        computer.done(&with(&[Item::Rules, Item::Guard]));
        fs::remove_dir_all(computer.path(".atelier")).unwrap();
        fs::remove_dir_all(computer.path(".claude/skills")).unwrap();
    };
    let act = without(&[Item::Rules, Item::Guard]);
    assert_goes_on(without_a_record, &act, &act, 0);
}

/// Another program writes while the command changes `file`, or places a folder
/// in it.
struct Meddled<'a> {
    disk: RealDisk<'a>,
    file: PathBuf,
    meanwhile: Rc<dyn Fn(&Path)>,
}

impl Disk for Meddled<'_> {
    fn back_up(&self, file: &Path, content: &str) -> Result<PathBuf, String> {
        let backup = self.disk.back_up(file, content)?;
        if file == self.file {
            (self.meanwhile)(file);
        }
        Ok(backup)
    }
    fn replace(&self, file: &Path, before: Option<&str>, after: &str) -> Result<(), String> {
        self.disk.replace(file, before, after)
    }
    fn remove_file(&self, file: &Path, before: &str) -> Result<(), String> {
        if file == self.file {
            (self.meanwhile)(file);
        }
        self.disk.remove_file(file, before)
    }
    fn place_folder(&self, folder: &Path, files: &PluginFiles) -> Result<(), String> {
        if folder.starts_with(&self.file) {
            (self.meanwhile)(folder);
        }
        self.disk.place_folder(folder, files)
    }
    fn remove_folder(&self, folder: &Path) -> Result<(), String> {
        self.disk.remove_folder(folder)
    }
    fn point(&self, link: &Path, target: &Path) -> Result<(), String> {
        self.disk.point(link, target)
    }
    fn remove_link(&self, link: &Path) -> Result<(), String> {
        self.disk.remove_link(link)
    }
    fn remove_empty_folder(&self, folder: &Path) {
        self.disk.remove_empty_folder(folder);
    }
    fn save(&self, record: Option<&Record>) -> Result<(), String> {
        self.disk.save(record)
    }
}

/// Runs `act` while another program writes as soon as `file` is changed.
fn meddled(computer: &Computer, act: &Act, file: &str, meanwhile: impl Fn(&Path) + 'static) {
    let (file, meanwhile) = (computer.path(file), Rc::new(meanwhile));
    let ran = computer.run_on(
        |disk| {
            Box::new(Meddled {
                disk,
                file,
                meanwhile,
            })
        },
        Mode::Apply,
        act,
        "",
    );
    assert_eq!(ran.code, Some(1), "{}", ran.text);
}

#[test]
fn what_another_program_saved_meanwhile_stays() {
    let computer = Computer::new();
    computer.write(SETTINGS, "{}");
    meddled(&computer, &with(&[Item::Guard]), SETTINGS, |file| {
        fs::write(file, "{\"saved\": \"meanwhile\"}").unwrap();
    });
    assert_eq!(computer.settings()["saved"], "meanwhile");
    assert_eq!(computer.run(&SKILLS_ONLY).code, Some(0));
    assert_eq!(computer.settings()["saved"], "meanwhile");
    assert_eq!(computer.status_of("guard"), "ENFORCED");

    computer.done(&with(&[Item::Rules]));
    let rule = ".claude/rules/atelier/spec-writing.md";
    meddled(&computer, &Act::Uninstall, rule, |file| {
        fs::write(file, "meanwhile").unwrap();
    });
    assert_eq!(computer.read(rule), "meanwhile");
}

#[test]
fn an_agent_team_setting_that_the_user_made_meanwhile_stays() {
    let own = r#"{"env": {"CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS": "1"}}"#;
    let computer = Computer::new();
    computer.write(SETTINGS, "{}");
    meddled(
        &computer,
        &with(&[Item::AgentTeams]),
        SETTINGS,
        move |file| {
            fs::write(file, own).unwrap();
        },
    );
    computer.done(&SKILLS_ONLY);
    computer.done(&Act::Uninstall);
    assert_eq!(computer.read(SETTINGS), own);
}

#[test]
fn a_link_that_the_user_made_meanwhile_stays() {
    let link = ".claude/skills/atelier";
    let computer = Computer::new();
    computer.write("mine/SKILL.md", "mine");
    let (mine, place) = (computer.path("mine"), computer.path(link));
    let make_own = move |_: &Path| {
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        let _ = fs::remove_file(&place);
        symlink(&mine, &place).unwrap();
    };
    meddled(&computer, &SKILLS_ONLY, ".atelier/agents", make_own.clone());
    assert_eq!(computer.read(&format!("{link}/SKILL.md")), "mine");

    fs::remove_file(computer.path(link)).unwrap();
    computer.done(&with(&[Item::Guard]));
    meddled(&computer, &Act::Uninstall, SETTINGS, make_own);
    assert_eq!(computer.read(&format!("{link}/SKILL.md")), "mine");
}

#[test]
fn nothing_is_written_without_a_backup() {
    use std::os::unix::fs::PermissionsExt as _;
    let computer = Computer::new();
    computer.write("dotfiles/settings.json", "{}");
    let real = computer.path("dotfiles/settings.json");
    let link = computer.path(".claude/settings.json");
    symlink(real, link).unwrap();
    let folder = computer.path("dotfiles");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
    let ran = computer.run(&with(&[Item::Guard]));
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(ran.code, Some(1), "{}", ran.text);
    assert_eq!(computer.read("dotfiles/settings.json"), "{}");
}
