use super::place::Tools;
use super::render;
use crate::plugins::core::plan::INSTALL;
use crate::plugins::core::state::{Link, State};
use crate::plugins::core::status::{unknown, Inspection, Line, SKILLS};
use crate::shared::dialog::{FAILED, OK};
use crate::shared::output::Output;

pub fn run(tools: &Tools, output: &mut Output) -> i32 {
    let lines = lines(tools);
    output.print(&render::status(&lines));
    code(&lines)
}

pub fn code(lines: &[Line]) -> i32 {
    match lines.iter().any(Line::needs_action) {
        true => FAILED,
        false => OK,
    }
}

fn lines(tools: &Tools) -> Vec<Line> {
    let record = match tools.record() {
        Ok(record) => record,
        Err(why) => return unknown(&why),
    };
    let written = record.as_ref().map(|record| record.written.clone());
    let inspection = Inspection {
        layout: tools.layout,
        state: &State::read(tools.layout, &written.unwrap_or_default()),
        record: record.as_ref(),
        claude: tools.claude,
        cli: tools.cli.check(),
    };
    inspection.lines()
}

pub const TITLE: &str = "에이전트 도구에 놓은 것";

/// What `atelier status` tells.
pub fn summary(tools: &Tools) -> String {
    let is_unused = match tools.record() {
        Ok(None) => {
            let state = State::read(tools.layout, &Default::default());
            matches!(state.link, Link::None | Link::Other)
        }
        Ok(Some(_)) | Err(_) => false,
    };
    if is_unused {
        return format!("{TITLE}\n  claude-code: 놓지 않았습니다. 놓으려면: {INSTALL}\n");
    }
    let lines = lines(tools);
    let skills = lines.iter().find(|line| line.name == SKILLS);
    let skills = skills.map(Line::to_string).unwrap_or_default();
    let todo = lines.iter().filter(|line| line.needs_action());
    let todo: String = todo.map(|line| format!("  할 일: {line}\n")).collect();
    let todo = match todo.is_empty() {
        true => "  할 일 없음\n".to_string(),
        false => todo,
    };
    format!("{TITLE}\n  {skills}\n{todo}  자세히 보려면: atelier plugins status\n")
}
