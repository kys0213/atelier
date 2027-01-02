//! The plugin 0.68.x calls `drift` and `code-style` with its own folder. What
//! they do with it is recorded from atelier 1.0.0. Set `OLD_LAYOUT_ATELIER` to
//! the path of a 1.0.0 binary to check the record itself.

use assert_cmd::Command;
use std::fmt::Write;
use std::path::{Path, PathBuf};

const RECORD: &str = include_str!("fixtures/plugin_root_old_layout.txt");

const MARKED: &str = "<!-- [coding-style:begin] DO NOT REMOVE THIS LINE -->\n\
                      {body}\n\
                      <!-- [coding-style:end] DO NOT REMOVE THIS LINE -->\n";

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn write_plugin(root: &Path) {
    let rules = "## Flow\n\nwith `orchestrator`\n\n### Rules by path\n\nfor Claude Code";
    write(
        root,
        "templates/claude-md/CLAUDE.md",
        &MARKED.replace("{body}", rules),
    );
    for rule in [
        "policies/doc-dependency.md",
        "policies/plan-writing.md",
        "policies/rules-writing.md",
        "policies/spec-writing.md",
        "code-style/base/errors.md",
        "code-style/base/naming.md",
        "code-style/lang/go/go-naming.md",
        "code-style/lang/rust/rust-naming.md",
        "code-style/app/cli/cli-output.md",
    ] {
        write(root, &format!("rules/{rule}"), &format!("# {rule}\n"));
    }
}

struct Session {
    tmp: tempfile::TempDir,
    told: String,
}

impl Session {
    fn new() -> Self {
        let tmp = tempfile::TempDir::new().unwrap();
        write_plugin(&tmp.path().join("plugin"));
        std::fs::create_dir(tmp.path().join("project")).unwrap();
        Session {
            tmp,
            told: String::new(),
        }
    }

    /// As the commands print it, with every symbolic link followed.
    fn root(&self) -> PathBuf {
        self.tmp.path().canonicalize().unwrap()
    }

    fn run(&mut self, args: &str) {
        let mut cmd = match std::env::var_os("OLD_LAYOUT_ATELIER") {
            Some(binary) => Command::new(binary),
            None => Command::cargo_bin("atelier").unwrap(),
        };
        let output = cmd
            .current_dir(self.root().join("project"))
            .env("HOME", self.root())
            .args(args.split(' '))
            .arg("--plugin-root")
            .arg(self.root().join("plugin"))
            .output()
            .unwrap();
        writeln!(self.told, "$ {args}").unwrap();
        for stream in [&output.stdout, &output.stderr] {
            let text = String::from_utf8_lossy(stream);
            self.told.push_str(&self.without_time_and_place(&text));
        }
        writeln!(self.told, "exit {}", output.status.code().unwrap()).unwrap();
    }

    fn show(&mut self, rel: &str) {
        let content = std::fs::read_to_string(self.root().join(rel)).unwrap();
        writeln!(self.told, "$ cat {rel}\n{content}").unwrap();
    }

    fn without_time_and_place(&self, text: &str) -> String {
        let time = regex::Regex::new(r"\.bak-\d{8}-\d{6}(-\d+)?").unwrap();
        time.replace_all(text, ".bak-TIME")
            .replace(self.root().to_str().unwrap(), "~")
    }
}

#[test]
fn the_folder_of_an_old_plugin_is_read_as_1_0_0_read_it() {
    let mut session = Session::new();
    let root = session.root();
    let claude_md = format!("# mine\n{}tail\n", MARKED.replace("{body}", "old"));
    write(&root, ".claude/CLAUDE.md", &claude_md);
    write(&root, ".claude/rules/atelier/plan-writing.md", "edited\n");

    session.run("drift check");
    session.run("drift sync --target claude-md");
    session.show(".claude/CLAUDE.md");
    session.run("drift sync --target user-rules --name plan-writing.md");
    session.run("drift check");
    session.run("drift sync --target user-rules");
    session.run("drift check");

    session.run("code-style check");
    session.run("code-style install --lang go --app cli");
    session.run("code-style install --lang cobol");
    let installed = "project/.claude/rules/atelier/code-style";
    write(&root, &format!("{installed}/go/go-naming.md"), "edited\n");
    std::fs::remove_file(root.join(installed).join("base/errors.md")).unwrap();
    write(&root, "plugin/rules/code-style/base/added.md", "# added\n");
    std::fs::remove_file(root.join("plugin/rules/code-style/app/cli/cli-output.md")).unwrap();
    session.run("code-style check");
    session.run("code-style update");
    session.run("code-style restore --rule base/errors.md");
    session.run("code-style check");
    session.run("code-style uninstall --lang go");

    std::fs::remove_file(root.join("plugin/templates/claude-md/CLAUDE.md")).unwrap();
    session.run("drift check");
    session.run("drift sync --target claude-md");

    assert_eq!(session.told, RECORD, "got:\n{}", session.told);
}
