//! The edge to the `claude` executable.

use std::ffi::OsString;
use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

pub const LIST_TIMEOUT: Duration = Duration::from_secs(5);
const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListError {
    ClaudeNotFound,
    /// `None` when a signal ended the process.
    Failed(Option<i32>),
    TimedOut(Duration),
    Io(String),
}

pub trait PluginList {
    /// Raw stdout of `claude plugin list --json`.
    fn read(&self) -> Result<Vec<u8>, ListError>;
}

pub struct ClaudeCli {
    program: PathBuf,
    path: OsString,
    timeout: Duration,
}

impl ClaudeCli {
    /// `path` is the PATH that `program` runs with.
    pub fn new(program: PathBuf, path: OsString, timeout: Duration) -> Self {
        Self {
            program,
            path,
            timeout,
        }
    }

    fn collect(&self, child: &mut Child, deadline: Instant) -> Result<Vec<u8>, ListError> {
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| ListError::Io("stdout is not piped".to_string()))?;
        let (sender, receiver) = mpsc::channel();
        // Never joined: a process that `claude` leaves behind can hold the
        // pipe open, and this read then lasts as long as that process does.
        thread::spawn(move || {
            let mut output = Vec::new();
            let _ = sender.send(stdout.read_to_end(&mut output).map(|_| output));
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

        loop {
            match child.try_wait().map_err(io_error)? {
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

impl PluginList for ClaudeCli {
    fn read(&self) -> Result<Vec<u8>, ListError> {
        let deadline = Instant::now() + self.timeout;
        let mut child = Command::new(&self.program)
            .args(["plugin", "list", "--json"])
            .env("PATH", &self.path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| match e.kind() {
                ErrorKind::NotFound => ListError::ClaudeNotFound,
                _ => io_error(e),
            })?;
        let result = self.collect(&mut child, deadline);
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    }
}

fn io_error(error: std::io::Error) -> ListError {
    ListError::Io(error.to_string())
}
