use std::io::{BufRead, Write};

/// Where a command writes.
pub struct Output<'a> {
    pub stdout: &'a mut dyn Write,
    pub stderr: &'a mut dyn Write,
    /// Whether a part of the report did not reach stdout.
    pub lost: bool,
}

impl<'a> Output<'a> {
    pub fn new(stdout: &'a mut dyn Write, stderr: &'a mut dyn Write) -> Self {
        Output {
            stdout,
            stderr,
            lost: false,
        }
    }

    pub fn print(&mut self, text: &str) {
        let written = self.stdout.write_all(text.as_bytes());
        self.lost |= written.and_then(|()| self.stdout.flush()).is_err();
    }

    pub fn line(&mut self, line: &str) {
        self.print(&format!("{line}\n"));
    }

    /// A line for stderr, which may be lost.
    pub fn say(&mut self, line: &str) {
        let _ = writeln!(self.stderr, "{line}");
    }
}

/// Answers of the user.
pub trait Ask {
    /// The next line without its end. `None` when no answer will come.
    fn answer(&mut self) -> Option<String>;
}

impl<T: BufRead> Ask for T {
    fn answer(&mut self) -> Option<String> {
        let mut line = String::new();
        match self.read_line(&mut line) {
            Ok(1..) => Some(line.trim().to_string()),
            Ok(0) | Err(_) => None,
        }
    }
}
