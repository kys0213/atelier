//! The edge to the `claude` executable.

use crate::shared::executable::ResolvedCommand;
use crate::status::core::process_group::ProcessGroup;
use std::io::{ErrorKind, Read};
use std::process::{ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

pub const LIST_TIMEOUT: Duration = Duration::from_secs(5);
/// In bytes.
pub const OUTPUT_LIMIT: usize = 2 * 1024 * 1024;
const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListError {
    NoAbsolutePathEntry,
    ClaudeNotFound,
    InterpreterNotFound,
    /// `None` when a signal ended the process.
    Failed(Option<i32>),
    TimedOut(Duration),
    /// stdout went over this many bytes.
    TooMuchOutput(usize),
    Io(String),
}

pub trait PluginList {
    /// Raw stdout of `claude plugin list --json`.
    fn read(&self) -> Result<Vec<u8>, ListError>;
}

pub struct ClaudeCli {
    command: ResolvedCommand,
    timeout: Duration,
}

impl ClaudeCli {
    pub fn new(command: ResolvedCommand, timeout: Duration) -> Self {
        Self { command, timeout }
    }

    fn collect(&self, stdout: ChildStdout, deadline: Instant) -> Result<Vec<u8>, ListError> {
        let (sender, receiver) = mpsc::channel();
        // Never joined: a process that left the group can hold the pipe open,
        // and this read then lasts as long as that process does.
        thread::spawn(move || {
            let mut output = Vec::new();
            let mut start = stdout.take(OUTPUT_LIMIT as u64 + 1);
            let _ = sender.send(start.read_to_end(&mut output).map(|_| output));
        });

        let output = receiver
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|e| match e {
                RecvTimeoutError::Timeout => ListError::TimedOut(self.timeout),
                RecvTimeoutError::Disconnected => {
                    ListError::Io("the stdout reader stopped".to_string())
                }
            })?
            .map_err(io_error)?;
        if output.len() > OUTPUT_LIMIT {
            return Err(ListError::TooMuchOutput(OUTPUT_LIMIT));
        }
        Ok(output)
    }
}

impl PluginList for ClaudeCli {
    fn read(&self) -> Result<Vec<u8>, ListError> {
        let mut group = ProcessGroup::new();
        let deadline = Instant::now() + self.timeout;
        let mut command = Command::new(&self.command.program);
        command
            .args(["plugin", "list", "--json"])
            .env("PATH", &self.command.path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let stdout = group
            .start(&mut command)
            .map_err(|e| match e.kind() {
                // Starting a script whose `#!` interpreter is missing gives the
                // same error as starting a missing file.
                ErrorKind::NotFound if self.command.program.exists() => {
                    ListError::InterpreterNotFound
                }
                ErrorKind::NotFound => ListError::ClaudeNotFound,
                _ => io_error(e),
            })?
            .ok_or_else(|| ListError::Io("stdout is not piped".to_string()))?;
        let output = self.collect(stdout, deadline)?;

        loop {
            match group.exit_status().map_err(io_error)? {
                Some(status) if status.success() => return Ok(output),
                Some(status) => return Err(ListError::Failed(status.code())),
                None if Instant::now() >= deadline => {
                    return Err(ListError::TimedOut(self.timeout))
                }
                None => thread::sleep(EXIT_POLL_INTERVAL),
            }
        }
    }
}

fn io_error(error: std::io::Error) -> ListError {
    ListError::Io(error.to_string())
}
