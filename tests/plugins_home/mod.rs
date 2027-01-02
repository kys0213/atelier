//! A home folder for the binary under test, with a `claude` that is not real.
#![allow(dead_code)]

#[path = "../fake_command.rs"]
mod fake_command;
#[path = "../orca_inside/mod.rs"]
mod orca_inside;

use serde_json::Value;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

/// Has no automations.
const ORCA: &str = r#"
[ "$*" = "automations list --json" ] || exit 64
echo '{"ok": true, "result": {"automations": []}}'
"#;

/// Lists the plugin in the skills folder, and the old one while there is a file
/// `old` in the home folder.
const CLAUDE: &str = r#"
is_on=true
entry() {
    printf '%s{"id": "%s", "scope": "user", "enabled": %s, "version": "1.0.0"}' "$comma" "$1" "$2"
    comma=,
}
case "$*" in
"plugin list --json")
    printf '['
    if [ -e "$HOME/old" ] && [ -z "$CLAUDE_CONFIG_DIR" ]; then
        entry atelier@kys-claude-plugin true
        is_on=false
    fi
    if [ -e "${CLAUDE_CONFIG_DIR:-$HOME/.claude}/skills/atelier/.claude-plugin/plugin.json" ]; then
        entry atelier@skills-dir "$is_on"
    fi
    echo ']'
    ;;
"plugin marketplace list --json")
    printf '[{"name": "kys-claude-plugin", "installLocation": "%s"}]\n' "$HOME"
    ;;
"plugin uninstall atelier@kys-claude-plugin --scope user")
    echo "told by claude" >&2
    /bin/rm "$HOME/old"
    settings=$HOME/.claude/settings.json
    if [ -e "$settings" ]; then
        /usr/bin/sed 's/"atelier@kys-claude-plugin": *true//' "$settings" >"$settings.new"
        /bin/mv "$settings.new" "$settings"
    fi
    ;;
"plugin install atelier@kys-claude-plugin")
    : >"$HOME/old"
    ;;
*) exit 64 ;;
esac
"#;

pub struct Home {
    root: TempDir,
    /// Folders for commands besides the one of this home.
    path: OsString,
}

impl Home {
    pub fn new() -> Self {
        let home = TempDir::new().unwrap();
        let bin = home.path().join(".local/bin");
        fs::create_dir_all(&bin).unwrap();
        symlink(env!("CARGO_BIN_EXE_atelier"), bin.join("atelier")).unwrap();
        fake_command::add_command(&bin.join("claude"), CLAUDE);
        fake_command::add_command(&bin.join("orca"), ORCA);
        Home {
            root: home,
            path: OsString::new(),
        }
    }

    pub fn with_path(self, path: OsString) -> Self {
        Home { path, ..self }
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.root.path().join(rel)
    }

    pub fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    pub fn write(&self, rel: &str, content: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// The words of `line` are the arguments.
    pub fn command(&self, line: &str) -> Command {
        let mut path = self.path(".local/bin").into_os_string();
        if !self.path.is_empty() {
            path.push(":");
            path.push(&self.path);
        }
        let mut command = Command::new(env!("CARGO_BIN_EXE_atelier"));
        command
            .args(line.split(' '))
            .env_clear()
            .env("HOME", self.root.path())
            .env("PATH", path)
            .env("TMPDIR", std::env::temp_dir())
            .current_dir(self.root.path())
            .stdin(Stdio::null());
        orca_inside::assert_command_inside(self.root.path(), &command);
        command
    }

    pub fn run(&self, line: &str) -> Ran {
        Ran::from(self.command(line).output().unwrap())
    }

    pub fn done(&self, line: &str) -> Ran {
        let ran = self.run(line);
        assert_eq!(ran.code, 0, "{line}: {}{}", ran.stdout, ran.stderr);
        ran
    }

    pub fn status_of(&self, name: &str) -> String {
        let told = self.run("plugins status").stdout;
        let start = format!("claude-code/{name}=");
        let line = told.lines().find_map(|line| line.strip_prefix(&start));
        let line = line.unwrap_or_else(|| panic!("no {name} in {told}"));
        line.split(' ').next().unwrap().to_string()
    }

    pub fn record(&self) -> Value {
        serde_json::from_str(&self.read(".atelier/install.json")).unwrap()
    }
}

#[derive(Debug)]
pub struct Ran {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl From<Output> for Ran {
    fn from(output: Output) -> Self {
        Ran {
            code: output.status.code().unwrap(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }
}
