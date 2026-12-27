use crate::check::core::engine::Exit;
use std::io::{self, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Where a command writes. A command cannot see that its answer was lost;
/// [`guarded`] changes the exit code instead.
pub struct Output<'a> {
    stdout: &'a mut dyn Write,
    stderr: &'a mut dyn Write,
    lost: bool,
}

impl Output<'_> {
    /// The answer of the command.
    pub fn answer(&mut self, text: &str) {
        self.lost |= self.print(text).is_err();
    }

    /// Text on stdout for a command that answers with its exit code. It may be
    /// lost.
    pub fn summarize(&mut self, line: &str) {
        let _ = self.print(&format!("{line}\n"));
    }

    fn print(&mut self, text: &str) -> io::Result<()> {
        self.stdout.write_all(text.as_bytes())?;
        self.stdout.flush()
    }

    /// A line about the answer, which may be lost.
    pub fn say(&mut self, line: &str) {
        let _ = writeln!(self.stderr, "{line}");
    }
}

/// Runs `command` so that neither a panic nor a lost answer looks like a
/// success or like no change.
pub fn guarded(
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    command: impl FnOnce(&mut Output) -> Exit,
) -> Exit {
    let mut output = Output {
        stdout,
        stderr,
        lost: false,
    };
    let ended = catch_unwind(AssertUnwindSafe(|| command(&mut output)));
    match ended {
        Ok(exit) if output.lost => exit.without_answer(),
        Ok(exit) => exit,
        Err(_) => {
            output.say("오류: 예상하지 못한 문제로 멈췄습니다");
            Exit::FAILED
        }
    }
}
