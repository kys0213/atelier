//! A stand-in for the `claude` executable: a shell script in a temp directory.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const WARM_UP: &str = "--warm-up";

pub struct FakeClaude {
    tmp: tempfile::TempDir,
}

impl FakeClaude {
    pub fn absent() -> Self {
        let tmp = tempfile::TempDir::new().unwrap();
        for dir in ["bin", "home", "work"] {
            std::fs::create_dir(tmp.path().join(dir)).unwrap();
        }
        Self { tmp }
    }

    /// `body` runs with only the fake's directory on PATH, so it must call
    /// anything but shell builtins by absolute path.
    pub fn script(body: &str) -> Self {
        let fake = Self::absent();
        fake.add_script(&fake.program(), body);
        fake
    }

    pub fn add_script(&self, program: &Path, body: &str) {
        self.add_executable(
            program,
            &format!("#!/bin/sh\nif [ \"$1\" = {WARM_UP} ]; then exit 0; fi\n{body}\n"),
        );
    }

    pub fn add_executable(&self, program: &Path, content: &str) {
        // Linux refuses to execute a file that any process holds open for
        // writing (ETXTBSY), and a child forked by a parallel test inherits
        // this process's descriptors. A separate shell does the writing.
        let written = Command::new("/bin/sh")
            .args([
                "-c",
                "printf '%s' \"$2\" > \"$1\" && chmod 755 \"$1\"",
                "sh",
            ])
            .arg(program)
            .arg(content)
            .status()
            .unwrap();
        assert!(written.success());
        // macOS inspects a new executable on its first run, which can take
        // longer than the limits under test. Later runs start at once.
        let warmed = Command::new(program)
            .arg(WARM_UP)
            .env("PATH", self.dir("bin"))
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(warmed.success());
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
        let mut command = assert_cmd::Command::new(program);
        command
            .env_clear()
            .env("PATH", self.tmp.path().join("bin"))
            .env("HOME", self.tmp.path().join("home"))
            .current_dir(self.tmp.path().join("work"));
        command
    }
}
