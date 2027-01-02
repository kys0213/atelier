//! The edge to the `claude` executable.

use crate::shared::executable::ResolvedCommand;
use crate::status::core::process_group::{EndingSignalsBlocked, ProcessGroup};
use std::fmt;
use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::process::{ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

pub const LIST_TIMEOUT: Duration = Duration::from_secs(5);
const LIST: [&str; 3] = ["plugin", "list", "--json"];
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

impl ListError {
    /// `arguments` are those of `claude`.
    pub fn told(&self, arguments: &[&str]) -> String {
        let call = format!("`claude {}`", arguments.join(" "));
        match self {
            Self::NoAbsolutePathEntry => {
                "PATH 에 절대 경로 항목이 없어 `claude` 를 찾을 수 없습니다".to_string()
            }
            Self::ClaudeNotFound => "PATH 에서 `claude` 를 찾지 못했습니다".to_string(),
            Self::InterpreterNotFound => "`claude` 를 찾았지만 실행하지 못했습니다. \
                 파일의 첫 줄에 적힌 해석기가 없습니다"
                .to_string(),
            // The shell and `env` exit with 127 when they cannot find a command.
            Self::Failed(Some(127)) => format!(
                "{call} 이 종료 코드 127 로 실패했습니다. `claude` 에 필요한 \
                 명령(예: `node`)이 PATH 의 절대 경로 항목에 없을 수 있습니다"
            ),
            Self::Failed(Some(code)) => format!("{call} 이 종료 코드 {code} 로 실패했습니다"),
            Self::Failed(None) => format!("{call} 이 신호를 받아 중단됐습니다"),
            Self::TimedOut(limit) => {
                format!("{call} 이 {}초 안에 끝나지 않았습니다", limit.as_secs_f32())
            }
            Self::TooMuchOutput(limit) => format!(
                "{call} 의 출력이 {} MiB 를 넘어 읽기를 멈췄습니다",
                limit / (1024 * 1024)
            ),
            Self::Io(detail) => format!("{call} 을 실행하지 못했습니다 ({detail})"),
        }
    }
}

impl fmt::Display for ListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.told(&LIST))
    }
}

pub trait PluginList {
    /// Raw stdout of `claude plugin list --json`.
    fn read(&self) -> Result<Vec<u8>, ListError>;
}

pub struct ClaudeCli {
    command: ResolvedCommand,
    timeout: Duration,
    folder: Option<PathBuf>,
    config_dir: Option<PathBuf>,
}

impl ClaudeCli {
    pub fn new(command: ResolvedCommand, timeout: Duration) -> Self {
        Self {
            command,
            timeout,
            folder: None,
            config_dir: None,
        }
    }

    /// The list also has the plugins of the project it is asked in.
    pub fn in_folder(self, folder: PathBuf) -> Self {
        Self {
            folder: Some(folder),
            ..self
        }
    }

    pub fn with_config_dir(self, config_dir: Option<PathBuf>) -> Self {
        Self { config_dir, ..self }
    }

    /// Raw stdout of `claude` with `arguments`.
    pub fn ask(&self, arguments: &[&str]) -> Result<Vec<u8>, ListError> {
        self.run(arguments, Stdio::null())
    }

    /// The user sees what `claude` says about a failure.
    pub fn change(&self, arguments: &[&str]) -> Result<(), ListError> {
        self.run(arguments, Stdio::inherit()).map(|_| ())
    }

    fn collect(&self, stdout: ChildStdout, deadline: Instant) -> Result<Vec<u8>, ListError> {
        let output = read_on_another_thread(stdout)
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

    fn run(&self, arguments: &[&str], stderr: Stdio) -> Result<Vec<u8>, ListError> {
        let mut group = ProcessGroup::new();
        let deadline = Instant::now() + self.timeout;
        let mut command = Command::new(&self.command.program);
        command
            .args(arguments)
            .env("PATH", &self.command.path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(stderr);
        if let Some(folder) = &self.folder {
            command.current_dir(folder);
        }
        if let Some(config_dir) = &self.config_dir {
            command.env("CLAUDE_CONFIG_DIR", config_dir);
        }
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

impl PluginList for ClaudeCli {
    fn read(&self) -> Result<Vec<u8>, ListError> {
        self.ask(&LIST)
    }
}

/// Reads one byte past the limit at most.
fn read_on_another_thread(
    source: impl Read + Send + 'static,
) -> Receiver<std::io::Result<Vec<u8>>> {
    let (sender, receiver) = mpsc::channel();
    let _blocked = EndingSignalsBlocked::new();
    // Never joined: a process that left the group can hold the pipe open,
    // and this read then lasts as long as that process does.
    thread::spawn(move || {
        let mut output = Vec::new();
        let mut start = source.take(OUTPUT_LIMIT as u64 + 1);
        let _ = sender.send(start.read_to_end(&mut output).map(|_| output));
    });
    receiver
}

fn io_error(error: std::io::Error) -> ListError {
    ListError::Io(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENDING_SIGNALS: [libc::c_int; 4] =
        [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM];

    /// Whether this thread blocks each of the signals.
    fn blocked() -> Vec<u8> {
        // SAFETY: zeroes are a valid `sigset_t`, and a null new mask only asks.
        unsafe {
            let mut mask: libc::sigset_t = std::mem::zeroed();
            let asked = libc::pthread_sigmask(libc::SIG_BLOCK, std::ptr::null(), &mut mask);
            assert_eq!(asked, 0);
            ENDING_SIGNALS
                .map(|signal| u8::from(libc::sigismember(&mask, signal) == 1))
                .to_vec()
        }
    }

    struct MaskOfTheReader(std::io::Cursor<Vec<u8>>);

    impl Read for MaskOfTheReader {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if self.0.get_ref().is_empty() {
                self.0 = std::io::Cursor::new(blocked());
            }
            self.0.read(buffer)
        }
    }

    /// This thread blocks SIGTERM and nothing else for as long as this lives.
    struct OnlySigtermBlocked {
        before: libc::sigset_t,
    }

    impl OnlySigtermBlocked {
        fn new() -> Self {
            // SAFETY: zeroes are a valid `sigset_t`, and both pointers live
            // through the calls.
            unsafe {
                let mut sigterm: libc::sigset_t = std::mem::zeroed();
                libc::sigemptyset(&mut sigterm);
                libc::sigaddset(&mut sigterm, libc::SIGTERM);
                let mut before: libc::sigset_t = std::mem::zeroed();
                let set = libc::pthread_sigmask(libc::SIG_SETMASK, &sigterm, &mut before);
                assert_eq!(set, 0);
                Self { before }
            }
        }
    }

    impl Drop for OnlySigtermBlocked {
        fn drop(&mut self) {
            // SAFETY: `before` came from the system, and no old mask is asked for.
            unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, &self.before, std::ptr::null_mut()) };
        }
    }

    #[test]
    fn the_reading_thread_blocks_the_ending_signals_and_the_caller_keeps_its_mask() {
        let _mask = OnlySigtermBlocked::new();
        let source = MaskOfTheReader(std::io::Cursor::new(Vec::new()));
        let output = read_on_another_thread(source)
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert_eq!(output.unwrap(), [1; 4]);
        assert_eq!(blocked(), [0, 0, 0, 1]);
    }
}
