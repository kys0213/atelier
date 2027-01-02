//! How the installation stands.

use crate::git::core::guard_registration::UserGuards;
use crate::plugins::core::claude::{old_removal_command, Listed, OldPlugin, Own};
use crate::plugins::core::folder::{PlacedFolder, PluginFiles};
use crate::plugins::core::item::{Item, Items};
use crate::plugins::core::layout::Layout;
use crate::plugins::core::plan::{INSTALL, RESTORE};
use crate::plugins::core::record::Record;
use crate::plugins::core::released::Origin;
use crate::plugins::core::settings::Settings;
use crate::plugins::core::state::{Link, State, Text};
use crate::shared::text::escape_unprintable;
use std::fmt;

pub const SKILLS: &str = "skills";
const UPDATE: &str = "atelier plugins update";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    Enforced,
    Modified,
    Disabled,
    NotInstalled,
    Outdated,
    Shadowed,
    Missing,
    Unknown,
}

impl Status {
    fn name(self) -> &'static str {
        match self {
            Status::Ok => "OK",
            Status::Enforced => "ENFORCED",
            Status::Modified => "MODIFIED",
            Status::Disabled => "DISABLED",
            Status::NotInstalled => "NOT_INSTALLED",
            Status::Outdated => "OUTDATED",
            Status::Shadowed => "SHADOWED",
            Status::Missing => "MISSING",
            Status::Unknown => "UNKNOWN",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// `skills`, or the name of an item.
    pub name: &'static str,
    pub status: Status,
    /// What the user can read beside it.
    pub detail: String,
}

impl Line {
    fn new(name: &'static str, status: Status, detail: impl Into<String>) -> Self {
        Line {
            name,
            status,
            detail: detail.into(),
        }
    }

    /// Whether something is left for the user.
    pub fn needs_action(&self) -> bool {
        match self.status {
            Status::Ok | Status::Enforced | Status::NotInstalled => false,
            Status::Modified | Status::Disabled => self.name == Item::Guard.name(),
            Status::Outdated | Status::Shadowed | Status::Missing | Status::Unknown => true,
        }
    }
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "claude-code/{}={}", self.name, self.status.name())?;
        if !self.detail.is_empty() {
            write!(f, " ({})", escape_unprintable(&self.detail))?;
        }
        Ok(())
    }
}

/// Every line with the same answer.
pub fn unknown(why: &str) -> Vec<Line> {
    let names = Item::ALL.map(Item::name);
    std::iter::once(SKILLS)
        .chain(names)
        .map(|name| Line::new(name, Status::Unknown, why))
        .collect()
}

pub struct Inspection<'a> {
    pub layout: &'a Layout,
    pub state: &'a State,
    pub record: Option<&'a Record>,
    pub listed: &'a Listed,
    /// Why the CLI that the hooks start does not run.
    pub cli: Result<(), String>,
}

type Judged = (Status, String);

impl Inspection<'_> {
    pub fn lines(&self) -> Vec<Line> {
        let items = self.record.map(Record::items).unwrap_or_default();
        let plugin = self.plugin(&items);
        let mut lines = vec![Line::new(SKILLS, plugin.0, plugin.1.clone())];
        lines.extend(Item::ALL.map(|item| {
            let (status, detail) = match item {
                // It tells whether calls are blocked, whoever registered it.
                Item::Guard => self.guard(items.contains(&item)),
                _ if !items.contains(&item) => (Status::NotInstalled, String::new()),
                _ if self.is_moving() => plugin.clone(),
                Item::Rules => self.rules(),
                Item::AgentTeams => self.agent_teams(),
                Item::Style => plugin.clone(),
                Item::PushCheck | Item::ModelCheck => self.plugin_hook(&plugin),
            };
            Line::new(item.name(), status, detail)
        }));
        lines
    }

    fn is_moving(&self) -> bool {
        self.record.is_some_and(Record::is_moving)
    }

    fn plugin(&self, items: &Items) -> Judged {
        if self.is_moving() {
            let detail =
                format!("옛 플러그인에서 옮기는 일이 끝나지 않았습니다. 이어서 하려면: {INSTALL}");
            return (Status::Unknown, detail);
        }
        let link = self.layout.link();
        let missing = |why: &str| {
            let detail = format!("{}: {why}. 다시 놓으려면: {INSTALL}", link.display());
            (Status::Missing, detail)
        };
        let is_recorded = self.record.is_some_and(|record| !record.is_removed);
        let folder = match &self.state.link {
            Link::None | Link::Other if !is_recorded => {
                return (Status::NotInstalled, String::new())
            }
            Link::None => return missing("링크가 없습니다"),
            Link::Broken => return missing("링크가 끊겼습니다"),
            Link::Other => return missing("atelier가 만들지 않은 것이 있습니다"),
            Link::Unreadable(why) => return (Status::Unknown, why.clone()),
            Link::Own(folder) => folder,
        };
        self.loaded(folder, items)
    }

    fn loaded(&self, folder: &PlacedFolder, items: &Items) -> Judged {
        let plugins = match self.listed {
            Listed::Plugins(plugins) => plugins,
            Listed::NoClaude(why) | Listed::Failed(why) => return (Status::Unknown, why.clone()),
        };
        let version = folder.version().to_string();
        if plugins.own != Some(Own::On) && !plugins.from_marketplaces.is_empty() {
            let ids = plugins.from_marketplaces.join(", ");
            let mut detail = format!("{ids} 플러그인이 설치되어 있어 이 스킬은 로드되지 않습니다");
            if plugins.others().is_empty() {
                let problem = plugins.old.as_ref().and_then(OldPlugin::problem);
                detail += &match problem {
                    None => format!(". 옛 플러그인을 바꾸려면: {INSTALL}{}", self.way_back()),
                    Some(problem) => format!(
                        ". {problem}. 이 스킬을 쓰려면 옛 플러그인을 지우세요: {}{}",
                        old_removal_command(),
                        self.way_back()
                    ),
                };
            }
            return (Status::Shadowed, detail);
        }
        let settings = self.layout.settings();
        if let (Some(Own::On | Own::Broken(_)), Some(left_over)) =
            (&plugins.own, self.state.old_left_over(&settings, plugins))
        {
            return (Status::Unknown, format!("{version}, {left_over}"));
        }
        match &plugins.own {
            Some(Own::On) => {}
            Some(Own::Broken(why)) => {
                let detail = format!("{version}, Claude Code가 온전히 로드하지 못했습니다: {why}");
                return (Status::Unknown, detail);
            }
            Some(Own::Off) => {
                return (
                    Status::Disabled,
                    format!("{version}, Claude Code의 /plugin에서 껐습니다"),
                )
            }
            None => {
                return (
                    Status::Unknown,
                    "Claude Code의 플러그인 목록에 없습니다. Claude Code를 업데이트하세요. 조직의 관리 설정이 막았을 수도 있습니다"
                        .to_string(),
                )
            }
        }
        if !folder.is_intact {
            let path = self.layout.folder(&folder.name);
            return (Status::Modified, format!("{version}, {}", path.display()));
        }
        if folder.name != PluginFiles::new(items).folder_name() {
            return (
                Status::Outdated,
                format!(
                    "{version}, 바이너리는 {}. {UPDATE}",
                    env!("CARGO_PKG_VERSION")
                ),
            );
        }
        (Status::Ok, version)
    }

    /// A restoration can have stopped after the old plugin was installed.
    fn way_back(&self) -> String {
        match self.record.is_some_and(|record| record.moved.is_some()) {
            true => format!(". 옛 플러그인과 그 규칙으로 되돌리려면: {RESTORE}"),
            false => String::new(),
        }
    }

    fn plugin_hook(&self, plugin: &Judged) -> Judged {
        if plugin.0 != Status::Ok {
            return plugin.clone();
        }
        if let Err(why) = &self.cli {
            return (Status::Unknown, cli_fails(why));
        }
        match &self.state.settings {
            Ok(settings) => match settings.hooks_are_off() {
                Some(why) => (Status::Disabled, why),
                None => plugin.clone(),
            },
            Err(why) => (Status::Unknown, why.clone()),
        }
    }

    fn rules(&self) -> Judged {
        let mut found = Vec::new();
        let block = (self.layout.claude_md(), self.state.claude_md.block());
        let files = self.state.rules.iter();
        let files = files.map(|rule| (self.layout.policy_rule(rule.name), rule.text()));
        for (path, text) in std::iter::once(block).chain(files) {
            match text {
                Ok(text) => found.push((path.display().to_string(), text)),
                Err(why) => return (Status::Unknown, why),
            }
        }
        let paths = |wanted: &dyn Fn(&Text) -> bool| {
            let paths = found.iter().filter(|(_, text)| wanted(text));
            let paths: Vec<&str> = paths.map(|(path, _)| path.as_str()).collect();
            paths.join(", ")
        };
        let is_absent = |text: &Text| *text == Text::Absent;
        let rules_gone = found[1..].iter().all(|(_, text)| is_absent(text));
        if is_absent(&found[0].1) || rules_gone {
            let detail = format!("없음: {}. 다시 놓으려면: {INSTALL}", paths(&is_absent));
            return (Status::Missing, detail);
        }
        let old = paths(&|text| *text == Text::Found(Origin::Old));
        if !old.is_empty() {
            return (Status::Outdated, format!("{old}. {UPDATE}"));
        }
        let changed = paths(&|text| is_absent(text) || *text == Text::Found(Origin::User));
        match changed.is_empty() {
            true => (Status::Ok, String::new()),
            false => (Status::Modified, changed),
        }
    }

    fn guard(&self, is_chosen: bool) -> Judged {
        let settings = match &self.state.settings {
            Ok(settings) => settings,
            Err(why) => return (Status::Unknown, why.clone()),
        };
        let written = self.record.map(|record| record.written.guard.as_slice());
        let written = written.unwrap_or_default();
        let found = settings.guards(written);
        if found == UserGuards::default() {
            return match is_chosen {
                true => (Status::Missing, format!("다시 놓으려면: {INSTALL}")),
                false => (Status::NotInstalled, String::new()),
            };
        }
        let path = self.layout.settings();
        let path = path.display();
        if !found.changed.is_empty() || !found.is_complete() {
            let detail = format!("{path} 의 등록이 atelier가 쓴 것과 다릅니다");
            return (Status::Modified, detail);
        }
        if let Some(why) = settings.hooks_are_off() {
            return (Status::Disabled, why);
        }
        if !is_current(settings) {
            return (
                Status::Outdated,
                "옛 형식입니다. atelier git setup guard --project-dir . --scope user --existing-only"
                    .to_string(),
            );
        }
        if let Err(why) = &self.cli {
            return (Status::Unknown, cli_fails(why));
        }
        (
            Status::Enforced,
            "저장소 설정, 관리 설정, 실행 인자가 hook을 껐는지와, 개인 설정 파일의 다른 값이 틀려 Claude Code가 그 파일을 적용하지 않았는지는 알 수 없습니다".to_string(),
        )
    }

    fn agent_teams(&self) -> Judged {
        match &self.state.settings {
            Err(why) => (Status::Unknown, why.clone()),
            Ok(settings) => match settings.agent_teams() {
                Some(true) => (Status::Ok, String::new()),
                Some(false) => (
                    Status::Modified,
                    format!("{} 에 다른 값이 있습니다", self.layout.settings().display()),
                ),
                None => (Status::Missing, format!("다시 놓으려면: {INSTALL}")),
            },
        }
    }
}

fn cli_fails(why: &str) -> String {
    format!("~/.local/bin/atelier를 실행할 수 없습니다: {why}")
}

/// Whether `git setup guard` would leave the guards as they are.
fn is_current(settings: &Settings) -> bool {
    let mut after = settings.clone();
    after.set_guards(true).is_ok() && after == *settings
}
