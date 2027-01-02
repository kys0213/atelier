use assert_cmd::Command;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const REPOSITORY_ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");

struct Home {
    tmp: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(tmp.path().join(".claude/rules/atelier")).unwrap();
        std::fs::create_dir(tmp.path().join("project")).unwrap();
        Home { tmp }
    }

    fn write(&self, rel: &str, content: &str) {
        std::fs::write(self.tmp.path().join(rel), content).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.tmp.path().join(rel)).unwrap()
    }

    /// The exit code and what is printed, with the folder of this home taken out.
    fn run(&self, args: &[&str], plugin_root: Option<&str>) -> (i32, String, String) {
        let mut cmd = Command::cargo_bin("atelier").unwrap();
        cmd.current_dir(self.tmp.path().join("project"))
            .env("HOME", self.tmp.path())
            .args(args);
        if let Some(root) = plugin_root {
            cmd.args(["--plugin-root", root]);
        }
        let output = cmd.output().unwrap();
        let text = |bytes: &[u8]| {
            let home = self.tmp.path().to_str().unwrap();
            without_time(&String::from_utf8_lossy(bytes).replace(home, "~"))
        };
        (
            output.status.code().unwrap(),
            text(&output.stdout),
            text(&output.stderr),
        )
    }

    fn files(&self) -> BTreeMap<String, String> {
        let mut found = BTreeMap::new();
        let mut folders = vec![self.tmp.path().to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let rel = relative(&path, self.tmp.path());
                    found.insert(without_time(&rel), std::fs::read_to_string(&path).unwrap());
                }
            }
        }
        found
    }
}

fn relative(path: &Path, root: &Path) -> String {
    let rel: PathBuf = path.strip_prefix(root).unwrap().into();
    rel.to_str().unwrap().to_string()
}

fn without_time(text: &str) -> String {
    let time = regex::Regex::new(r"\.bak-\d{8}-\d{6}(-\d+)?").unwrap();
    time.replace_all(text, ".bak-TIME").into_owned()
}

/// Runs `steps` in two homes, one with the originals of the repository and one
/// with what the binary has, and checks that nothing tells them apart.
fn assert_same(prepare: impl Fn(&Home), steps: &[(&[&str], i32)]) {
    let (given, omitted) = (Home::new(), Home::new());
    for home in [&given, &omitted] {
        prepare(home);
    }
    for (args, code) in steps {
        let from_folder = given.run(args, Some(REPOSITORY_ASSETS));
        let built_in = omitted.run(args, None);
        assert_eq!(built_in, from_folder, "{args:?}");
        assert_eq!(built_in.0, *code, "{args:?}: {built_in:?}");
        assert!(given.files() == omitted.files(), "{args:?}");
    }
}

#[test]
fn drift_judges_and_syncs_against_what_the_binary_has() {
    let block = "<!-- [coding-style:begin] DO NOT REMOVE THIS LINE -->\nold\n\
                 <!-- [coding-style:end] DO NOT REMOVE THIS LINE -->\n";
    assert_same(
        |home| {
            home.write(".claude/CLAUDE.md", &format!("# mine\n{block}tail\n"));
            home.write(".claude/rules/atelier/plan-writing.md", "edited\n");
        },
        &[
            (&["drift", "check"], 1),
            (&["drift", "sync", "--target", "claude-md"], 0),
            (&["drift", "sync", "--target", "user-rules"], 0),
            (&["drift", "check"], 0),
        ],
    );
}

#[test]
fn drift_sync_writes_the_original_of_the_repository() {
    let home = Home::new();
    home.write(".claude/rules/atelier/plan-writing.md", "edited\n");

    let (code, ..) = home.run(&["drift", "sync", "--target", "user-rules"], None);

    assert_eq!(code, 0);
    let original = Path::new(REPOSITORY_ASSETS).join("rules/policies/plan-writing.md");
    assert_eq!(
        home.read(".claude/rules/atelier/plan-writing.md"),
        std::fs::read_to_string(original).unwrap()
    );
}

#[test]
fn code_style_works_with_what_the_binary_has() {
    assert_same(
        |_| {},
        &[
            (&["code-style", "check"], 2),
            (&["code-style", "install", "--lang", "cobol"], 2),
            (
                &[
                    "code-style",
                    "install",
                    "--lang",
                    "go",
                    "--lang",
                    "rust",
                    "--app",
                    "cli",
                ],
                0,
            ),
            (&["code-style", "check"], 0),
            (&["code-style", "uninstall", "--lang", "go"], 0),
            (&["code-style", "update"], 0),
            (
                &["code-style", "restore", "--rule", "base/no-such-rule.md"],
                2,
            ),
            (&["code-style", "uninstall", "--lang", "rust"], 0),
        ],
    );
}

#[test]
fn an_empty_plugin_root_is_refused_and_changes_nothing() {
    let home = Home::new();
    home.write(
        ".claude/CLAUDE.md",
        "<!-- [coding-style:begin] DO NOT REMOVE THIS LINE -->\nold\n\
         <!-- [coding-style:end] DO NOT REMOVE THIS LINE -->\n",
    );
    home.write(".claude/rules/atelier/plan-writing.md", "edited\n");
    home.run(&["code-style", "install", "--lang", "go"], None);
    let before = home.files();

    for args in [
        ["drift", "check"].as_slice(),
        &["drift", "sync", "--target", "claude-md"],
        &["drift", "sync", "--target", "user-rules"],
        &["code-style", "check"],
        &["code-style", "install", "--lang", "rust"],
        &["code-style", "update"],
        &["code-style", "restore", "--rule", "base/naming.md"],
        &["code-style", "uninstall", "--lang", "go"],
    ] {
        let (code, _, told) = home.run(args, Some(""));
        assert_eq!(code, 2, "{args:?}");
        assert!(told.contains("plugin source"), "{args:?}: {told}");
        assert!(home.files() == before, "{args:?}");
    }
}
