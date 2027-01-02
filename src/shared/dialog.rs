//! What the commands that show a plan and ask before they apply it have in common.

use super::output::{Ask, Output};

pub const OK: i32 = 0;
pub const FAILED: i32 = 1;
pub const USAGE: i32 = 2;
pub const UNCHANGED: &str = "아무것도 바꾸지 않았습니다";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Only show the plan, as the user asked.
    Show,
    /// Show the plan, because there is nobody to ask.
    Unasked,
    /// Ask in a terminal.
    Ask,
    Apply,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
}

/// The answers will not come.
pub struct Declined;

pub fn code_of(ended: Result<i32, Declined>, output: &mut Output) -> i32 {
    ended.unwrap_or_else(|Declined| {
        output.line(&format!("\n{UNCHANGED}"));
        FAILED
    })
}

/// Tells why nothing was changed. `command` is the one to run again.
pub fn stopped(lines: &[String], command: &str, output: &mut Output) -> i32 {
    for line in lines {
        output.line(line);
    }
    output.line(&again(command));
    output.line(UNCHANGED);
    FAILED
}

pub fn again(command: &str) -> String {
    format!("해결한 뒤 다시 실행하세요: {command}")
}

pub fn only_shown(output: &mut Output) -> i32 {
    output.line("\n적용하려면 터미널에서 실행해 확인하거나 `--yes`를 붙이세요");
    output.line(UNCHANGED);
    OK
}

/// Something is left to do, and it was neither done nor turned down.
pub fn unconfirmed(output: &mut Output) -> i32 {
    output.line(
        "\n확인을 받을 수 없어 적용하지 않았습니다. 적용하려면 터미널에서 실행하거나 `--yes`를 붙이세요",
    );
    output.line(UNCHANGED);
    FAILED
}

pub fn confirm(ask: &mut dyn Ask, output: &mut Output) -> Answer {
    output.print("\n계속할까요? [y/N] ");
    match ask.answer() {
        Some(answer) if ["y", "yes"].contains(&answer.to_lowercase().as_str()) => Answer::Yes,
        _ => Answer::No,
    }
}
