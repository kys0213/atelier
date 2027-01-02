//! What a command will change.

use crate::drift::core::types::POLICY_RULES;
use crate::git::core::guard_registration::{UserGuards, WrittenHook};
use crate::plugins::core::block;
use crate::plugins::core::folder::PluginFiles;
use crate::plugins::core::item::{Item, Items};
use crate::plugins::core::layout::Layout;
use crate::plugins::core::record::{Record, Written};
use crate::plugins::core::released::{digest, Origin, BLOCK};
use crate::plugins::core::state::{made_by_others, Link, RuleFile, State, Text};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// What to do with an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wish {
    /// Put it there, also when the user deleted it.
    Place,
    /// Bring it up to date. What the user deleted stays away.
    Refresh,
    Remove,
    Leave,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// `items` is the whole choice. `dropped` is what the user asked to remove.
    Install {
        items: Items,
        dropped: Items,
    },
    Update,
    Uninstall,
}

impl Request {
    fn wish(&self, item: Item, record: Option<&Record>) -> Wish {
        let is_left_over = record.is_some_and(|record| record.written.has(item));
        match self {
            Request::Install { items, .. } if items.contains(&item) => Wish::Place,
            Request::Install { dropped, .. } if dropped.contains(&item) => Wish::Remove,
            Request::Update if record.is_some_and(|record| record.items().contains(&item)) => {
                Wish::Refresh
            }
            Request::Uninstall => Wish::Remove,
            Request::Install { .. } | Request::Update if is_left_over => Wish::Remove,
            Request::Install { .. } | Request::Update => Wish::Leave,
        }
    }

    /// The choice after the command.
    fn items(&self, record: Option<&Record>) -> Items {
        match self {
            Request::Install { items, .. } => items.clone(),
            Request::Update => record.map(Record::items).unwrap_or_default(),
            Request::Uninstall => Items::new(),
        }
    }
}

/// A change of one file, and what to record after it. Without a difference
/// between `before` and `after`, it is only recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub path: PathBuf,
    pub before: Option<String>,
    /// `None` when the file is removed.
    pub after: Option<String>,
    pub told: Vec<String>,
    pub wrote: Wrote,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Wrote {
    Block(Option<String>),
    Rule(&'static str, Option<String>),
    Settings {
        guard: Vec<WrittenHook>,
        agent_teams: bool,
    },
}

impl Wrote {
    pub fn turns_on_agent_teams(&self) -> bool {
        matches!(self, Wrote::Settings { agent_teams, .. } if *agent_teams)
    }

    /// The name of the block or the rule.
    pub fn rule_name(&self) -> Option<&'static str> {
        match self {
            Wrote::Block(_) => Some(BLOCK),
            Wrote::Rule(name, _) => Some(name),
            Wrote::Settings { .. } => None,
        }
    }

    /// Whether the block or the rule is in what was read from the file.
    pub fn is_in(&self, content: &str) -> bool {
        match self {
            Wrote::Block(_) => matches!(block::find(content), Ok(Some(_))),
            Wrote::Rule(..) | Wrote::Settings { .. } => true,
        }
    }

    pub fn put_in(self, written: &mut Written) {
        match self {
            Wrote::Block(digest) => written.block = digest,
            Wrote::Rule(name, Some(digest)) => {
                written.rules.insert(name.to_string(), digest);
            }
            Wrote::Rule(name, None) => {
                written.rules.remove(name);
            }
            Wrote::Settings { guard, agent_teams } => {
                written.guard = guard;
                written.agent_teams = agent_teams;
            }
        }
    }
}

impl Edit {
    /// Something that is no longer there, or that now belongs to the user.
    fn forget(path: PathBuf, content: Option<String>, wrote: Wrote) -> Self {
        Edit {
            path,
            before: content.clone(),
            after: content,
            told: Vec::new(),
            wrote,
        }
    }

    pub fn is_change(&self) -> bool {
        self.before != self.after
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FolderChange {
    /// Use a folder with these files.
    Use(PluginFiles),
    /// It is in use already.
    Keep(String),
    Unlink,
    Leave,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub items: Items,
    pub folder: FolderChange,
    pub edits: Vec<Edit>,
    /// Where the user has something else, or had it and removed it.
    pub kept: BTreeSet<String>,
    /// What stays as it is although the command is about it.
    pub left: Vec<String>,
    /// What the user has to do.
    pub todo: Vec<String>,
    /// Whether the rules and the guard are left to the old plugin.
    pub is_beside_old: bool,
    /// Whether something is left that only the record tells from the user's.
    pub keeps_record: bool,
}

impl Plan {
    pub fn changes_something(&self) -> bool {
        matches!(self.folder, FolderChange::Use(_) | FolderChange::Unlink)
            || self.edits.iter().any(Edit::is_change)
    }
}

pub struct Planner<'a> {
    pub layout: &'a Layout,
    pub state: &'a State,
    pub record: Option<&'a Record>,
    /// Whether the plugin from the old marketplace is installed. The rules and
    /// the guard are then its own.
    pub has_old_plugin: bool,
}

/// What was found out while planning.
#[derive(Default)]
pub(super) struct Draft {
    pub edits: Vec<Edit>,
    pub kept: BTreeSet<String>,
    pub left: Vec<String>,
    pub todo: Vec<String>,
    pub refused: Vec<String>,
}

/// What an earlier run did with a file or an item.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Past {
    Nothing,
    Wrote,
    /// The user had something else there.
    Kept,
}

impl Past {
    fn of(name: &str, was_written: bool, written: &Written) -> Self {
        match was_written {
            true => Past::Wrote,
            false if written.kept.contains(name) => Past::Kept,
            false => Past::Nothing,
        }
    }
}

impl Draft {
    fn keep(&mut self, name: &str, past: Past) {
        if past != Past::Wrote {
            self.kept.insert(name.to_string());
        }
    }
}

impl Planner<'_> {
    /// An error tells why nothing can be changed.
    pub fn plan(&self, request: &Request) -> Result<Plan, Vec<String>> {
        let mut draft = Draft::default();
        let items = request.items(self.record);
        let folder = self.folder(request, &items, &mut draft);
        if self.has_old_plugin {
            draft.kept = self.written().kept;
            draft.left.push(
                "옛 플러그인이 설치되어 있어 규칙, guard, agent team 설정은 그대로 둡니다"
                    .to_string(),
            );
        } else {
            self.rules(request.wish(Item::Rules, self.record), &mut draft);
            let wishes = [Item::Guard, Item::AgentTeams];
            let [guard, teams] = wishes.map(|item| request.wish(item, self.record));
            self.settings(guard, teams, &mut draft);
        }
        let mut keeps_record = false;
        if *request == Request::Uninstall {
            self.unknown_rules(&mut draft);
            let has_teams = self.has_old_plugin && self.written().agent_teams;
            keeps_record = has_teams || !self.state.unknown_rules.is_empty();
        }
        if !draft.refused.is_empty() {
            return Err(draft.refused);
        }
        Ok(Plan {
            items,
            folder,
            edits: draft.edits,
            kept: draft.kept,
            left: draft.left,
            todo: draft.todo,
            is_beside_old: self.has_old_plugin,
            keeps_record,
        })
    }

    pub(super) fn written(&self) -> Written {
        self.record
            .map(|record| record.written.clone())
            .unwrap_or_default()
    }

    pub(super) fn unknown_rules(&self, draft: &mut Draft) {
        let unknown = self.state.unknown_rules.iter();
        draft.todo.extend(unknown.map(|path| {
            format!(
                "{} 은 이 버전이 모르는 규칙이라 지우지 않습니다. 직접 지우거나, 설치한 버전의 atelier로 제거하세요",
                path.display()
            )
        }));
    }

    pub(super) fn unlink(&self, draft: &mut Draft) -> FolderChange {
        match &self.state.link {
            Link::Own(_) | Link::Broken => FolderChange::Unlink,
            Link::None | Link::Other => FolderChange::Leave,
            Link::Unreadable(why) => {
                draft.refused.push(why.clone());
                FolderChange::Leave
            }
        }
    }

    fn folder(&self, request: &Request, items: &Items, draft: &mut Draft) -> FolderChange {
        let link = self.layout.link();
        let link = link.display();
        if *request == Request::Uninstall {
            return self.unlink(draft);
        }
        let files = PluginFiles::new(items);
        let is_deleted = *request == Request::Update && self.written().folder.is_some();
        match &self.state.link {
            Link::None | Link::Broken if is_deleted => {
                draft.todo.push(format!(
                    "{link} 링크가 없거나 끊겼습니다. 다시 놓으려면: {INSTALL}"
                ));
                FolderChange::Leave
            }
            Link::None | Link::Broken => FolderChange::Use(files),
            Link::Own(found) if !found.is_intact => {
                let folder = self.layout.folder(&found.name);
                draft.left.push(format!(
                    "{} 의 파일을 고쳐서 스킬을 그대로 둡니다 ({})",
                    folder.display(),
                    found.version()
                ));
                if matches!(request, Request::Install { .. }) {
                    draft.todo.push(format!(
                        "스킬과 style, push-check, model-check는 바꾸지 못했습니다. 고친 내용을 옮긴 뒤 {link} 링크를 지우고 다시 실행하세요"
                    ));
                }
                FolderChange::Leave
            }
            Link::Own(found) if found.name == files.folder_name() => {
                FolderChange::Keep(found.name.clone())
            }
            Link::Own(_) => FolderChange::Use(files),
            Link::Other => {
                draft.refused.push(made_by_others(&self.layout.link()));
                FolderChange::Leave
            }
            Link::Unreadable(why) => {
                draft.refused.push(why.clone());
                FolderChange::Leave
            }
        }
    }

    fn rules(&self, wish: Wish, draft: &mut Draft) {
        if wish == Wish::Leave {
            self.rules_not_chosen(draft);
            return;
        }
        self.block(wish, draft);
        let absent = |rule: &&RuleFile| matches!(rule.text(), Ok(Text::Absent));
        let is_all_gone = self.state.rules.iter().filter(absent).count() == POLICY_RULES.len();
        for rule in &self.state.rules {
            self.rule(rule, wish, is_all_gone, draft);
        }
    }

    fn rules_not_chosen(&self, draft: &mut Draft) {
        let is_there = |text| matches!(text, Ok(Text::Found(_)));
        let block = is_there(self.state.claude_md.block()).then(|| self.layout.claude_md());
        let rules = self.state.rules.iter().filter(|rule| is_there(rule.text()));
        let rules = rules.map(|rule| self.layout.policy_rule(rule.name));
        let paths = block.into_iter().chain(rules);
        let paths: Vec<String> = paths.map(|path| path.display().to_string()).collect();
        if !paths.is_empty() {
            draft
                .left
                .push(not_chosen(&paths.join(", "), "규칙은", Item::Rules));
        }
    }

    fn block(&self, wish: Wish, draft: &mut Draft) {
        let path = self.layout.claude_md();
        let shown = path.display();
        let found = match self.state.claude_md.block() {
            Ok(found) => found,
            Err(why) => {
                draft.refused.push(why);
                return;
            }
        };
        let content = self.state.claude_md.content.clone().ok().flatten();
        let text = content.as_deref().unwrap_or_default();
        let block = block::find(text).ok().flatten();
        let template = block::template();
        let written = self.written();
        let past = Past::of(BLOCK, written.block.is_some(), &written);
        let (after, told) = match (&block, found, wish) {
            (_, _, Wish::Leave) => return,
            (None, _, Wish::Remove) => {
                let forget = Edit::forget(path, content, Wrote::Block(None));
                draft.edits.push(forget);
                return;
            }
            (None, _, Wish::Refresh) if past != Past::Nothing => {
                draft.keep(BLOCK, past);
                let todo = format!("{shown} 의 규칙 블록이 없습니다. 다시 놓으려면: {INSTALL}");
                draft.todo.push(todo);
                return;
            }
            (None, ..) => match block::appended(text, template) {
                Ok(after) => (after, "규칙 블록을 더합니다"),
                Err(why) => {
                    draft.refused.push(format!("{shown}: {why}"));
                    return;
                }
            },
            (Some(_), Text::Found(Origin::User) | Text::Absent, _) => {
                let left = format!("{shown} 의 규칙 블록은 고친 것이라 그대로 둡니다");
                draft.left.push(left);
                match wish {
                    Wish::Remove => {
                        let forget = Edit::forget(path, content, Wrote::Block(None));
                        draft.edits.push(forget);
                    }
                    _ => draft.keep(BLOCK, past),
                }
                return;
            }
            (Some(block), _, Wish::Remove) => (block.removed(), "규칙 블록을 지웁니다"),
            (Some(block), ..) => (block.replaced(template), "규칙 블록을 새 내용으로 바꿉니다"),
        };
        draft.edits.push(Edit {
            path,
            before: content,
            after: Some(after),
            told: vec![told.to_string()],
            wrote: Wrote::Block((wish != Wish::Remove).then(|| digest(template))),
        });
    }

    fn rule(&self, rule: &RuleFile, wish: Wish, is_all_gone: bool, draft: &mut Draft) {
        let path = self.layout.policy_rule(rule.name);
        let shown = path.display();
        let found = match rule.text() {
            Ok(found) => found,
            Err(why) => {
                draft.refused.push(why);
                return;
            }
        };
        let before = rule.content.clone().ok().flatten();
        let written = self.written();
        let past = Past::of(rule.name, written.rules.contains_key(rule.name), &written);
        let told = match (found, wish) {
            (_, Wish::Leave) => return,
            (Text::Absent, Wish::Remove) => {
                let forget = Edit::forget(path, before, Wrote::Rule(rule.name, None));
                draft.edits.push(forget);
                return;
            }
            (Text::Absent, Wish::Refresh) if past != Past::Nothing => {
                draft.keep(rule.name, past);
                let gone = format!("{shown} 이 없습니다. 다시 놓으려면: {INSTALL}");
                match is_all_gone {
                    true => draft.todo.push(gone),
                    false => draft.left.push(gone),
                }
                return;
            }
            (Text::Absent, _) => "문서 규칙을 놓습니다",
            (Text::Found(Origin::User), _) => {
                draft
                    .left
                    .push(format!("{shown} 은 고친 것이라 그대로 둡니다"));
                match wish {
                    Wish::Remove => {
                        let forget = Edit::forget(path, before, Wrote::Rule(rule.name, None));
                        draft.edits.push(forget);
                    }
                    _ => draft.keep(rule.name, past),
                }
                return;
            }
            (Text::Found(_), Wish::Remove) => "문서 규칙을 지웁니다",
            (Text::Found(_), _) => "문서 규칙을 새 내용으로 바꿉니다",
        };
        let after = (wish != Wish::Remove).then(|| rule.original.to_string());
        draft.edits.push(Edit {
            path,
            before,
            told: vec![told.to_string()],
            wrote: Wrote::Rule(rule.name, after.as_deref().map(digest)),
            after,
        });
    }

    fn settings(&self, guard: Wish, teams: Wish, draft: &mut Draft) {
        let path = self.layout.settings();
        let found = self.state.settings.as_ref();
        let has_guard = found.is_ok_and(|found| found.guards(&[]) != UserGuards::default());
        if guard == Wish::Leave && has_guard {
            let shown = path.display().to_string();
            draft.left.push(not_chosen(&shown, "guard는", Item::Guard));
        }
        if (guard, teams) == (Wish::Leave, Wish::Leave) {
            return;
        }
        let before = match &self.state.settings {
            Ok(settings) => settings,
            Err(why) => {
                draft.refused.push(why.clone());
                return;
            }
        };
        let mut change = SettingsChange {
            shown: path.display().to_string(),
            after: before.clone(),
            written: self.written(),
            told: Vec::new(),
        };
        let changed = change.guard(guard, draft);
        change.agent_teams(teams, draft);
        if let Err(why) = changed {
            draft.refused.push(format!("{}: {why}", change.shown));
            return;
        }
        let after = match change.after.rendered(before) {
            Ok(after) => after,
            Err(why) => {
                draft.refused.push(format!("{}: {why}", change.shown));
                return;
            }
        };
        draft.edits.push(Edit {
            path,
            before: before.text().map(str::to_string),
            after,
            told: change.told,
            wrote: Wrote::Settings {
                guard: change.written.guard,
                agent_teams: change.written.agent_teams,
            },
        });
    }
}

struct SettingsChange {
    shown: String,
    after: crate::plugins::core::settings::Settings,
    written: Written,
    told: Vec<String>,
}

impl SettingsChange {
    fn guard(&mut self, wish: Wish, draft: &mut Draft) -> Result<(), String> {
        let shown = &self.shown;
        let found = self.after.guards(&self.written.guard);
        let name = Item::Guard.name();
        let past = Past::of(name, !self.written.guard.is_empty(), &self.written);
        match wish {
            Wish::Leave => return Ok(()),
            Wish::Remove => {
                self.after.remove_guards(&self.written.guard)?;
                self.written.guard.clear();
                if !found.own.is_empty() {
                    self.told.push("guard를 지웁니다".to_string());
                }
                if !found.changed.is_empty() {
                    draft.todo.push(format!(
                        "{shown} 의 guard는 고친 것이라 지우지 않습니다. 빼려면 hooks.PreToolUse에서 직접 지우세요"
                    ));
                }
                return Ok(());
            }
            Wish::Place | Wish::Refresh => {}
        }
        if !found.changed.is_empty() {
            draft.keep(name, past);
            draft.todo.push(format!(
                "{shown} 의 guard는 고친 것이라 그대로 둡니다. 막는지 확인하지 않습니다. 새로 놓으려면 hooks.PreToolUse에서 지우고 다시 실행하세요"
            ));
            return Ok(());
        }
        let adds = wish == Wish::Place || past == Past::Nothing;
        if !found.is_complete() && !adds {
            draft.keep(name, past);
            draft.todo.push(format!(
                "{shown} 에 guard의 일부나 전부가 없습니다. 다시 놓으려면: {INSTALL}"
            ));
            return Ok(());
        }
        self.after.set_guards(adds)?;
        self.written.guard = self.after.guards(&[]).own;
        if self.written.guard != found.own {
            let told = match found.own.is_empty() {
                true => "guard를 등록합니다. 보호 브랜치에서 편집과 커밋을 막습니다",
                false => "guard의 등록을 새 형식으로 바꿉니다",
            };
            self.told.push(told.to_string());
        }
        Ok(())
    }

    fn agent_teams(&mut self, wish: Wish, draft: &mut Draft) {
        let shown = &self.shown;
        let name = Item::AgentTeams.name();
        let past = Past::of(name, self.written.agent_teams, &self.written);
        match (wish, self.after.agent_teams()) {
            (Wish::Leave, _) => {}
            (Wish::Remove, Some(true)) if self.written.agent_teams => {
                self.after.remove_agent_teams();
                self.written.agent_teams = false;
                self.told.push("agent team 설정을 지웁니다".to_string());
            }
            (Wish::Remove, found) => {
                if found.is_some() {
                    draft.left.push(format!(
                        "{shown} 의 agent team 설정은 atelier가 적은 값이 아니라서 그대로 둡니다"
                    ));
                }
                self.written.agent_teams = false;
            }
            (Wish::Refresh, None) if past != Past::Nothing => {
                draft.keep(name, past);
                draft.todo.push(format!(
                    "{shown} 에 agent team 설정이 없습니다. 다시 놓으려면: {INSTALL}"
                ));
            }
            (_, None) => {
                self.after.turn_on_agent_teams();
                self.written.agent_teams = true;
                self.told.push("agent team을 켭니다".to_string());
            }
            (_, Some(is_on)) => {
                draft.keep(name, past);
                if !is_on {
                    draft.left.push(format!(
                        "{shown} 의 agent team 설정에 다른 값이 있어 그대로 둡니다"
                    ));
                }
            }
        }
    }
}

/// It can be a part of what an earlier version installed.
fn not_chosen(place: &str, what: &str, item: Item) -> String {
    let name = item.name();
    format!("{place} 의 {what} 고르지 않은 것이라 그대로 두고 갱신하지 않습니다. 쓰려면: {INSTALL} --with {name}, 지우려면: {INSTALL} --without {name}")
}

pub const INSTALL: &str = "atelier plugins install --agent claude-code";
pub const UNINSTALL: &str = "atelier plugins uninstall --agent claude-code";
pub const RESTORE: &str = "atelier plugins uninstall --agent claude-code --restore-plugin";
