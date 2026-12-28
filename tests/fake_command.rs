//! Fake commands: links to one executable that runs the body beside the link.
#![allow(dead_code)]

use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::io::ErrorKind;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const WARM_UP: &str = "--warm-up";
const RUN_BODY: &str = "#!/bin/sh\n\
    [ \"$1\" != --warm-up ] || exit 0\n\
    case $0 in */*) . \"$0.body\" ;; *) . \"./$0.body\" ;; esac\n";

/// `body` is shell code that sees the arguments and the `$0` of the command.
pub fn add_command(program: &Path, body: &str) {
    let mut file = OsString::from(program);
    file.push(".body");
    std::fs::write(file, body).unwrap();
    symlink(shared_executable(RUN_BODY, Path::new("/")), program).unwrap();
}

/// Whether [`add_command`] made `program`.
pub fn is_fake(program: &Path) -> bool {
    let shared = Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::read_link(program).is_ok_and(|target| target.parent() == Some(shared))
}

/// A command whose interpreter is the `node` found in `interpreters`.
pub fn add_node_script(program: &Path, interpreters: &Path) {
    let shared = shared_executable("#!/usr/bin/env node\n", interpreters);
    symlink(shared, program).unwrap();
}

/// macOS inspects a new executable on its first run, which can take longer than
/// the limits under test. Tests share the file, and it runs once here, where
/// nothing limits the wait.
fn shared_executable(content: &str, path: &Path) -> PathBuf {
    let shared = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("fake-command-{:x}", Sha256::digest(content)));
    if !shared.exists() {
        let staging = tempfile::TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let staged = staging.path().join("staged");
        write_executable(&staged, content);
        // Unlike a rename, a link never replaces a file another test already ran.
        match std::fs::hard_link(&staged, &shared) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => panic!("{e}"),
            _ => {}
        }
    }
    let warmed = Command::new(&shared)
        .arg(WARM_UP)
        .env("PATH", path)
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(warmed.success());
    shared
}

/// Linux refuses to execute a file that any process holds open for writing
/// (ETXTBSY), and a child forked by a parallel test inherits this process's
/// descriptors. A separate shell does the writing.
pub fn write_executable(path: &Path, content: &str) {
    let written = Command::new("/bin/sh")
        .args([
            "-c",
            "printf '%s' \"$2\" > \"$1\" && chmod 755 \"$1\"",
            "sh",
        ])
        .arg(path)
        .arg(content)
        .status()
        .unwrap();
    assert!(written.success());
}
