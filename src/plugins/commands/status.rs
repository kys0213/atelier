use super::place::Tools;
use super::render;
use crate::plugins::core::claude::{Listed, OldNamed};
use crate::plugins::core::plan::INSTALL;
use crate::plugins::core::state::{Link, State};
use crate::plugins::core::status::{unknown, Inspection, Line, Status, SKILLS};
use crate::shared::dialog::{FAILED, OK};
use crate::shared::output::Output;

pub fn run(tools: &Tools, output: &mut Output) -> i32 {
    let listed = Listed::by(tools.claude, None);
    let lines = lines(tools, &listed);
    output.print(&render::status(&lines));
    let is_used = lines
        .iter()
        .any(|line| line.name == SKILLS && line.status != Status::NotInstalled);
    if let (Listed::Plugins(plugins), true) = (&listed, is_used) {
        output.print(&render::old_in_folders(&plugins.old_in_folders));
        let named = old_named(tools, &listed);
        output.print(&named.as_ref().map(render::old_named).unwrap_or_default());
    }
    code(&lines)
}

fn old_named(tools: &Tools, listed: &Listed) -> Option<OldNamed> {
    let Listed::Plugins(plugins) = listed else {
        return None;
    };
    plugins.old_named_around(tools.folder, tools.layout.config_dir())
}

pub fn code(lines: &[Line]) -> i32 {
    match lines.iter().any(Line::needs_action) {
        true => FAILED,
        false => OK,
    }
}

fn lines(tools: &Tools, listed: &Listed) -> Vec<Line> {
    let record = match tools.record() {
        Ok(record) => record,
        Err(why) => return unknown(&why),
    };
    let written = record.as_ref().map(|record| record.written.clone());
    let inspection = Inspection {
        layout: tools.layout,
        state: &State::read(tools.layout, &written.unwrap_or_default()),
        record: record.as_ref(),
        listed,
        cli: tools.cli.check(),
    };
    inspection.lines()
}

pub const TITLE: &str = "에이전트 도구에 놓은 것";

/// What `atelier status` tells. `has_old_plugin` is `None` when it is unknown.
pub fn summary(tools: &Tools, has_old_plugin: Option<bool>) -> String {
    let record = tools.record();
    let record = record.map(|record| record.filter(|record| !record.is_removed));
    let is_unused = match record {
        Ok(None) => {
            let state = State::read(tools.layout, &Default::default());
            matches!(state.link, Link::None | Link::Other)
        }
        Ok(Some(_)) | Err(_) => false,
    };
    if is_unused {
        let more = match has_old_plugin {
            Some(false) => format!(". 놓으려면: {INSTALL}"),
            Some(true) => format!(
                ". 옛 플러그인을 꺼 두었으면 다시 켜세요. 옛 플러그인에서 옮기려면: {INSTALL}"
            ),
            None => String::new(),
        };
        return format!("{TITLE}\n  claude-code: 놓지 않았습니다{more}\n");
    }
    let listed = Listed::by(tools.claude, None);
    let lines = lines(tools, &listed);
    let skills = lines.iter().find(|line| line.name == SKILLS);
    let skills = skills.map(Line::to_string).unwrap_or_default();
    let todo = lines.iter().filter(|line| line.needs_action());
    let named = old_named(tools, &listed).map(|named| render::effect(named.effect));
    let todo = todo.map(Line::to_string).chain(named.map(str::to_string));
    let todo: String = todo.map(|todo| format!("  할 일: {todo}\n")).collect();
    let todo = match todo.is_empty() {
        true => "  할 일 없음\n".to_string(),
        false => todo,
    };
    format!("{TITLE}\n  {skills}\n{todo}  자세히 보려면: atelier plugins status\n")
}
