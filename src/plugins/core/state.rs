//! What is there now.

use crate::assets;
use crate::drift::core::types::{template_policy_rule_rel, POLICY_RULES};
use crate::plugins::core::block;
use crate::plugins::core::claude::Plugins;
use crate::plugins::core::folder::PlacedFolder;
use crate::plugins::core::item::{Item, Items};
use crate::plugins::core::layout::Layout;
use crate::plugins::core::record::Written;
use crate::plugins::core::released::{digest, origin, Origin, BLOCK};
use crate::plugins::core::settings::Settings;
use crate::status::core::old_plugin::PLUGIN_ID;
use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// `None` when there is no file. A link that leads nowhere is an error.
pub fn read_text(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound && !path.is_symlink() => Ok(None),
        Err(e) if e.kind() == ErrorKind::InvalidData => {
            Err(format!("{}: UTF-8이 아닙니다", path.display()))
        }
        Err(e) => Err(format!("{}: 읽을 수 없습니다 ({e})", path.display())),
    }
}

/// What is at the place of the link in Claude Code's skills folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    None,
    Own(PlacedFolder),
    /// A link atelier made that leads to no folder.
    Broken,
    /// Something atelier did not make.
    Other,
    Unreadable(String),
}

pub fn made_by_others(link: &Path) -> String {
    format!(
        "{} 에 atelier가 만들지 않은 것이 있습니다. 옮기거나 지운 뒤 다시 실행하세요",
        link.display()
    )
}

impl Link {
    pub fn read(layout: &Layout) -> Self {
        let link = layout.link();
        let target = match fs::read_link(&link) {
            Ok(target) => target,
            Err(e) if e.kind() == ErrorKind::NotFound => return Link::None,
            Err(e) if e.kind() == ErrorKind::InvalidInput => return Link::Other,
            Err(e) => return Link::Unreadable(format!("{}: {e}", link.display())),
        };
        let real = fs::canonicalize(&link);
        let is_inside = |own: std::io::Result<std::path::PathBuf>| match (&real, own) {
            (Ok(real), Ok(own)) => real.starts_with(own),
            _ => false,
        };
        if !target.starts_with(layout.own()) && !is_inside(fs::canonicalize(layout.own())) {
            return Link::Other;
        }
        match real {
            Ok(folder) => match PlacedFolder::read(&folder) {
                Ok(folder) => Link::Own(folder),
                Err(why) => Link::Unreadable(why),
            },
            Err(_) => Link::Broken,
        }
    }
}

/// A file or a block that atelier may have written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Text {
    Absent,
    Found(Origin),
}

pub struct RuleFile {
    pub name: &'static str,
    /// What atelier writes.
    pub original: &'static str,
    /// What is in the file.
    pub content: Result<Option<String>, String>,
    recorded: Option<String>,
}

impl RuleFile {
    pub fn text(&self) -> Result<Text, String> {
        Ok(match self.content.as_ref().map_err(String::clone)? {
            None => Text::Absent,
            Some(content) => Text::Found(origin(
                self.name,
                content,
                self.original,
                self.recorded.as_deref(),
            )),
        })
    }
}

pub struct ClaudeMd {
    /// What is in the file.
    pub content: Result<Option<String>, String>,
    recorded: Option<String>,
}

impl ClaudeMd {
    pub fn block(&self) -> Result<Text, String> {
        let content = self.content.as_ref().map_err(String::clone)?;
        let found = block::find(content.as_deref().unwrap_or_default());
        Ok(match found.map_err(|why| format!("CLAUDE.md: {why}"))? {
            None => Text::Absent,
            Some(found) => Text::Found(origin(
                BLOCK,
                found.text,
                block::template(),
                self.recorded.as_deref(),
            )),
        })
    }
}

pub struct State {
    pub link: Link,
    pub claude_md: ClaudeMd,
    pub rules: Vec<RuleFile>,
    /// The files of recorded rules that this version does not know.
    pub unknown_rules: Vec<PathBuf>,
    pub settings: Result<Settings, String>,
}

impl State {
    pub fn read(layout: &Layout, written: &Written) -> Self {
        let rules = POLICY_RULES.iter().map(|name| RuleFile {
            name,
            original: assets::content(&template_policy_rule_rel(name))
                .expect("the policy rules are built in"),
            content: read_text(&layout.policy_rule(name)),
            recorded: written.rules.get(*name).cloned(),
        });
        State {
            link: Link::read(layout),
            claude_md: ClaudeMd {
                content: read_text(&layout.claude_md()),
                recorded: written.block.clone(),
            },
            rules: rules.collect(),
            unknown_rules: written
                .rules
                .keys()
                .filter(|name| !POLICY_RULES.contains(&name.as_str()))
                .map(|name| layout.policy_rule(name))
                .filter(|path| path.symlink_metadata().is_ok())
                .collect(),
            settings: Settings::read(&layout.settings()),
        }
    }

    /// Whether the settings name the plugin from the old marketplace.
    pub fn names_old_plugin(&self) -> bool {
        let settings = self.settings.as_ref();
        settings.is_ok_and(|settings| settings.names_plugin(PLUGIN_ID))
    }

    /// How to get rid of an old plugin that is named in the settings at `path`
    /// and not installed.
    pub fn old_left_over(&self, path: &Path, plugins: &Plugins) -> Option<String> {
        let settings = self.settings.as_ref().ok()?;
        if plugins.has_old() || !settings.names_plugin(PLUGIN_ID) {
            return None;
        }
        let comes_back = match settings.turns_on(PLUGIN_ID) {
            true => ". 그대로 두면 Claude Code가 옛 플러그인을 다시 설치할 수 있습니다",
            false => "",
        };
        Some(format!(
            "옛 플러그인은 개인 설정에 설치되어 있지 않은데 {} 에 남아 있습니다. `enabledPlugins`에서 {PLUGIN_ID} 줄을 지우세요{comes_back}",
            path.display()
        ))
    }

    /// The names of the block and the rules that are there.
    pub fn there(&self) -> BTreeSet<&'static str> {
        let is_there = |text| matches!(text, Ok(Text::Found(_)));
        let rules = self.rules.iter().filter(|rule| is_there(rule.text()));
        let block = is_there(self.claude_md.block()).then_some(BLOCK);
        rules.map(|rule| rule.name).chain(block).collect()
    }

    /// The names of the block and the rules that are as atelier left them, also
    /// where it removed them.
    pub fn as_left(&self) -> BTreeSet<&'static str> {
        let is_it = |text: Option<&str>, recorded: &Option<String>| text.map(digest) == *recorded;
        let content = self.claude_md.content.as_ref().ok();
        let content = content.and_then(Option::as_deref).unwrap_or_default();
        let block = block::find(content).ok().flatten();
        let has_block = is_it(block.map(|block| block.text), &self.claude_md.recorded);
        let rules = self.rules.iter().filter(|rule| {
            let content = rule.content.as_ref().ok().and_then(Option::as_deref);
            is_it(content, &rule.recorded)
        });
        let rules = rules.map(|rule| rule.name);
        rules.chain(has_block.then_some(BLOCK)).collect()
    }

    /// What is installed as a whole and nobody changed.
    pub fn unchanged(&self) -> Items {
        let is_own = |text: Result<Text, String>| {
            matches!(text, Ok(Text::Found(Origin::Current | Origin::Old)))
        };
        let has_rules =
            is_own(self.claude_md.block()) && self.rules.iter().all(|rule| is_own(rule.text()));
        let has_guard = self.settings.as_ref().is_ok_and(|settings| {
            let guards = settings.guards(&[]);
            guards.is_complete() && guards.changed.is_empty()
        });
        let found = [(Item::Rules, has_rules), (Item::Guard, has_guard)];
        let found = found.into_iter().filter(|(_, is_found)| *is_found);
        found.map(|(item, _)| item).collect()
    }
}
