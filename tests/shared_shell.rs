mod fake_command;

use atelier::shared::shell::{exec, ExecOptions, ExecResult};
use fake_command::{add_command, add_node_script};
use std::collections::HashMap;
use std::path::PathBuf;

/// `work` is the current folder of the command and holds planted commands;
/// `bin` holds the trusted ones.
struct Folders(tempfile::TempDir);

impl Folders {
    fn new() -> Self {
        let folders = Self(tempfile::TempDir::new().unwrap());
        for dir in ["work", "work/bin", "bin"] {
            std::fs::create_dir(folders.at(dir)).unwrap();
        }
        folders
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.0.path().join(rel)
    }

    fn plant(&self, name: &str) {
        for dir in ["work", "work/bin"] {
            add_command(&self.at(dir).join(name), "echo planted");
        }
    }

    fn exec(&self, path: &str, command: &[&str]) -> ExecResult {
        exec(
            command,
            Some(&ExecOptions {
                cwd: Some(self.at("work").to_str().unwrap().to_string()),
                env: Some(HashMap::from([("PATH".to_string(), path.to_string())])),
            }),
        )
    }

    fn bin(&self) -> String {
        self.at("bin").to_str().unwrap().to_string()
    }
}

const UNTRUSTED: [&str; 4] = ["", ".", "bin", "./bin:"];

#[test]
fn only_absolute_entries_are_searched_and_passed_on() {
    let folders = Folders::new();
    folders.plant("tool");
    add_command(&folders.at("bin/tool"), "echo \"trusted $1 $PATH\"");
    let bin = folders.bin();
    for prefix in UNTRUSTED {
        let result = folders.exec(&format!("{prefix}:{bin}:"), &["tool", "arg"]);
        assert_eq!(
            result.stdout,
            format!("trusted arg {bin}"),
            "{prefix:?} {result:?}"
        );
        assert_eq!(result.exit_code, 0);
    }
}

#[test]
fn a_script_gets_its_interpreter_from_an_absolute_entry() {
    let folders = Folders::new();
    folders.plant("node");
    add_command(&folders.at("bin/node"), "echo trusted");
    add_node_script(&folders.at("bin/tool"), &folders.at("bin"));
    for prefix in UNTRUSTED {
        let result = folders.exec(&format!("{prefix}:{}", folders.bin()), &["tool"]);
        assert_eq!(result.stdout, "trusted", "{prefix:?} {result:?}");
    }
}

#[test]
fn a_path_without_an_absolute_entry_runs_nothing() {
    let folders = Folders::new();
    folders.plant("tool");
    let tool = folders.at("work/tool");
    for path in UNTRUSTED {
        for command in ["tool", tool.to_str().unwrap()] {
            let result = folders.exec(path, &[command]);
            assert_eq!(result.exit_code, -1, "{path:?} {result:?}");
            assert_eq!(result.stdout, "");
            assert_eq!(result.stderr, "PATH has no absolute entry");
        }
    }
}

#[test]
fn a_command_missing_from_the_absolute_entries_is_not_found() {
    let folders = Folders::new();
    folders.plant("tool");
    let result = folders.exec(&format!(".:{}", folders.bin()), &["tool"]);
    assert_eq!(result.exit_code, -1);
    assert_eq!(result.stdout, "");
    assert_eq!(
        result.stderr,
        "`tool` not found in the absolute PATH entries"
    );
}

#[test]
fn a_command_with_a_slash_is_not_looked_up() {
    let folders = Folders::new();
    let tool = folders.at("work/tool");
    add_command(&tool, "echo \"$PATH\"; exit 3");
    let bin = folders.bin();
    let result = folders.exec(&format!(".:{bin}"), &[tool.to_str().unwrap()]);
    assert_eq!(result.stdout, bin);
    assert_eq!(result.exit_code, 3);
}
