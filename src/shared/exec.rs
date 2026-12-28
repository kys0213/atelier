//! Runs another program within a time and an output limit, without threads.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{FileExt as _, OpenOptionsExt as _};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const OUTPUT_LIMIT: u64 = 8 * 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(10);

#[derive(Debug, PartialEq, Eq)]
pub struct Finished {
    /// `None` when a signal ended the process.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Why there is no result. A program that had started is ended.
#[derive(Debug)]
pub enum Stopped {
    NotStarted(io::Error),
    TimedOut,
    /// stdout or stderr went over [`OUTPUT_LIMIT`].
    TooMuchOutput,
    Io(io::Error),
}

/// Runs `command` with an empty stdin. The output goes through files in
/// `folder` that have no name, so a process that `command` leaves behind can
/// keep them open without holding up this one.
pub fn run(command: &mut Command, folder: &Path, limit: Duration) -> Result<Finished, Stopped> {
    let stdout = nameless_file(folder).map_err(Stopped::Io)?;
    let stderr = nameless_file(folder).map_err(Stopped::Io)?;
    let end = Instant::now() + limit;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(stdout.try_clone().map_err(Stopped::Io)?)
        .stderr(stderr.try_clone().map_err(Stopped::Io)?)
        .spawn()
        .map_err(Stopped::NotStarted)?;
    let waited = wait(&mut child, [&stdout, &stderr], end);
    if waited.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let status = waited?;
    Ok(Finished {
        code: status.code(),
        stdout: read(&stdout)?,
        stderr: read(&stderr)?,
    })
}

fn wait(child: &mut Child, outputs: [&File; 2], end: Instant) -> Result<ExitStatus, Stopped> {
    loop {
        if let Some(status) = child.try_wait().map_err(Stopped::Io)? {
            return Ok(status);
        }
        for output in outputs {
            if output.metadata().map_err(Stopped::Io)?.len() > OUTPUT_LIMIT {
                return Err(Stopped::TooMuchOutput);
            }
        }
        if Instant::now() >= end {
            return Err(Stopped::TimedOut);
        }
        thread::sleep(POLL_INTERVAL);
    }
}

/// Reads by position: the offset is shared with every process that writes.
fn read(output: &File) -> Result<Vec<u8>, Stopped> {
    let mut content = Vec::new();
    let mut chunk = vec![0; 64 * 1024];
    loop {
        match output.read_at(&mut chunk, content.len() as u64) {
            Ok(0) => return Ok(content),
            Ok(count) => content.extend_from_slice(&chunk[..count]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(Stopped::Io(e)),
        }
        if content.len() as u64 > OUTPUT_LIMIT {
            return Err(Stopped::TooMuchOutput);
        }
    }
}

fn nameless_file(folder: &Path) -> io::Result<File> {
    let mut attempt = 0;
    loop {
        let path = folder.join(format!("{}-{attempt}.atelier.tmp", std::process::id()));
        let created = OpenOptions::new()
            .read(true)
            .append(true)
            .create_new(true)
            .mode(0o600)
            .open(&path);
        match created {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => attempt += 1,
            Err(e) => return Err(e),
            Ok(file) => {
                fs::remove_file(&path)?;
                return Ok(file);
            }
        }
    }
}
