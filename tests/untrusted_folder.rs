//! `atelier` started inside a folder that holds its own `git`, `gh` and `date`.

mod fake_command;

use atelier::drift::core::types::{BEGIN_MARKER, END_MARKER, TEMPLATE_CLAUDE_MD_REL};
use fake_command::add_command;
use std::path::PathBuf;

struct Machine(tempfile::TempDir);

impl Machine {
    fn new() -> Self {
        let machine = Self(tempfile::TempDir::new().unwrap());
        for dir in ["repo", "home", "bin"] {
            std::fs::create_dir(machine.at(dir)).unwrap();
        }
        for name in ["git", "gh", "date"] {
            add_command(
                &machine.at("repo").join(name),
                "echo \"$0 $*\" >> \"$HOME/planted\"",
            );
        }
        machine
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.0.path().join(rel)
    }

    fn run(&self, path_prefix: &str, args: &[&str]) -> String {
        let output = assert_cmd::Command::new(env!("CARGO_BIN_EXE_atelier"))
            .env_clear()
            .env("HOME", self.at("home"))
            .env(
                "PATH",
                format!("{path_prefix}:{}", self.at("bin").display()),
            )
            .current_dir(self.at("repo"))
            .args(args)
            .write_stdin("{}")
            .output()
            .unwrap();
        let planted = std::fs::read_to_string(self.at("home/planted")).unwrap_or_default();
        assert_eq!(planted, "", "PATH starts with {path_prefix:?}");
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }
}

#[test]
fn push_check_asks_the_trusted_git_and_gh() {
    for prefix in ["", "."] {
        let machine = Machine::new();
        add_command(
            &machine.at("bin/git"),
            "case $1 in\n\
             rev-list) echo '0 1' ;;\n\
             branch) echo feature ;;\n\
             symbolic-ref) echo refs/remotes/origin/main ;;\n\
             rev-parse) echo .git ;;\n\
             *) exit 1 ;;\n\
             esac",
        );
        add_command(
            &machine.at("bin/gh"),
            "echo '{\"number\": 7, \"state\": \"OPEN\"}'",
        );
        let decision = machine.run(prefix, &["session", "push-check"]);
        assert!(decision.contains("\"block\""), "{decision}");
        assert!(decision.contains("feature"), "{decision}");
    }
}

#[test]
fn drift_sync_takes_the_backup_time_from_the_trusted_date() {
    for prefix in ["", "."] {
        let machine = Machine::new();
        add_command(&machine.at("bin/date"), "echo 20260102-030405");
        let block = |body: &str| format!("{BEGIN_MARKER}\n{body}\n{END_MARKER}\n");
        let template = machine.at("plugin").join(TEMPLATE_CLAUDE_MD_REL);
        std::fs::create_dir_all(template.parent().unwrap()).unwrap();
        std::fs::write(template, block("new")).unwrap();
        std::fs::create_dir(machine.at("home/.claude")).unwrap();
        std::fs::write(machine.at("home/.claude/CLAUDE.md"), block("old")).unwrap();

        let plugin = machine.at("plugin");
        let report = machine.run(
            prefix,
            &[
                "drift",
                "sync",
                "--target",
                "claude-md",
                "--plugin-root",
                plugin.to_str().unwrap(),
            ],
        );
        assert!(report.contains("bak-20260102-030405"), "{report}");
    }
}
