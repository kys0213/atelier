//! A stand-in for the `claude` executable in a temp directory.
#![allow(dead_code)]

#[path = "fake_command.rs"]
pub mod fake_command;
#[path = "orca_inside/mod.rs"]
mod orca_inside;

use fake_command::add_command;
use orca_inside::{assert_command_inside, point_at_no_orca};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

pub struct FakeClaude {
    tmp: tempfile::TempDir,
}

impl FakeClaude {
    pub fn absent() -> Self {
        let tmp = tempfile::TempDir::new().unwrap();
        for dir in ["bin", "home", "work"] {
            std::fs::create_dir(tmp.path().join(dir)).unwrap();
        }
        point_at_no_orca(&tmp.path().join("home"));
        Self { tmp }
    }

    /// `body` runs with only the fake's directory on PATH, so it must call
    /// anything but shell builtins by absolute path.
    pub fn script(body: &str) -> Self {
        let fake = Self::absent();
        add_command(&fake.program(), body);
        fake
    }

    pub fn printing(output: &str) -> Self {
        let fake = Self::script("exec /bin/cat \"${0%/*}/../output\"");
        fake.set_output(output);
        fake
    }

    /// Prints the output set later for `plugin list`, and its own folder and
    /// arguments for any other command.
    pub fn recording() -> Self {
        Self::script(
            "if [ \"$2\" = list ]; then exec /bin/cat \"${0%/*}/../output\"; fi\n\
             pwd -P\nprintf '%s|' \"$@\"",
        )
    }

    pub fn set_output(&self, output: &str) {
        std::fs::write(self.tmp.path().join("output"), output).unwrap();
    }

    pub fn dir(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }

    /// What the fake wrote into this file beside itself. `None` until then.
    pub fn noted(&self, name: &str) -> Option<String> {
        let text = std::fs::read_to_string(self.dir("bin").join(name)).ok()?;
        text.strip_suffix('\n').map(str::to_string)
    }

    pub fn create_dir(&self, name: &str) -> PathBuf {
        let dir = self.tmp.path().join(name);
        std::fs::create_dir(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    pub fn shell(&self, command: &str) -> assert_cmd::Command {
        let mut shell = self.isolated("/bin/sh");
        shell.args(["-c", command]);
        shell
    }

    pub fn program(&self) -> PathBuf {
        self.tmp.path().join("bin/claude")
    }

    pub fn atelier(&self) -> assert_cmd::Command {
        self.isolated(env!("CARGO_BIN_EXE_atelier"))
    }

    fn isolated(&self, program: &str) -> assert_cmd::Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("PATH", self.tmp.path().join("bin"))
            .env("HOME", self.tmp.path().join("home"))
            .current_dir(self.tmp.path().join("work"));
        assert_command_inside(self.tmp.path(), &command);
        assert_cmd::Command::from_std(command)
    }
}

pub fn is_alive(pid: &str) -> bool {
    Command::new("/bin/sh")
        .args(["-c", "kill -0 \"$1\" 2>/dev/null", "sh", pid])
        .status()
        .unwrap()
        .success()
}

/// The system takes a moment to remove a process whose parent is gone.
#[track_caller]
pub fn assert_gone(pid: &str) {
    let started = Instant::now();
    while is_alive(pid) {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "process {pid} is still there"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
