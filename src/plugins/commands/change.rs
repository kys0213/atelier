//! What the commands that change something have in common.

use super::place::Tools;
use super::render;
use crate::plugins::core::plan::Plan;
use crate::shared::dialog::{
    confirm, only_shown, stopped, unconfirmed, Answer, Declined, Mode, FAILED,
};
use crate::shared::output::{Ask, Output};
use crate::shared::text::escape_unprintable;

/// Why a command ends before it changes something.
pub enum Ending {
    Declined,
    Code(i32),
}

impl From<Declined> for Ending {
    fn from(_: Declined) -> Self {
        Ending::Declined
    }
}

/// `command` is the one to run again.
pub fn refused(why: &[String], command: &str, output: &mut Output) -> Ending {
    let lines: Vec<String> = why
        .iter()
        .map(|why| format!("오류: {}", escape_unprintable(why)))
        .collect();
    Ending::Code(stopped(&lines, command, output))
}

/// `has_changes` also counts what is only recorded.
pub fn approve(
    tools: &Tools,
    plan: &Plan,
    has_changes: bool,
    mode: Mode,
    ask: &mut dyn Ask,
    output: &mut Output,
) -> Result<(), Ending> {
    output.print(&render::plan(tools.layout, plan));
    let answer = match mode {
        Mode::Show => return Err(Ending::Code(only_shown(output))),
        _ if !has_changes => {
            output.line("바꿀 것이 없습니다");
            Answer::Yes
        }
        Mode::Unasked => return Err(Ending::Code(unconfirmed(output))),
        Mode::Apply => Answer::Yes,
        Mode::Ask => confirm(ask, output),
    };
    match answer {
        Answer::Yes => Ok(()),
        Answer::No => Err(Ending::Declined),
    }
}

/// Some of the changes may be done.
pub fn halted(why: &str, command: &str, output: &mut Output) -> i32 {
    output.line(&format!("오류: {}", escape_unprintable(why)));
    output.line(&format!(
        "도중에 멈췄습니다. 해결한 뒤 다시 실행하면 이어서 합니다: {command}"
    ));
    FAILED
}
