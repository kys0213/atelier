//! Commands of other parts that change the same files as `plugins`. Without a
//! record they work as if there was no `plugins`.

use super::place::lock;
use crate::ade::core::facts::Files;
use crate::assets::source::PluginSource;
use crate::drift::core::artifact::ArtifactFs;
use crate::drift::core::types::{
    template_policy_rule_rel, DriftPaths, SyncTarget, POLICY_RULES, TEMPLATE_CLAUDE_MD_REL,
};
use crate::git::commands::user_folders::is_same_file;
use crate::plugins::core::block;
use crate::plugins::core::item::Item;
use crate::plugins::core::layout::Layout;
use crate::plugins::core::plan::{INSTALL, RESTORE, UNINSTALL};
use crate::plugins::core::record::{self, Record};
use crate::plugins::core::released::{digest, Origin};
use crate::plugins::core::settings::Settings;
use crate::plugins::core::state::{State, Text};
use crate::shared::store::{AtelierHome, Document, Lock};
use crate::status::core::old_plugin::PLUGIN_ID;
use std::path::Path;

/// What is installed, and nobody else changes it while this lives.
pub struct Installed {
    layout: Layout,
    document: Document,
    record: Record,
    _lock: Lock,
}

pub enum Found {
    Nothing,
    /// Why what is installed is unknown.
    Unreadable(String),
    Installed(Box<Installed>),
}

impl Found {
    /// An error tells that another command holds the lock.
    pub fn now() -> Result<Self, String> {
        let Ok(home) = AtelierHome::new(std::env::var_os("HOME")) else {
            return Ok(Found::Nothing);
        };
        let document = Files::of(&home).record;
        match record::read(&document) {
            Ok(None) => return Ok(Found::Nothing),
            Ok(Some(record)) if record.is_removed => return Ok(Found::Nothing),
            Err(why) => return Ok(Found::Unreadable(why)),
            Ok(Some(_)) => {}
        }
        let lock = lock(&home).map_err(|error| error.to_string())?;
        Ok(match record::read(&document) {
            Ok(None) => Found::Nothing,
            Err(why) => Found::Unreadable(why),
            Ok(Some(record)) => Found::Installed(Box::new(Installed {
                layout: Layout::at(home.folder(), Path::new(&record.config_dir)),
                document,
                record,
                _lock: lock,
            })),
        })
    }
}

fn is_at(path: &str, own: &Path) -> bool {
    is_same_file(path, &own.to_string_lossy())
}

impl Installed {
    /// Call it after guards were written to `settings`. `adds` is whether the
    /// missing ones were added.
    pub fn record_guards(mut self, settings: &str, adds: bool) -> Result<(), String> {
        if !is_at(settings, &self.layout.settings()) {
            return Ok(());
        }
        let found = Settings::read(&self.layout.settings())?.guards(&self.record.written.guard);
        let mut items = self.record.items();
        if adds {
            items.insert(Item::Guard);
        }
        if !items.contains(&Item::Guard) || !found.changed.is_empty() || !found.is_complete() {
            return Ok(());
        }
        self.record.choose(&items);
        self.record.written.guard = found.own;
        self.save()
    }

    /// Why `target` must not be written from another original than the built-in
    /// one: the next `plugins update` would bring the built-in one back.
    pub fn refusal(
        &self,
        fs: &dyn ArtifactFs,
        paths: &DriftPaths,
        target: SyncTarget,
        name: Option<&str>,
    ) -> Option<String> {
        if !self.record.items().contains(&Item::Rules) {
            return None;
        }
        let differs = |rel: &str| {
            let given = paths.source.read(fs, rel);
            let own = PluginSource::BuiltIn.read(fs, rel);
            matches!((given, own), (Ok(given), Ok(own)) if given != own)
        };
        let refused = match target {
            SyncTarget::ClaudeMd => {
                let own = self.layout.claude_md();
                let is_refused = is_at(&paths.claude_md, &own) && differs(TEMPLATE_CLAUDE_MD_REL);
                is_refused.then_some(own)
            }
            SyncTarget::UserRules => POLICY_RULES
                .iter()
                .filter(|rule| name.is_none_or(|name| name == **rule))
                .filter(|rule| differs(&template_policy_rule_rel(rule)))
                .map(|rule| (paths.user_rule_copy(rule), self.layout.policy_rule(rule)))
                .find(|(given, own)| is_at(given, own))
                .map(|(_, own)| own),
        };
        refused.map(|path| {
            format!(
                "{} belongs to `atelier plugins`, and --plugin-root holds another version of it, so nothing was changed.\n{}",
                path.display(),
                self.ways_out()
            )
        })
    }

    fn ways_out(&self) -> String {
        if self.record.is_moving() {
            return format!("To finish replacing the old plugin with the skills, run: {INSTALL}");
        }
        let keep = match self.record.moved {
            Some(_) => RESTORE,
            None => UNINSTALL,
        };
        let settings = Settings::read(&self.layout.settings());
        match settings.is_ok_and(|settings| settings.names_plugin(PLUGIN_ID)) {
            true => format!(
                "Claude Code has the old plugin {PLUGIN_ID} as well.\n\
                 To keep the old plugin, run: {keep}\n\
                 To replace it with the skills, run: {INSTALL}"
            ),
            false => format!(
                "Restart a Claude Code session that started before the installation.\n\
                 To bring the file up to date, run: atelier plugins update\n\
                 To stop using these rules, run: {INSTALL} --without rules"
            ),
        }
    }

    /// Call it after rules were written.
    pub fn record_rules(mut self) -> Result<(), String> {
        if !self.record.items().contains(&Item::Rules) {
            return Ok(());
        }
        let state = State::read(&self.layout, &self.record.written);
        let is_current = |text| matches!(text, Ok(Text::Found(Origin::Current)));
        let before = self.record.clone();
        if is_current(state.claude_md.block()) {
            self.record.written.block = Some(digest(block::template()));
        }
        for rule in state.rules.iter().filter(|rule| is_current(rule.text())) {
            let digest = digest(rule.original);
            let rules = &mut self.record.written.rules;
            rules.insert(rule.name.to_string(), digest);
        }
        match self.record == before {
            true => Ok(()),
            false => self.save(),
        }
    }

    fn save(&self) -> Result<(), String> {
        record::save(&self.document, Some(&self.record)).map_err(|error| error.to_string())
    }
}
