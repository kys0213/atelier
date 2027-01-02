//! Bringing back the rules that the old plugin had.

use crate::plugins::core::block;
use crate::plugins::core::item::Item;
use crate::plugins::core::plan::{Draft, Edit, Plan, Planner, Wrote};
use crate::plugins::core::record::{Moved, Record};
use crate::plugins::core::released::{Origin, BLOCK};
use crate::plugins::core::state::{read_text, RuleFile, Text};
use std::path::{Path, PathBuf};

/// What was there before the skills replaced the old plugin.
enum Was {
    Nothing,
    Text(String),
}

impl Was {
    /// An error tells what the user has to do.
    fn read(backup: &Option<PathBuf>, changed: &Path) -> Result<Self, String> {
        let Some(backup) = backup else {
            return Ok(Was::Nothing);
        };
        match read_text(backup) {
            Ok(Some(text)) => Ok(Was::Text(text)),
            Ok(None) | Err(_) => Err(format!(
                "백업 {} 을 읽을 수 없어 {} 은 옮기기 전 내용으로 되돌리지 못합니다. 이 atelier의 내용으로 바꾸려면: atelier drift sync --target claude-md, atelier drift sync --target user-rules",
                backup.display(),
                changed.display()
            )),
        }
    }
}

impl Planner<'_> {
    /// Leaves the guard, which the old plugin had as well. An error tells why
    /// nothing can be changed.
    pub fn restore(&self, moved: &Moved) -> Result<Plan, Vec<String>> {
        let mut draft = Draft::default();
        let folder = self.unlink(&mut draft);
        let there = self.state.there();
        let rules = self.state.rules.iter();
        let rules = rules.map(|rule| (rule.name, self.layout.policy_rule(rule.name)));
        for (name, path) in rules.chain([(BLOCK, self.layout.claude_md())]) {
            if moved.has_lost(name) && there.contains(name) {
                draft.left.push(format!(
                    "{} 의 규칙은 옮기기 전에도 있었지만 백업이 없어 그대로 둡니다",
                    path.display()
                ));
            }
        }
        let backup = |name: &str| moved.backups.get(name).filter(|_| !moved.has_lost(name));
        if let Some(backup) = backup(BLOCK) {
            self.restore_block(backup, &mut draft);
        }
        for rule in &self.state.rules {
            if let Some(backup) = backup(rule.name) {
                self.restore_rule(rule, backup, &mut draft);
            }
        }
        self.unknown_rules(&mut draft);
        self.remove_agent_teams(&mut draft);
        if !draft.refused.is_empty() {
            return Err(draft.refused);
        }
        Ok(Plan {
            // A migration after a stopped restoration goes on with them.
            items: self.record.map(Record::items).unwrap_or_default(),
            folder,
            edits: draft.edits,
            kept: draft.kept,
            left: draft.left,
            todo: draft.todo,
            is_beside_old: false,
            keeps_record: false,
        })
    }

    fn restore_block(&self, backup: &Option<PathBuf>, draft: &mut Draft) {
        let path = self.layout.claude_md();
        let origin = match self.state.claude_md.block() {
            Ok(Text::Found(origin)) => origin,
            Ok(Text::Absent) => return self.add_block(backup, draft),
            Err(why) => return draft.refused.push(why),
        };
        let was = match Was::read(backup, &path) {
            Ok(was) => was,
            Err(why) => return draft.todo.push(why),
        };
        let content = self.state.claude_md.content.clone().ok().flatten();
        let text = content.as_deref().unwrap_or_default();
        let Ok(Some(found)) = block::find(text) else {
            return;
        };
        let was = match &was {
            Was::Nothing => None,
            Was::Text(text) => block::find(text).ok().flatten(),
        };
        if was.as_ref().is_some_and(|was| was.text == found.text) {
            return;
        }
        if origin == Origin::User {
            return draft.left.push(changed(&path));
        }
        let (after, told) = match was {
            Some(was) => (
                found.replaced(was.text),
                "규칙 블록을 옮기기 전 내용으로 되돌립니다",
            ),
            None => (found.removed(), "규칙 블록을 지웁니다"),
        };
        draft.edits.push(Edit {
            path,
            before: content.clone(),
            after: Some(after),
            told: vec![told.to_string()],
            wrote: Wrote::Block(None),
        });
    }

    /// Chosen rules that are recorded and not there were removed by the user.
    fn has_rules(&self) -> bool {
        self.record
            .is_some_and(|record| record.items().contains(&Item::Rules))
    }

    /// Where the block was removed.
    fn add_block(&self, backup: &Option<PathBuf>, draft: &mut Draft) {
        let path = self.layout.claude_md();
        if self.has_rules() && self.written().block.is_some() {
            return draft.leave_removed(&format!("{} 의 규칙 블록", path.display()), backup);
        }
        let was = match Was::read(backup, &path) {
            Ok(Was::Text(text)) => text,
            Ok(Was::Nothing) => return,
            Err(why) => return draft.todo.push(why),
        };
        let Ok(Some(found)) = block::find(&was) else {
            return;
        };
        let before = self.state.claude_md.content.clone().ok().flatten();
        let text = before.as_deref().unwrap_or_default();
        let after = match found.removed() == text {
            true => Ok(was.clone()),
            false => block::appended(text, found.text),
        };
        match after {
            Ok(after) => draft.edits.push(Edit {
                path,
                before,
                after: Some(after),
                told: vec!["옮기기 전의 규칙 블록을 다시 더합니다".to_string()],
                wrote: Wrote::Block(None),
            }),
            Err(why) => draft.refused.push(format!("{}: {why}", path.display())),
        }
    }

    fn restore_rule(&self, rule: &RuleFile, backup: &Option<PathBuf>, draft: &mut Draft) {
        let path = self.layout.policy_rule(rule.name);
        let origin = match rule.text() {
            Ok(Text::Found(origin)) => origin,
            Ok(Text::Absent)
                if self.has_rules() && self.written().rules.contains_key(rule.name) =>
            {
                return draft.leave_removed(&path.display().to_string(), backup)
            }
            // The user did not write what is not there.
            Ok(Text::Absent) => Origin::Current,
            Err(why) => return draft.refused.push(why),
        };
        let was = match Was::read(backup, &path) {
            Ok(was) => was,
            Err(why) => return draft.todo.push(why),
        };
        let before = rule.content.clone().ok().flatten();
        let (after, told) = match was {
            Was::Nothing => (None, "문서 규칙을 지웁니다"),
            Was::Text(text) => (Some(text), "문서 규칙을 옮기기 전 내용으로 되돌립니다"),
        };
        if after == before {
            return;
        }
        if origin == Origin::User {
            return draft.left.push(changed(&path));
        }
        draft.edits.push(Edit {
            path,
            before,
            after,
            told: vec![told.to_string()],
            wrote: Wrote::Rule(rule.name, None),
        });
    }

    fn remove_agent_teams(&self, draft: &mut Draft) {
        let written = self.written();
        if !written.agent_teams {
            return;
        }
        let path = self.layout.settings();
        let refuse = |why: String| format!("{}: {why}", path.display());
        let before = match &self.state.settings {
            Ok(settings) => settings,
            Err(why) => return draft.refused.push(why.clone()),
        };
        if before.agent_teams() != Some(true) {
            return;
        }
        let mut after = before.clone();
        after.remove_agent_teams();
        match after.rendered(before) {
            Ok(after) => draft.edits.push(Edit {
                before: before.text().map(str::to_string),
                after,
                told: vec!["agent team 설정을 지웁니다".to_string()],
                wrote: Wrote::Settings {
                    guard: written.guard,
                    agent_teams: false,
                },
                path,
            }),
            Err(why) => draft.refused.push(refuse(why)),
        }
    }
}

impl Draft {
    /// The user removed what atelier wrote at `place`.
    fn leave_removed(&mut self, place: &str, backup: &Option<PathBuf>) {
        if let Some(backup) = backup {
            self.left.push(format!(
                "{place} 은 직접 지운 것이라 되돌리지 않습니다. 옮기기 전 내용은 {} 에 있습니다",
                backup.display()
            ));
        }
    }
}

fn changed(path: &Path) -> String {
    format!("{} 은 고친 것이라 그대로 둡니다", path.display())
}
