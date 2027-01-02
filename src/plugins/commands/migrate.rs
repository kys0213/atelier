//! Replacing the old plugin. Claude Code loads the old plugin or the skills,
//! never both, and the old plugin comes back when the skills do not load.

use super::place::Tools;
use crate::plugins::core::apply::{Applier, Done};
use crate::plugins::core::claude::{
    old_marketplace, old_removal_command, ClaudeCode, Listed, OldPlugin, Own, Plugins,
    OLD_REPOSITORY,
};
use crate::plugins::core::item::{Item, Items};
use crate::plugins::core::plan::{Plan, Planner, Request};
use crate::plugins::core::record::{Moved, Record, Written};
use crate::plugins::core::settings::Settings;
use crate::plugins::core::state::{Link, State, Text};
use crate::shared::output::Output;
use crate::status::core::old_plugin::PLUGIN_ID;
use std::path::Path;

const AGENT_TEAMS_OFF: [&str; 2] = ["--config", "agent_teams=false"];

/// What the user can run without atelier.
pub fn reinstall_command(has_agent_teams: bool) -> String {
    let command = format!("claude plugin install atelier --marketplace {OLD_REPOSITORY}");
    match has_agent_teams {
        true => command,
        false => format!("{command} {}", AGENT_TEAMS_OFF.join(" ")),
    }
}

/// `plugin` names what to install. An error tells why it is not on.
pub fn install_old(
    claude: &dyn ClaudeCode,
    plugin: &[&str],
    has_agent_teams: bool,
) -> Result<OldPlugin, String> {
    let options: &[&str] = match has_agent_teams {
        true => &[],
        false => &AGENT_TEAMS_OFF,
    };
    let arguments = [plugin, options].concat();
    let installed = claude.install(&arguments);
    match Listed::by(claude, None) {
        Listed::Plugins(Plugins { old: Some(old), .. }) if old.is_on => Ok(old),
        Listed::Plugins(plugins) => Err(
            match (plugins.old.and_then(|old| old.problem()), installed) {
                (Some(problem), _) => problem,
                (None, Ok(())) => format!("{PLUGIN_ID} 이 켜지지 않았습니다"),
                (None, Err(error)) => {
                    error.told(&[&["plugin", "install"], arguments.as_slice()].concat())
                }
            },
        ),
        Listed::NoClaude(why) | Listed::Failed(why) => Err(why),
    }
}

/// Claude Code can install the plugin and leave out an option.
pub fn lost_option(tools: &Tools, has_agent_teams: bool) -> Option<String> {
    let settings = Settings::read(&tools.layout.settings());
    let is_off = settings.is_ok_and(|settings| settings.has_agent_teams_off_in(PLUGIN_ID));
    (!has_agent_teams && !is_off).then(|| {
        format!(
            "옛 플러그인의 agent_teams 옵션을 끄지 못해 agent team이 켜집니다. 끄려면: claude plugin install {PLUGIN_ID} {}",
            AGENT_TEAMS_OFF.join(" ")
        )
    })
}

/// Why it ended in the middle.
pub enum Stop {
    /// Running it again goes on.
    Halted(String),
    /// The old plugin is there as before.
    TakenBack(String),
}

impl From<String> for Stop {
    fn from(why: String) -> Self {
        Stop::Halted(why)
    }
}

pub struct Migration {
    /// `None` when an earlier run removed it.
    old: Option<OldPlugin>,
    /// The option of the old plugin.
    has_agent_teams: bool,
}

impl Migration {
    /// `None` when there is nothing to replace.
    pub fn of(plugins: &Plugins, record: Option<&Record>, state: &State) -> Option<Self> {
        let old = plugins.old.clone();
        let started = record.filter(|record| record.is_moving());
        let started = started.and_then(|record| record.moved.as_ref());
        if old.is_none() && started.is_none() {
            return None;
        }
        let settings = state.settings.as_ref();
        let is_off = settings.is_ok_and(|settings| settings.has_agent_teams_off_in(PLUGIN_ID));
        // Claude Code removes the option together with the plugin.
        let has_agent_teams = match (&old, started) {
            (None, Some(moved)) => moved.agent_teams,
            _ => !is_off,
        };
        Some(Migration {
            old,
            has_agent_teams,
        })
    }

    /// What the old plugin always did, and what is there of the rest.
    pub fn inherited(&self, state: &State) -> Items {
        let has_rules = matches!(state.claude_md.block(), Ok(Text::Found(_)));
        let has_guard = state.unchanged().contains(&Item::Guard);
        let items = [
            (Item::Style, true),
            (Item::PushCheck, true),
            (Item::ModelCheck, true),
            (Item::AgentTeams, self.has_agent_teams),
            (Item::Rules, has_rules),
            (Item::Guard, has_guard),
        ];
        let items = items.into_iter().filter(|(_, is_used)| *is_used);
        items.map(|(item, _)| item).collect()
    }

    /// Gives back what was found to be right. An error tells everything that
    /// is wrong.
    pub fn check(&self, tools: &Tools, state: &State) -> Result<Vec<String>, Vec<String>> {
        let mut wrong = Vec::new();
        if let Link::Own(folder) = &state.link {
            if !folder.is_intact {
                wrong.push(format!(
                    "{} 의 파일을 고쳐서 옛 플러그인을 대신할 수 없습니다. 고친 내용을 옮긴 뒤 {} 링크를 지우고 다시 실행하세요",
                    tools.layout.folder(&folder.name).display(),
                    tools.layout.link().display()
                ));
            }
        }
        let Some(old) = &self.old else {
            return match wrong.is_empty() {
                true => Ok(vec!["옛 플러그인은 이미 지웠습니다".to_string()]),
                false => Err(wrong),
            };
        };
        wrong.extend(old.problem().map(|problem| {
            format!(
                "{problem}. 설정을 이어받으려면 Claude Code의 /plugin에서 켜거나 오류를 고친 뒤 다시 실행하세요. 이어받지 않고 새로 설치하려면 먼저 지우세요: {}",
                old_removal_command()
            )
        }));
        let market = old_marketplace(tools.claude).unwrap_or_else(|why| {
            wrong.push(why);
            String::new()
        });
        match &state.settings {
            Ok(settings) => {
                let usual = "plugins/cache/kys-claude-plugin/atelier".to_string();
                let folders = [Some(usual), Some(market.clone()), old.folder.clone()];
                let folders: Vec<String> = folders
                    .into_iter()
                    .flatten()
                    .filter(|folder| !folder.is_empty())
                    .collect();
                let is_inside = |command: &str| folders.iter().any(|own| command.contains(own));
                wrong.extend(settings.hooks_where(is_inside).iter().map(|hook| {
                    format!(
                        "{} 에 옛 플러그인의 파일을 실행하는 hook이 있어, 옛 플러그인을 지우면 실패합니다. 먼저 지우세요: {hook}",
                        tools.layout.settings().display()
                    )
                }));
            }
            Err(why) => wrong.push(why.clone()),
        }
        if !wrong.is_empty() {
            return Err(wrong);
        }
        Ok(vec![
            format!("옛 플러그인이 켜져 있음: {PLUGIN_ID} {}", old.version),
            "이름이 같은 다른 플러그인이 없음".to_string(),
            "Claude Code가 새 스킬을 로드함".to_string(),
            "~/.local/bin/atelier가 실행됨".to_string(),
            "개인 설정을 읽을 수 있고, 옛 플러그인의 파일을 실행하는 hook이 없음".to_string(),
            format!("옛 플러그인을 다시 설치할 수 있음: {market}"),
        ])
    }

    /// What will be done to the old plugin.
    pub fn told(&self) -> Option<String> {
        let old = self.old.as_ref()?;
        Some(format!(
            "{PLUGIN_ID} {} 을 지우고 이 스킬로 바꿉니다",
            old.version
        ))
    }

    /// The record that the replacing goes on with.
    pub fn started(&self, tools: &Tools, before: Option<Record>, state: &State) -> Record {
        let mut record = before.clone().unwrap_or_else(|| tools.new_record());
        if let Some(old) = &self.old {
            if !record.is_moving() {
                record.start_moving(before, state);
            }
            let moved = record.moved.get_or_insert_with(Moved::default);
            moved.version = old.version.clone();
            moved.agent_teams = self.has_agent_teams;
        }
        record
    }

    /// Gives back what is left for the user as well.
    pub fn carry_out(
        &self,
        tools: &Tools,
        plan: &Plan,
        request: &Request,
        before: Option<Record>,
        output: &mut Output,
    ) -> Result<(Done, Vec<String>), Stop> {
        let applier = Applier {
            layout: tools.layout,
            disk: tools.disk,
        };
        let written = before.as_ref().map(|record| record.written.clone());
        let state = State::read(tools.layout, &written.unwrap_or_default());
        let mut record = self.started(tools, before, &state);
        let mut backups = Vec::new();
        if self.old.is_some() {
            if let Some(text) = state.settings?.text() {
                let settings = tools.layout.settings();
                backups.push(tools.disk.back_up(&settings, text)?);
            }
        }
        applier.place(plan, &mut record)?;
        self.switch(tools, &record, output)?;

        // Claude Code wrote the settings again.
        let state = State::read(tools.layout, &record.written);
        let planner = Planner {
            layout: tools.layout,
            state: &state,
            record: Some(&record),
            has_old_plugin: false,
        };
        let plan = planner.plan(request).map_err(|why| why.join(", "))?;
        let todo = plan.todo.clone();
        let mut done = applier.finish(plan, record)?;
        done.backups.splice(0..0, backups);
        Ok((done, todo))
    }

    /// Only the skills load after it.
    fn switch(&self, tools: &Tools, record: &Record, output: &mut Output) -> Result<(), Stop> {
        let mut removed = Ok(());
        if self.old.is_some() {
            match Listed::by(tools.claude, None) {
                Listed::Plugins(plugins) if plugins.own.is_some() => {}
                Listed::Plugins(_) => {
                    take_back(tools, record)?;
                    return Err(Stop::TakenBack(
                        "Claude Code의 플러그인 목록에 새 스킬이 나오지 않아 옛 플러그인을 지우지 않았습니다"
                            .to_string(),
                    ));
                }
                Listed::NoClaude(why) | Listed::Failed(why) => return Err(why.into()),
            }
            output.line(&format!(
                "옛 플러그인을 지웁니다. 도중에 끊겨 스킬이 없으면 이 명령으로 되살릴 수 있습니다\n  {}",
                reinstall_command(self.has_agent_teams)
            ));
            removed = tools.claude.uninstall(PLUGIN_ID);
        }
        match Listed::by(tools.claude, None) {
            Listed::Plugins(plugins) if plugins.old.is_some() => {
                let why = removed.err();
                let why = why
                    .map(|error| error.told(&["plugin", "uninstall", PLUGIN_ID]))
                    .unwrap_or_default();
                Err(format!("옛 플러그인이 지워지지 않아 그대로 동작합니다. {why}").into())
            }
            Listed::Plugins(plugins) if plugins.own == Some(Own::On) => Ok(()),
            Listed::Plugins(_) => Err(self.bring_back(tools, record)),
            Listed::NoClaude(why) | Listed::Failed(why) => Err(why.into()),
        }
    }

    fn bring_back(&self, tools: &Tools, record: &Record) -> Stop {
        if let Err(why) = install_old(tools.claude, &[PLUGIN_ID], self.has_agent_teams) {
            return Stop::Halted(format!(
                "새 스킬이 로드되지 않고 옛 플러그인도 다시 설치하지 못했습니다: {why}. 직접 설치하려면: {}",
                reinstall_command(self.has_agent_teams)
            ));
        }
        let lost = lost_option(tools, self.has_agent_teams);
        let lost = lost.map(|lost| format!(". {lost}")).unwrap_or_default();
        match take_back(tools, record) {
            Ok(()) => Stop::TakenBack(format!(
                "새 스킬이 로드되지 않아 옛 플러그인을 다시 설치했습니다{lost}"
            )),
            Err(why) => Stop::Halted(why),
        }
    }
}

/// As before the migration, apart from folders that nobody loads. After a change
/// of the rules or the settings it stays under way, so that they can be restored.
fn take_back(tools: &Tools, record: &Record) -> Result<(), String> {
    let moved = record.moved.as_ref();
    let before = moved.and_then(|moved| moved.before.as_deref());
    let nothing = Written::default();
    let before_outside = before.map_or(&nothing, |before| &before.written).outside();
    if record.written.outside() != before_outside {
        return Ok(());
    }
    let current = tools.layout.current();
    match moved.and_then(Moved::folder_before) {
        Some(folder) => tools.disk.point(&current, Path::new(folder))?,
        None => {
            tools.disk.remove_link(&tools.layout.link())?;
            tools.disk.remove_link(&current)?;
        }
    }
    tools.disk.save(before)
}
