//! `code-style` when symbolic links lie on the way to the installed rules.

mod code_style_mocks;

use assert_cmd::Command;
use atelier::assets::source::PluginSource;
use atelier::code_style::commands::{update, CodeStyleDeps};
use atelier::code_style::core::types::{ApplyReport, CodeStylePaths, Selection};
use atelier::drift::core::artifact::create_artifact_fs;
use code_style_mocks::{FixedClock, TS};
use predicates::prelude::*;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::{Duration, Instant, SystemTime};

const INSTALL_DIR: &str = ".claude/rules/atelier/code-style";
const PARENTS: [&str; 4] = [
    ".claude",
    ".claude/rules",
    ".claude/rules/atelier",
    INSTALL_DIR,
];

struct Sandbox {
    tmp: tempfile::TempDir,
}

impl Sandbox {
    /// `go`, `rust` and `cli` installed in `project`.
    fn new() -> Self {
        let sb = Sandbox {
            tmp: tempfile::TempDir::new().unwrap(),
        };
        for rule in [
            "lang/go/errors.md",
            "lang/go/naming.md",
            "lang/rust/naming.md",
            "base/comments.md",
            "app/cli/output.md",
        ] {
            write(&sb.source(rule), &format!("# {rule}\n"));
        }
        std::fs::create_dir(sb.at("project")).unwrap();
        let installed = sb.run("install --lang go --lang rust --app cli");
        assert_eq!(installed.status.code(), Some(0), "{installed:?}");
        sb
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.tmp.path().join(rel)
    }

    fn source(&self, rel: &str) -> PathBuf {
        self.at("plugin/rules/code-style").join(rel)
    }

    fn installed(&self, rel: &str) -> PathBuf {
        self.at("project").join(INSTALL_DIR).join(rel)
    }

    fn run(&self, args: &str) -> Output {
        self.run_in(&self.at("project"), args)
    }

    fn run_in(&self, project: &Path, args: &str) -> Output {
        Command::cargo_bin("atelier")
            .unwrap()
            .env("HOME", self.at("home"))
            .arg("code-style")
            .args(args.split(' '))
            .arg("--plugin-root")
            .arg(self.at("plugin"))
            .arg("--project-dir")
            .arg(project)
            .output()
            .unwrap()
    }

    fn check(&self) -> (Option<i32>, String) {
        let checked = self.run("check");
        (
            checked.status.code(),
            String::from_utf8(checked.stdout).unwrap(),
        )
    }

    /// Moves `path` to `target` and leaves a link in its place.
    fn swap_for_link(&self, path: &Path, target: &Path) {
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::rename(path, target).unwrap();
        link(target, path);
    }

    fn recorded(&self, kind: &str) -> serde_json::Value {
        let record = std::fs::read_to_string(self.installed("installed.json")).unwrap();
        serde_json::from_str::<serde_json::Value>(&record).unwrap()[kind].clone()
    }
}

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn link(target: &Path, path: &Path) {
    std::os::unix::fs::symlink(target, path).unwrap();
}

fn is_gone(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err()
}

/// Every path under `dir` with when it was written and the content or the
/// target it has.
fn tree(dir: &Path) -> Vec<(PathBuf, SystemTime, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let meta = std::fs::symlink_metadata(&path).unwrap();
        let content = if meta.is_symlink() {
            let target = std::fs::read_link(&path).unwrap();
            target.to_str().unwrap().as_bytes().to_vec()
        } else if meta.is_dir() {
            found.extend(tree(&path));
            Vec::new()
        } else {
            std::fs::read(&path).unwrap()
        };
        found.push((path, meta.modified().unwrap(), content));
    }
    found.sort();
    found
}

const NOTHING: [PathBuf; 0] = [];

const MARK: &str = "written-only-outside-7d1c";

fn marked(dir: &Path) -> Vec<PathBuf> {
    let mark = MARK.as_bytes();
    let found = tree(dir).into_iter();
    found
        .filter(|(_, _, content)| content.windows(mark.len()).any(|part| part == mark))
        .map(|(path, ..)| path)
        .collect()
}

fn backups(folder: &Path) -> Vec<(PathBuf, String)> {
    let found = std::fs::read_dir(folder).unwrap();
    found
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_str().unwrap().contains(".bak-"))
        .map(|path| {
            let content = std::fs::read_to_string(&path).unwrap();
            (path, content)
        })
        .collect()
}

fn rules_and_record(dir: &Path) -> Vec<PathBuf> {
    let paths = tree(dir).into_iter().map(|(path, ..)| path);
    paths
        .filter(|path| {
            path.extension()
                .is_some_and(|kind| kind == "md" || kind == "json")
        })
        .collect()
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

/// What to uninstall, and how to install what stays.
const SELECTIONS: [(&str, Option<&str>); 5] = [
    ("uninstall --lang go", Some("install --lang rust --app cli")),
    ("uninstall --lang go --app cli", Some("install --lang rust")),
    ("uninstall --app cli", Some("install --lang go --lang rust")),
    ("uninstall --lang go --lang rust", None),
    ("uninstall --lang go --lang rust --app cli", None),
];

/// The command in `stderr` that installs what stays.
fn install_of_the_rest(stderr: &[u8]) -> Option<&str> {
    let (_, rest) = text(stderr).split_once("remove that link and run ")?;
    Some(
        rest.split_once(" here, which brings back any rule you left out. ")
            .unwrap()
            .0,
    )
}

#[test]
fn uninstall_stops_when_a_parent_folder_leads_out_of_the_project() {
    let mut wrong = Vec::new();
    for parent in PARENTS {
        for (args, install) in SELECTIONS {
            let sb = Sandbox::new();
            let link = sb.at("project").join(parent);
            sb.swap_for_link(&link, &sb.at("outside/shared"));
            let real = std::fs::canonicalize(sb.installed("")).unwrap();
            let before = tree(sb.tmp.path());

            let output = sb.run(args);

            let keep = install.map_or(String::new(), |install| {
                format!(
                    "To leave out only what you named, remove that link and run {install} here, which brings back any rule you left out. "
                )
            });
            let expected = format!(
                "Error: the rules are outside the project, so nothing was changed: {} is a symbolic link, and the rules are really in {}. To detach only this project, remove that link yourself; whatever else it leads to is detached too. {keep}To remove the rules for everyone who uses them, delete what is in {} yourself.\n",
                link.display(),
                real.display(),
                real.display()
            );
            if output.status.code() != Some(2)
                || !output.stdout.is_empty()
                || text(&output.stderr) != expected
                || tree(sb.tmp.path()) != before
            {
                wrong.push(format!("{parent}, {args}: {output:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn what_the_error_says_detaches_the_project_or_removes_the_rules() {
    for parent in PARENTS {
        let shared = || {
            let sb = Sandbox::new();
            let link = sb.at("project").join(parent);
            sb.swap_for_link(&link, &sb.at("other").join(parent));
            let real = std::fs::canonicalize(sb.at("other")).unwrap();
            let stopped = sb.run("uninstall --lang go --lang rust");
            assert_eq!(stopped.status.code(), Some(2), "{parent}: {stopped:?}");
            let there = format!(
                "yourself, or run uninstall with --project-dir '{}'.\n",
                real.display()
            );
            assert!(text(&stopped.stderr).ends_with(&there), "{stopped:?}");
            (sb, link, real)
        };
        let is_not_installed = |sb: &Sandbox| {
            let (code, stdout) = sb.check();
            assert_eq!(code, Some(2), "{parent}: {stdout}");
            assert!(stdout.starts_with("code-style=NOT_INSTALLED"), "{stdout}");
        };

        let (sb, link, _) = shared();
        let outside = tree(&sb.at("other"));
        std::fs::remove_file(&link).unwrap();
        is_not_installed(&sb);
        assert_eq!(tree(&sb.at("other")), outside, "{parent}");

        let (sb, _, real) = shared();
        let there = sb.run_in(&real, "uninstall --lang go --lang rust");
        assert_eq!(there.status.code(), Some(0), "{parent}: {there:?}");
        assert_eq!(
            rules_and_record(&real.join(INSTALL_DIR)),
            NOTHING,
            "{parent}"
        );

        let (sb, _, real) = shared();
        std::fs::remove_dir_all(real.join(INSTALL_DIR)).unwrap();
        std::fs::create_dir(real.join(INSTALL_DIR)).unwrap();
        is_not_installed(&sb);
    }
}

#[test]
fn what_the_error_says_leaves_out_only_what_was_named() {
    for parent in PARENTS {
        for (args, install) in SELECTIONS {
            let sb = Sandbox::new();
            let link = sb.at("project").join(parent);
            sb.swap_for_link(&link, &sb.at("my shared").join(parent));
            let outside = tree(&sb.at("my shared"));
            let stopped = sb.run(args);
            let case = format!("{parent}, {args}: {stopped:?}");
            assert_eq!(stopped.status.code(), Some(2), "{case}");
            assert_eq!(install_of_the_rest(&stopped.stderr), install, "{case}");

            std::fs::remove_file(&link).unwrap();
            if let Some(install) = install {
                let installed = sb.run(install);
                assert_eq!(installed.status.code(), Some(0), "{case}: {installed:?}");
                for (flag, group) in [("--lang", "go"), ("--lang", "rust"), ("--app", "cli")] {
                    let stays = !args.contains(&format!("{flag} {group}"));
                    assert_eq!(sb.installed(group).is_dir(), stays, "{case}: {group}");
                }
            }
            let (code, stdout) = sb.check();
            assert_eq!(
                code,
                install.map_or(Some(2), |_| Some(0)),
                "{case}: {stdout}"
            );
            assert_eq!(
                stdout.starts_with("code-style=NOT_INSTALLED"),
                install.is_none(),
                "{case}: {stdout}"
            );
            assert_eq!(tree(&sb.at("my shared")), outside, "{case}");
        }
    }
}

#[test]
fn the_error_offers_an_app_recorded_as_a_language_as_an_app() {
    for apps in [&[][..], &["cli"]] {
        for (args, install) in [
            ("uninstall --lang go", "install --lang rust --app cli"),
            ("uninstall --app cli", "install --lang go --lang rust"),
        ] {
            let sb = Sandbox::new();
            let record = sb.installed("installed.json");
            let json = std::fs::read_to_string(&record).unwrap();
            let mut json: serde_json::Value = serde_json::from_str(&json).unwrap();
            json["langs"] = serde_json::json!(["cli", "go", "rust"]);
            json["apps"] = serde_json::json!(apps);
            write(&record, &json.to_string());
            sb.swap_for_link(&sb.at("project/.claude"), &sb.at("outside"));

            let stopped = sb.run(args);

            let case = format!("{apps:?}, {args}: {stopped:?}");
            assert_eq!(stopped.status.code(), Some(2), "{case}");
            assert_eq!(
                install_of_the_rest(&stopped.stderr),
                Some(install),
                "{case}"
            );
        }
    }
}

#[test]
fn the_error_offers_to_install_only_what_the_plugin_has() {
    for (gone, args, install) in [
        (
            "lang/rust",
            "uninstall --app cli",
            Some("install --lang go"),
        ),
        ("lang/rust", "uninstall --lang go", None),
        (
            "app/cli",
            "uninstall --lang go",
            Some("install --lang rust"),
        ),
    ] {
        let sb = Sandbox::new();
        sb.swap_for_link(&sb.at("project/.claude"), &sb.at("outside"));
        std::fs::remove_dir_all(sb.source(gone)).unwrap();

        let stopped = sb.run(args);

        assert_eq!(stopped.status.code(), Some(2), "{gone}: {stopped:?}");
        assert_eq!(
            install_of_the_rest(&stopped.stderr),
            install,
            "{gone}, {args}"
        );
    }
}

#[test]
fn the_project_named_in_the_error_can_be_pasted_into_a_shell() {
    for name in ["my shared", "it's shared", "a $HOME `b` \"c\" \\ ;d", "-x"] {
        let sb = Sandbox::new();
        sb.swap_for_link(&sb.at("project/.claude"), &sb.at(name).join(".claude"));
        let stopped = sb.run("uninstall --lang go --lang rust");
        assert_eq!(stopped.status.code(), Some(2), "{name}: {stopped:?}");
        let stderr = text(&stopped.stderr);
        assert_eq!(stderr.lines().count(), 1, "{name}: {stderr}");
        let (_, there) = stderr.split_once(", or run uninstall with ").unwrap();
        let script = format!(
            "\"$ATELIER\" code-style uninstall --lang go --lang rust --plugin-root \"$PLUGIN\" {}",
            there.strip_suffix(".\n").unwrap()
        );

        let pasted = Command::new("/bin/sh")
            .args(["-c", &script])
            .env("HOME", sb.at("home"))
            .env("ATELIER", assert_cmd::cargo::cargo_bin("atelier"))
            .env("PLUGIN", sb.at("plugin"))
            .timeout(std::time::Duration::from_secs(20))
            .output()
            .unwrap();

        assert_eq!(pasted.status.code(), Some(0), "{script}: {pasted:?}");
        let rules = sb.at(name).join(INSTALL_DIR);
        assert_eq!(rules_and_record(&rules), NOTHING, "{name}");
    }
}

#[test]
fn the_error_names_no_project_that_cannot_be_pasted() {
    for (name, shown) in [
        ("two\nlines", r"two\u{a}lines"),
        ("esc\u{1b}[31m", r"esc\u{1b}[31m"),
        ("turned\u{202e}round", r"turned\u{202e}round"),
    ] {
        let sb = Sandbox::new();
        sb.swap_for_link(&sb.at("project/.claude"), &sb.at(name).join(".claude"));

        let stopped = sb.run("uninstall --lang go");

        assert_eq!(stopped.status.code(), Some(2), "{stopped:?}");
        let stderr = text(&stopped.stderr);
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
        assert!(stderr.contains(shown), "{stderr}");
        assert!(stderr.ends_with(" yourself.\n"), "{stderr}");
    }
}

#[test]
fn a_neighbour_whose_name_starts_like_the_project_is_outside() {
    let sb = Sandbox::new();
    sb.swap_for_link(&sb.at("project/.claude"), &sb.at("project2/.claude"));
    let before = tree(sb.tmp.path());

    let output = sb.run("uninstall --lang go");

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(tree(sb.tmp.path()), before);
}

/// Another path to what is at `path`, which macOS does not turn into the usual
/// one when it follows links. `None` on a system without it.
fn on_the_data_volume(path: &Path) -> Option<PathBuf> {
    let real = std::fs::canonicalize(path).unwrap();
    let other = Path::new("/System/Volumes/Data").join(real.strip_prefix("/").unwrap());
    if !other.exists() {
        eprintln!("skipped: no second path to the same folder");
        return None;
    }
    Some(other)
}

/// Moves the folder at `path` to `target` and links to it on the data volume.
fn swap_for_data_link(sb: &Sandbox, path: &Path, target: &Path) -> Option<PathBuf> {
    sb.swap_for_link(path, target);
    let other = on_the_data_volume(target)?;
    std::fs::remove_file(path).unwrap();
    link(&other, path);
    Some(other)
}

#[test]
fn a_link_to_the_project_on_the_data_volume_stays_in_the_project() {
    for parent in PARENTS {
        let sb = Sandbox::new();
        let link = sb.at("project").join(parent);
        let Some(_) = swap_for_data_link(&sb, &link, &sb.at("project/kept/here")) else {
            return;
        };

        let output = sb.run("uninstall --lang go");

        assert_eq!(output.status.code(), Some(0), "{parent}: {output:?}");
        assert!(is_gone(&sb.installed("go/errors.md")), "{parent}");
        let backups = tree(&sb.installed("go"));
        assert!(
            backups.iter().any(|(path, _, content)| {
                path.to_str().unwrap().contains("errors.md.bak-")
                    && content == b"# lang/go/errors.md\n"
            }),
            "{parent}: {backups:?}"
        );
        assert_eq!(sb.recorded("langs"), serde_json::json!(["rust"]));
        assert_eq!(sb.check().0, Some(0), "{parent}");
    }
}

#[test]
fn a_project_given_on_the_data_volume_is_the_same_project() {
    let sb = Sandbox::new();
    sb.swap_for_link(&sb.at("project/.claude"), &sb.at("project/kept/here"));
    let Some(project) = on_the_data_volume(&sb.at("project")) else {
        return;
    };

    let output = sb.run_in(&project, "uninstall --lang go");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(is_gone(&sb.installed("go/errors.md")));
}

#[test]
fn a_link_out_of_the_project_on_the_data_volume_is_outside() {
    for parent in PARENTS {
        for outside in ["other", "project-2"] {
            let sb = Sandbox::new();
            let link = sb.at("project").join(parent);
            let target = sb.at(outside).join(parent);
            let Some(real) = swap_for_data_link(&sb, &link, &target) else {
                return;
            };
            let before = tree(sb.tmp.path());

            let output = sb.run("uninstall --lang go --lang rust");

            let case = format!("{parent}, {outside}: {output:?}");
            assert_eq!(output.status.code(), Some(2), "{case}");
            assert_eq!(tree(sb.tmp.path()), before, "{case}");
            let named = format!(": {} is a symbolic link,", link.display());
            assert!(text(&output.stderr).contains(&named), "{case}");
            let project = real.to_str().unwrap().strip_suffix(parent).unwrap();
            let project = project.strip_suffix('/').unwrap();
            let there = format!(", or run uninstall with --project-dir '{project}'.\n");
            assert!(text(&output.stderr).ends_with(&there), "{case}");

            let done = sb.run_in(Path::new(project), "uninstall --lang go --lang rust");
            assert_eq!(done.status.code(), Some(0), "{case}: {done:?}");
            let rules = sb.at(outside).join(INSTALL_DIR);
            assert_eq!(rules_and_record(&rules), NOTHING, "{case}");
        }
    }
}

#[test]
fn the_error_names_the_link_that_leaves_the_project() {
    let sb = Sandbox::new();
    sb.swap_for_link(&sb.at("project/.claude/rules"), &sb.at("out\nside"));
    sb.swap_for_link(&sb.at("project/.claude"), &sb.at("project/inside"));

    let output = sb.run("uninstall --lang go");

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let named = format!(
        "{} is a symbolic link",
        sb.at("project/.claude/rules").display()
    );
    let stderr = text(&output.stderr);
    assert!(stderr.contains(&named), "{stderr}");
    assert!(stderr.contains(r"out\u{a}side"), "{stderr}");
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
}

#[test]
fn the_error_names_the_last_link_that_leaves_the_project() {
    let sb = Sandbox::new();
    let last = sb.at("project/.claude/rules/atelier");
    sb.swap_for_link(&last, &sb.at("outside/atelier"));
    sb.swap_for_link(&sb.at("project/.claude/rules"), &sb.at("project/back"));
    sb.swap_for_link(&sb.at("project/.claude"), &sb.at("outside/claude"));
    let outside = tree(&sb.at("outside"));

    let stopped = sb.run("uninstall --lang go");

    assert_eq!(stopped.status.code(), Some(2), "{stopped:?}");
    let named = format!(": {} is a symbolic link,", last.display());
    assert!(text(&stopped.stderr).contains(&named), "{stopped:?}");

    std::fs::remove_file(&last).unwrap();
    let installed = sb.run(install_of_the_rest(&stopped.stderr).unwrap());
    assert_eq!(installed.status.code(), Some(0), "{installed:?}");
    assert_eq!(sb.check().0, Some(0));
    assert!(sb.at("project/back/atelier/code-style/rust").is_dir());
    assert_eq!(tree(&sb.at("outside")), outside);
}

#[test]
fn uninstall_works_as_usual_when_the_links_stay_in_the_project() {
    type Prepare = fn(&Sandbox) -> PathBuf;
    let mut cases: Vec<(String, Prepare, Option<&str>)> = vec![
        ("no link".into(), |sb| sb.at("project"), None),
        (
            "the project is a link".into(),
            |sb| {
                link(&sb.at("project"), &sb.at("alias"));
                sb.at("alias")
            },
            None,
        ),
        (
            "a link before the project".into(),
            |sb| {
                std::fs::create_dir(sb.at("deep")).unwrap();
                link(sb.tmp.path(), &sb.at("deep/back"));
                sb.at("deep/back/project")
            },
            None,
        ),
    ];
    for parent in PARENTS {
        cases.push((parent.into(), |sb| sb.at("project"), Some(parent)));
    }
    for (case, prepare, parent) in cases {
        let sb = Sandbox::new();
        if let Some(parent) = parent {
            sb.swap_for_link(&sb.at("project").join(parent), &sb.at("project/kept/here"));
        }
        let project = prepare(&sb);

        let output = sb.run_in(&project, "uninstall --lang go");

        assert_eq!(output.status.code(), Some(0), "{case}: {output:?}");
        let copy = project.join(INSTALL_DIR).join("go/errors.md");
        let stdout = text(&output.stdout);
        assert!(
            stdout.contains(&format!("removed: {0} (backup: {0}.bak-", copy.display())),
            "{case}: {stdout}"
        );
        assert!(stdout.ends_with("→ 0 installed, 0 synced, 2 removed, 0 unchanged, 0 excluded\n"));
        assert!(is_gone(&sb.installed("go/errors.md")), "{case}");
        assert_eq!(sb.recorded("langs"), serde_json::json!(["rust"]), "{case}");
        assert_eq!(sb.check().0, Some(0), "{case}");
    }
}

#[test]
fn uninstall_removes_only_the_link_to_a_group() {
    for (target, shown) in [
        ("outside/shared", None),
        ("project/kept/shared", None),
        ("outside/shared", Some("../../../../../outside/shared")),
        ("outside/shared", Some("../../../../../hop")),
    ] {
        for (group, args, langs, apps) in [
            ("go", "uninstall --lang go", Some(["rust"].as_slice()), 1),
            ("cli", "uninstall --app cli", Some(&["go", "rust"]), 0),
            ("go", "uninstall --lang go --lang rust", None, 0),
            ("base", "uninstall --lang go --lang rust", None, 0),
            ("cli", "uninstall --lang go --lang rust", None, 0),
        ] {
            let sb = Sandbox::new();
            let folder = sb.installed(group);
            let target = sb.at(target);
            sb.swap_for_link(&folder, &target);
            std::fs::write(target.join("notes.txt"), [0xff]).unwrap();
            std::fs::write(target.join("own.md"), [0xff]).unwrap();
            let shown = match shown {
                Some(relative) => {
                    link(&target, &sb.at("hop"));
                    std::fs::remove_file(&folder).unwrap();
                    link(Path::new(relative), &folder);
                    PathBuf::from(relative)
                }
                None => target.clone(),
            };
            let before = tree(&target);
            let case = format!("{group} -> {}, {args}", shown.display());

            let output = sb.run(args);

            assert_eq!(output.status.code(), Some(0), "{case}: {output:?}");
            let line = format!(
                "removed: {} (only the link to {})\n",
                folder.display(),
                shown.display()
            );
            let stdout = text(&output.stdout);
            assert!(stdout.contains(&line), "{case}: {stdout}");
            assert_eq!(tree(&target), before, "{case}");
            assert!(is_gone(&folder), "{case}");
            match langs {
                Some(langs) => {
                    assert_eq!(sb.recorded("langs"), serde_json::json!(langs), "{case}");
                    let left = sb.recorded("apps").as_array().unwrap().len();
                    assert_eq!(left, apps, "{case}");
                    assert!(stdout.contains(", 1 removed, "), "{case}: {stdout}");
                    assert_eq!(sb.check().0, Some(0), "{case}");
                }
                None => {
                    assert_eq!(rules_and_record(&sb.installed("")), NOTHING, "{case}");
                }
            }
        }
    }
}

#[test]
fn nothing_behind_a_link_is_removed_without_a_record() {
    for linked in [PARENTS.as_slice(), &["go", "cli", "base"]].concat() {
        for args in [
            "--lang go",
            "--lang go --lang rust",
            "--lang go --lang rust --app cli",
        ] {
            let sb = Sandbox::new();
            std::fs::remove_file(sb.installed("installed.json")).unwrap();
            let (path, code) = match linked.strip_prefix('.') {
                Some(_) => (sb.at("project").join(linked), 2),
                None => (sb.installed(linked), 0),
            };
            sb.swap_for_link(&path, &sb.at("outside/shared"));
            let before = tree(&sb.at("outside"));

            let output = sb.run(&format!("uninstall {args}"));

            assert_eq!(output.status.code(), Some(code), "{linked}: {output:?}");
            assert_eq!(tree(&sb.at("outside")), before, "{linked}, {args}");
        }
    }
}

#[test]
fn a_group_linked_to_another_group_leaves_that_group_alone() {
    let sb = Sandbox::new();
    std::fs::rename(sb.installed("go"), sb.at("kept")).unwrap();
    link(Path::new("rust"), &sb.installed("go"));

    let output = sb.run("uninstall --lang go");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(sb.installed("rust/naming.md").is_file());
    assert_eq!(sb.check().0, Some(0));
}

const RULES_OUTSIDE: [(&str, &str, bool); 4] = [
    ("the same name", "", true),
    ("another name", "", true),
    ("links to links", "../../../../../hop.md", true),
    ("not UTF-8", "", false),
];

fn removes_only_the_link(rule: &str, args: &str, is_orphaned: bool) {
    for (kind, shown, is_utf8) in RULES_OUTSIDE {
        let case = format!("{rule}, {args}, {kind}");
        let sb = Sandbox::new();
        let copy = sb.installed(rule);
        if is_orphaned {
            let (group, file) = rule.split_once('/').unwrap();
            let source = match group {
                "base" => sb.source(rule),
                "cli" => sb.source("app/cli").join(file),
                _ => sb.source("lang").join(rule),
            };
            std::fs::remove_file(source).unwrap();
        }
        let name = match kind {
            "another name" => "notes.md",
            _ => copy.file_name().unwrap().to_str().unwrap(),
        };
        let real = sb.at("outside").join(name);
        let start: &[u8] = if is_utf8 { b"# " } else { &[0xff] };
        write(&real, "");
        std::fs::write(&real, [start, MARK.as_bytes()].concat()).unwrap();
        let target = if shown.is_empty() {
            real.clone()
        } else {
            link(&real, &sb.at("outside/hop.md"));
            link(&sb.at("outside/hop.md"), &sb.at("project/hop.md"));
            PathBuf::from(shown)
        };
        replace_with_link(&copy, &target);
        assert!(std::fs::read(&copy).unwrap().ends_with(MARK.as_bytes()));
        let before = tree(&sb.at("outside"));

        let output = sb.run(args);

        assert_eq!(output.status.code(), Some(0), "{case}: {output:?}");
        let line = format!(
            "removed: {} (only the link to {})\n",
            copy.display(),
            target.display()
        );
        let stdout = text(&output.stdout);
        assert!(stdout.contains(&line), "{case}: {stdout}");
        assert!(is_gone(&copy), "{case}");
        assert_eq!(tree(&sb.at("outside")), before, "{case}");
        assert_eq!(marked(&sb.at("project")), NOTHING, "{case}");
    }
}

#[test]
fn uninstall_stops_at_a_broken_link_to_a_group_it_removes() {
    for (group, args, code) in [
        ("go", "uninstall --lang go", 2),
        ("go", "uninstall --lang go --lang rust", 2),
        ("go", "uninstall --lang rust", 0),
        ("cli", "uninstall --app cli", 2),
        ("cli", "uninstall --lang go --lang rust", 2),
        ("base", "uninstall --lang go --lang rust", 2),
        ("base", "uninstall --lang go", 0),
    ] {
        let sb = Sandbox::new();
        let folder = sb.installed(group);
        sb.swap_for_link(&folder, &sb.at("outside/shared"));
        std::fs::rename(sb.at("outside/shared"), sb.at("outside/moved")).unwrap();
        let before = tree(sb.tmp.path());

        let output = sb.run(args);

        let case = format!("{group}, {args}: {output:?}");
        assert_eq!(output.status.code(), Some(code), "{case}");
        assert_eq!(tree(sb.tmp.path()) == before, code == 2, "{case}");
        assert!(!is_gone(&folder), "{case}");
        let named = format!("{} is a broken symbolic link", folder.display());
        let stderr = text(&output.stderr);
        assert_eq!(stderr.contains(&named), code == 2, "{case}");
    }
}

#[test]
fn a_removed_link_is_one_line_when_its_target_has_a_line_break() {
    for (linked, args) in [
        ("go", "uninstall --lang go"),
        ("go/errors.md", "uninstall --lang go"),
    ] {
        let sb = Sandbox::new();
        sb.swap_for_link(&sb.installed(linked), &sb.at("out\nside\u{1b}[31m"));

        let output = sb.run(args);

        assert_eq!(output.status.code(), Some(0), "{linked}: {output:?}");
        let stdout = text(&output.stdout);
        let shown = format!(
            "(only the link to {}",
            sb.at(r"out\u{a}side\u{1b}[31m").display()
        );
        assert!(stdout.contains(&shown), "{linked}: {stdout}");
        assert!(!stdout.contains('\u{1b}'), "{linked}: {stdout}");
        let is_whole = |line: &str| line.starts_with("removed: ") || line.starts_with("→ ");
        assert!(stdout.lines().all(is_whole), "{linked}: {stdout}");
    }
}

#[test]
fn uninstall_removes_only_the_link_to_a_rule() {
    for (rule, args) in [
        ("go/errors.md", "uninstall --lang go"),
        ("cli/output.md", "uninstall --app cli"),
        ("go/errors.md", "uninstall --lang go --lang rust"),
        ("cli/output.md", "uninstall --lang go --lang rust"),
        ("base/comments.md", "uninstall --lang go --lang rust"),
    ] {
        removes_only_the_link(rule, args, false);
    }
}

#[test]
fn the_backup_of_a_removed_link_to_a_rule_in_the_project_is_beside_the_link() {
    for (args, is_orphaned) in [("update", true), ("uninstall --lang go", false)] {
        for passes_outside in [false, true] {
            let case = format!("{args}, passes outside: {passes_outside}");
            let sb = Sandbox::new();
            let copy = sb.installed("go/errors.md");
            if is_orphaned {
                std::fs::remove_file(sb.source("lang/go/errors.md")).unwrap();
            }
            let real = sb.at("project/kept/notes.md");
            write(&real, "mine\n");
            let target = if passes_outside {
                std::fs::create_dir(sb.at("outside")).unwrap();
                link(&real, &sb.at("outside/errors.md"));
                sb.at("outside/errors.md")
            } else {
                real.clone()
            };
            replace_with_link(&copy, &target);

            let output = sb.run(args);

            assert_eq!(output.status.code(), Some(0), "{case}: {output:?}");
            let link = if is_orphaned {
                String::new()
            } else {
                format!("only the link to {}, ", target.display())
            };
            let line = format!("removed: {0} ({link}backup: {0}.bak-", copy.display());
            let stdout = text(&output.stdout);
            assert!(stdout.contains(&line), "{case}: {stdout}");
            assert!(is_gone(&copy), "{case}");
            assert_eq!(std::fs::read_to_string(&real).unwrap(), "mine\n", "{case}");
            let left = backups(copy.parent().unwrap());
            let mine = left.iter().filter(|(_, content)| content == "mine\n");
            assert_eq!(mine.count(), 1, "{case}: {left:?}");
        }
    }
}

#[test]
fn one_group_that_cannot_be_removed_keeps_every_group() {
    let sb = Sandbox::new();
    sb.swap_for_link(&sb.installed("cli"), &sb.at("outside/cli"));
    sb.swap_for_link(&sb.installed("go/errors.md"), &sb.at("outside/errors.md"));
    std::fs::write(sb.installed("rust/naming.md"), [0xff]).unwrap();
    let before = tree(sb.tmp.path());

    for args in [
        "uninstall --lang rust --app cli",
        "uninstall --lang go --lang rust",
    ] {
        let output = sb.run(args);
        assert_eq!(output.status.code(), Some(2), "{args}: {output:?}");
        assert!(text(&output.stderr).contains("is not valid UTF-8"));
        assert_eq!(tree(sb.tmp.path()), before, "{args}");
    }
}

#[test]
fn install_and_update_write_through_links() {
    for args in ["install --lang go", "update"] {
        for linked in [PARENTS.as_slice(), &["go", "go/errors.md"]].concat() {
            let sb = Sandbox::new();
            let path = if linked.starts_with('.') {
                sb.at("project").join(linked)
            } else {
                sb.installed(linked)
            };
            sb.swap_for_link(&path, &sb.at("outside").join(path.file_name().unwrap()));
            let copy = std::fs::canonicalize(sb.installed("go/errors.md")).unwrap();
            write(&copy, "old\n");

            let output = sb.run(args);

            let case = format!("{args}, {linked}");
            assert_eq!(output.status.code(), Some(0), "{case}: {output:?}");
            let stdout = text(&output.stdout);
            assert!(
                predicate::str::contains("synced: ").eval(stdout),
                "{case}: {stdout}"
            );
            assert_eq!(
                std::fs::read_to_string(&copy).unwrap(),
                "# lang/go/errors.md\n",
                "{case}"
            );
            assert!(std::fs::symlink_metadata(&path).unwrap().is_symlink());
        }
    }
}

#[test]
fn update_backs_up_rules_of_one_name_apart() {
    let sb = Sandbox::new();
    let groups = ["go", "rust"];
    for group in groups {
        let real = sb.at("outside").join(group).join("naming.md");
        sb.swap_for_link(&sb.installed(group).join("naming.md"), &real);
        write(&real, &format!("{group} mine\n"));
    }

    let output = sb.run("update");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    for group in groups {
        let folder = sb.at("outside").join(group);
        let left = backups(&folder);
        let contents: Vec<&str> = left.iter().map(|(_, content)| content.as_str()).collect();
        assert_eq!(contents, [format!("{group} mine\n")], "{group}: {left:?}");
        assert_eq!(
            std::fs::read_to_string(folder.join("naming.md")).unwrap(),
            format!("# lang/{group}/naming.md\n"),
        );
        assert!(backups(&sb.installed(group)).is_empty(), "{group}");
    }
}

const LINKED: [&str; 7] = [
    ".claude",
    ".claude/rules",
    ".claude/rules/atelier",
    INSTALL_DIR,
    "go",
    "base",
    "common",
];

const ORPHANS: [&str; 6] = [
    "base/gone.md",
    "base/own.md",
    "common/old.md",
    "common/own.md",
    "go/errors.md",
    "go/own.md",
];

/// `Sandbox::new` with `ORPHANS`, some of them not in UTF-8.
fn with_orphans() -> Sandbox {
    let sb = Sandbox::new();
    write(&sb.source("base/gone.md"), "# base/gone.md\n");
    assert_eq!(sb.run("update").status.code(), Some(0));
    std::fs::remove_file(sb.source("base/gone.md")).unwrap();
    std::fs::remove_file(sb.source("lang/go/errors.md")).unwrap();
    write(&sb.installed("common/old.md"), "# common/old.md\n");
    for own in ["base/own.md", "common/own.md", "go/own.md"] {
        std::fs::write(sb.installed(own), "# own\n").unwrap();
    }
    let path = sb.installed("installed.json");
    let record = std::fs::read_to_string(&path).unwrap();
    let mut record: serde_json::Value = serde_json::from_str(&record).unwrap();
    record["langs"]
        .as_array_mut()
        .unwrap()
        .push("common".into());
    record["rules"]
        .as_array_mut()
        .unwrap()
        .push("common/old.md".into());
    write(&path, &record.to_string());
    sb
}

fn linked_path(sb: &Sandbox, linked: &str) -> PathBuf {
    if linked.starts_with('.') {
        sb.at("project").join(linked)
    } else {
        sb.installed(linked)
    }
}

fn rules(dir: &Path) -> Vec<(PathBuf, SystemTime, Vec<u8>)> {
    let mut found = tree(dir);
    found.retain(|(path, ..)| path.extension().is_some_and(|kind| kind == "md"));
    found
}

fn advice(folder: &Path, file: &str) -> String {
    format!(
        "outside the project, so not removed — other projects may use it; if no one needs it, delete {} yourself",
        std::fs::canonicalize(folder).unwrap().join(file).display()
    )
}

#[test]
fn install_and_update_keep_the_rules_outside_the_project() {
    let mut wrong = Vec::new();
    for args in ["install --lang go", "update"] {
        for linked in LINKED {
            for has_record in [true, false] {
                let sb = with_orphans();
                if !has_record {
                    std::fs::remove_file(sb.installed("installed.json")).unwrap();
                }
                std::fs::write(sb.installed("go/own.md"), [0xff]).unwrap();
                sb.swap_for_link(&linked_path(&sb, linked), &sb.at("outside/shared"));
                if linked == "base" || linked == "common" {
                    write(&sb.installed("go/own.md"), "# own\n");
                }
                let before = rules(&sb.at("outside"));

                let output = sb.run(args);

                let case = format!("{args}, {linked}, record: {has_record}");
                if output.status.code() != Some(0) || rules(&sb.at("outside")) != before {
                    wrong.push(format!("{case}: {output:?}"));
                    continue;
                }
                let stdout = text(&output.stdout);
                for orphan in ORPHANS {
                    let (group, file) = orphan.split_once('/').unwrap();
                    let is_outside = linked.starts_with('.') || linked == group;
                    let is_handled = args == "update" || group != "common";
                    let line = format!(
                        "kept: {} ({})\n",
                        sb.installed(orphan).display(),
                        advice(&sb.installed(group), file)
                    );
                    if stdout.contains(&line) != (is_outside && is_handled) {
                        wrong.push(format!("{case}: {orphan}: {stdout}"));
                    }
                    if is_gone(&sb.installed(orphan)) != (!is_outside && is_handled) {
                        wrong.push(format!("{case}: {orphan} removed or left: {stdout}"));
                    }
                }
                let kept = stdout.lines().filter(|line| line.starts_with("kept: "));
                let summary = match kept.count() {
                    0 => " excluded\n".to_string(),
                    kept => format!(" excluded, {kept} kept\n"),
                };
                if !stdout.ends_with(&summary) {
                    wrong.push(format!("{case}: {stdout}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_kept_group_stays_reported_until_its_rules_are_deleted() {
    for linked in [INSTALL_DIR, "common"] {
        let sb = with_orphans();
        sb.swap_for_link(&linked_path(&sb, linked), &sb.at("outside/shared"));
        let is_reported = || {
            let (code, stdout) = sb.check();
            assert_eq!(code, Some(1), "{linked}: {stdout}");
            for file in ["old.md", "own.md"] {
                let line = format!(
                    "code-style/common/{file}=ORPHANED ({} — {})\n",
                    sb.installed("common").join(file).display(),
                    advice(&sb.installed("common"), file)
                );
                assert!(stdout.contains(&line), "{linked}: {stdout}");
            }
        };
        is_reported();
        let before = rules(&sb.at("outside"));

        for _ in 0..2 {
            let output = sb.run("update");
            assert_eq!(output.status.code(), Some(0), "{linked}: {output:?}");
            assert_eq!(rules(&sb.at("outside")), before, "{linked}");
            assert_eq!(
                sb.recorded("langs"),
                serde_json::json!(["common", "go", "rust"]),
                "{linked}"
            );
            is_reported();
        }

        for orphan in ORPHANS {
            let _ = std::fs::remove_file(sb.installed(orphan));
        }
        let (code, stdout) = sb.check();
        assert_eq!(code, Some(0), "{linked}: {stdout}");
        assert_eq!(sb.run("update").status.code(), Some(0), "{linked}");
        assert_eq!(
            sb.recorded("langs"),
            serde_json::json!(["go", "rust"]),
            "{linked}"
        );
        assert_eq!(sb.check().0, Some(0), "{linked}");
    }
}

#[test]
fn update_removes_an_orphaned_rule_through_a_linked_folder_in_the_project_with_a_backup() {
    for linked in LINKED {
        let sb = with_orphans();
        sb.swap_for_link(&linked_path(&sb, linked), &sb.at("project/kept/shared"));

        let output = sb.run("update");

        assert_eq!(output.status.code(), Some(0), "{linked}: {output:?}");
        assert!(
            text(&output.stdout)
                .ends_with("→ 0 installed, 0 synced, 6 removed, 4 unchanged, 0 excluded\n"),
            "{linked}: {output:?}"
        );
        for orphan in ORPHANS {
            let copy = sb.installed(orphan);
            assert!(is_gone(&copy), "{linked}: {orphan}");
            let backup = format!("{}.bak-", copy.display());
            let left = tree(copy.parent().unwrap().canonicalize().unwrap().as_path());
            let name = Path::new(&backup).file_name().unwrap().to_str().unwrap();
            assert!(
                left.iter()
                    .any(|(path, ..)| path.to_str().unwrap().contains(name)),
                "{linked}: {left:?}"
            );
        }
        assert_eq!(sb.check().0, Some(0), "{linked}");
    }
}

#[test]
fn update_removes_orphaned_rules_when_the_project_itself_is_a_link() {
    let sb = with_orphans();
    link(&sb.at("project"), &sb.at("alias"));

    let output = sb.run_in(&sb.at("alias"), "update");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(text(&output.stdout).ends_with(" 6 removed, 4 unchanged, 0 excluded\n"));
    assert!(ORPHANS.iter().all(|orphan| is_gone(&sb.installed(orphan))));
}

#[test]
fn update_keeps_the_rules_of_a_neighbour_whose_name_starts_like_the_project() {
    let sb = with_orphans();
    sb.swap_for_link(&sb.at("project/.claude"), &sb.at("project2/.claude"));
    let before = rules(&sb.at("project2"));

    let output = sb.run("update");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(rules(&sb.at("project2")), before);
    assert!(text(&output.stdout).ends_with(" 0 excluded, 6 kept\n"));
}

#[test]
fn update_removes_only_the_link_to_an_orphaned_rule_in_a_folder_of_the_project() {
    for (rule, args) in [
        ("go/errors.md", "update"),
        ("cli/output.md", "update"),
        ("base/comments.md", "update"),
        ("go/errors.md", "install --lang go"),
        ("cli/output.md", "install --lang go --app cli"),
        ("base/comments.md", "install --lang go"),
    ] {
        removes_only_the_link(rule, args, true);
    }
}

#[test]
fn update_still_writes_rules_outside_the_project_beside_the_kept_ones() {
    let sb = with_orphans();
    sb.swap_for_link(&sb.installed("go"), &sb.at("outside/go"));
    write(&sb.at("outside/go/naming.md"), "old\n");
    write(&sb.source("lang/go/new.md"), "# new\n");

    let output = sb.run("update");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(text(&output.stdout)
        .ends_with("→ 1 installed, 1 synced, 4 removed, 3 unchanged, 0 excluded, 2 kept\n"));
    let read = |file: &str| std::fs::read_to_string(sb.at("outside/go").join(file)).unwrap();
    assert_eq!(read("naming.md"), "# lang/go/naming.md\n");
    assert_eq!(read("new.md"), "# new\n");
    assert_eq!(read("own.md"), "# own\n");
}

#[test]
fn a_kept_rule_is_one_line_when_its_real_path_has_a_line_break() {
    let sb = with_orphans();
    sb.swap_for_link(&sb.installed("go"), &sb.at("out\nside"));

    for (args, start) in [
        ("check", "code-style/go/own.md=ORPHANED ("),
        ("update", "kept: "),
    ] {
        let output = sb.run(args);
        let lines: Vec<&str> = text(&output.stdout)
            .lines()
            .filter(|line| line.contains(r"out\u{a}side/own.md yourself)"))
            .collect();
        assert_eq!(lines.len(), 1, "{args}: {output:?}");
        assert!(lines[0].starts_with(start), "{args}: {output:?}");
    }
}

#[test]
fn a_kept_rule_the_plugin_has_is_not_offered_for_deletion() {
    let note =
        "outside the project, so not removed — the plugin has this rule too, so do not delete it";
    let (group, file) = ("base", "comments.md");
    let sb = Sandbox::new();
    let record = sb.installed("installed.json");
    let json = std::fs::read_to_string(&record).unwrap();
    let mut json: serde_json::Value = serde_json::from_str(&json).unwrap();
    json["langs"].as_array_mut().unwrap().push(group.into());
    write(&record, &json.to_string());
    sb.swap_for_link(&sb.installed(group), &sb.at("outside/shared"));
    write(&sb.at("outside/shared/errors.md"), "# another rule\n");
    let before = rules(&sb.at("outside"));
    let shipped = sb.installed(group).join(file);
    let own = sb.installed(group).join("errors.md");
    let own_note = advice(&sb.installed(group), "errors.md");

    for _ in 0..2 {
        let (code, stdout) = sb.check();
        assert_eq!(code, Some(1), "{group}: {stdout}");
        for (file, path, note) in [(file, &shipped, note), ("errors.md", &own, &own_note)] {
            let line = format!(
                "code-style/{group}/{file}=ORPHANED ({} — {note})\n",
                path.display()
            );
            assert!(stdout.contains(&line), "{group}: {stdout}");
        }

        let output = sb.run("update");
        assert_eq!(output.status.code(), Some(0), "{group}: {output:?}");
        let stdout = text(&output.stdout);
        for (path, note) in [(&shipped, note), (&own, &own_note)] {
            let line = format!("kept: {} ({note})\n", path.display());
            assert!(stdout.contains(&line), "{group}: {stdout}");
        }
        assert_eq!(rules(&sb.at("outside")), before, "{group}");
    }
}

#[test]
fn a_kept_rule_in_the_folder_of_another_group_is_not_offered_for_deletion() {
    let sb = Sandbox::new();
    sb.swap_for_link(&sb.installed("rust"), &sb.at("outside/shared"));
    write(&sb.at("outside/shared/errors.md"), "# lang/go/errors.md\n");
    std::fs::rename(sb.installed("go"), sb.at("old")).unwrap();
    link(&sb.at("outside/shared"), &sb.installed("go"));

    let (code, stdout) = sb.check();

    assert_eq!(code, Some(1), "{stdout}");
    assert!(stdout.contains("code-style/rust/errors.md=ORPHANED ("));
    assert!(stdout.contains("the plugin has this rule too, so do not delete it)"));
    assert!(!stdout.contains(" yourself)"), "{stdout}");
}

fn ignores_case() -> bool {
    let probe = tempfile::TempDir::new().unwrap();
    std::fs::write(probe.path().join("probe"), "").unwrap();
    let ignores_case = probe.path().join("PROBE").exists();
    if !ignores_case {
        eprintln!("skipped: names that differ only in case are two files on this volume");
    }
    ignores_case
}

#[test]
fn a_rule_named_in_another_case_is_backed_up_once_before_it_changes() {
    if !ignores_case() {
        return;
    }
    let mut wrong = Vec::new();
    for args in ["update", "install --lang go", "restore --rule go/errors.md"] {
        for is_outside in [true, false] {
            for has_record in [true, false] {
                let sb = Sandbox::new();
                let record = sb.installed("installed.json");
                let written = std::fs::read_to_string(&record).unwrap();
                std::fs::remove_file(&record).unwrap();
                if has_record {
                    write(&record, &written.replace("\"go/errors.md\",", ""));
                }
                std::fs::remove_file(sb.installed("go/errors.md")).unwrap();
                write(&sb.installed("go/Errors.md"), "mine\n");
                if is_outside {
                    sb.swap_for_link(&sb.installed("go"), &sb.at("outside/go"));
                }

                let output = sb.run(args);

                let folder = std::fs::canonicalize(sb.installed("go")).unwrap();
                let left = tree(&folder);
                let backups = left.iter().filter(|(path, _, content)| {
                    path.to_str().unwrap().contains(".bak-") && content == b"mine\n"
                });
                let rule = std::fs::read_to_string(sb.installed("go/errors.md")).unwrap();
                if output.status.code() != Some(0)
                    || backups.count() != 1
                    || rule != "# lang/go/errors.md\n"
                {
                    wrong.push(format!(
                        "{args}, outside: {is_outside}, record: {has_record}: {}",
                        text(&output.stdout)
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const WRITING: [&str; 3] = [
    "update",
    "install --lang go",
    "restore --rule go/new.md --rule go/errors.md",
];

/// `Sandbox::new` with a rule to sync and a new rule beside `go/errors.md`.
fn with_work_to_do() -> Sandbox {
    let sb = Sandbox::new();
    write(&sb.installed("base/comments.md"), "edited\n");
    write(&sb.source("lang/go/new.md"), "# new\n");
    std::fs::create_dir(sb.at("outside")).unwrap();
    sb
}

fn replace_with_link(path: &Path, target: &Path) {
    std::fs::remove_file(path).unwrap();
    link(target, path);
}

#[test]
fn a_rule_linked_to_a_file_with_another_name_stops_before_any_change() {
    type Prepare = fn(&Sandbox, &Path);
    const REFUSED: &str = "nothing was changed";
    const UNREADABLE: &str = "cannot read the rule go/errors.md";
    let sb = Sandbox::new();
    write(&sb.at("outside/ERRORS.md"), "mine\n");
    let another_case = if sb.at("outside/errors.md").exists() {
        (REFUSED, "outside the project")
    } else {
        (UNREADABLE, "outside/errors.md is missing")
    };
    let cases: [(&str, Prepare, &str, &str); 11] = [
        (
            "another name",
            |sb, rule| {
                write(&sb.at("outside/notes.md"), "mine\n");
                replace_with_link(rule, &sb.at("outside/notes.md"));
            },
            REFUSED,
            "is not named errors.md",
        ),
        (
            "another name with the content of the rule",
            |sb, rule| {
                write(&sb.at("outside/notes.md"), "# lang/go/errors.md\n");
                replace_with_link(rule, &sb.at("outside/notes.md"));
            },
            REFUSED,
            "is not named errors.md",
        ),
        (
            "missing, same name",
            |sb, rule| replace_with_link(rule, &sb.at("outside/errors.md")),
            UNREADABLE,
            "outside/errors.md is missing",
        ),
        (
            "missing, another name",
            |sb, rule| replace_with_link(rule, &sb.at("outside/notes.md")),
            UNREADABLE,
            "outside/notes.md is missing",
        ),
        (
            "a link to a link",
            |sb, rule| {
                write(&sb.at("outside/notes.md"), "mine\n");
                link(Path::new("notes.md"), &sb.at("outside/errors.md"));
                replace_with_link(rule, &sb.at("outside/errors.md"));
            },
            REFUSED,
            "is not named errors.md",
        ),
        (
            "in a linked group",
            |sb, _| {
                sb.swap_for_link(&sb.installed("go"), &sb.at("outside/go"));
                write(&sb.at("outside/go/notes.txt"), "mine\n");
                replace_with_link(&sb.at("outside/go/errors.md"), Path::new("notes.txt"));
            },
            REFUSED,
            "is not named errors.md",
        ),
        (
            "another case in the link",
            |sb, rule| {
                write(&sb.at("outside/ERRORS.md"), "mine\n");
                replace_with_link(rule, &sb.at("outside/ERRORS.md"));
            },
            REFUSED,
            "is not named errors.md",
        ),
        (
            "another case in the folder",
            |sb, rule| {
                write(&sb.at("outside/ERRORS.md"), "mine\n");
                replace_with_link(rule, &sb.at("outside/errors.md"));
            },
            another_case.0,
            another_case.1,
        ),
        (
            "a folder",
            |sb, rule| {
                std::fs::create_dir(sb.at("outside/errors.md")).unwrap();
                replace_with_link(rule, &sb.at("outside/errors.md"));
            },
            UNREADABLE,
            "which is a folder, not a file",
        ),
        (
            "a loop",
            |_, rule| replace_with_link(rule, rule),
            UNREADABLE,
            "following it fails",
        ),
        (
            "no parent folder",
            |sb, rule| replace_with_link(rule, &sb.at("outside/none/errors.md")),
            UNREADABLE,
            "outside/none is missing",
        ),
    ];
    let mut wrong = Vec::new();
    for args in WRITING {
        for (case, prepare, problem, reason) in cases {
            let sb = with_work_to_do();
            let rule = sb.installed("go/errors.md");
            prepare(&sb, &rule);
            let before = tree(sb.tmp.path());

            let output = sb.run(args);

            let stderr = text(&output.stderr);
            let start = format!("Error: {problem}: {} is a ", rule.display());
            if output.status.code() != Some(2)
                || !output.stdout.is_empty()
                || !stderr.starts_with(&start)
                || !stderr.contains("symbolic link to ")
                || !stderr.contains(reason)
                || stderr.lines().count() != 1
                || tree(sb.tmp.path()) != before
            {
                wrong.push(format!("{args}, {case}: {output:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn putting_a_missing_file_back_is_advised_only_when_its_name_can_stay() {
    type Prepare = fn(&Sandbox) -> PathBuf;
    let cases: [(&str, Prepare, bool); 5] = [
        ("outside", |sb| sb.at("outside/errors.md"), true),
        (
            "outside, another name",
            |sb| sb.at("outside/notes.md"),
            false,
        ),
        (
            "outside, another name behind a link",
            |sb| {
                link(Path::new("notes.md"), &sb.at("outside/errors.md"));
                sb.at("outside/errors.md")
            },
            false,
        ),
        (
            "in the project, another name",
            |sb| sb.at("project/notes.md"),
            true,
        ),
        (
            "outside, the name behind a link with another name",
            |sb| {
                link(Path::new("errors.md"), &sb.at("outside/notes.md"));
                sb.at("outside/notes.md")
            },
            true,
        ),
    ];
    for (case, prepare, can_go_back) in cases {
        let sb = with_work_to_do();
        let target = prepare(&sb);
        replace_with_link(&sb.installed("go/errors.md"), &target);

        for args in WRITING {
            let output = sb.run(args);

            let stderr = text(&output.stderr);
            assert_eq!(output.status.code(), Some(2), "{case}, {args}: {stderr}");
            let advice = if can_go_back {
                " is missing. Put the file back there or fix the link, then re-run. Or remove the link: "
            } else {
                " is missing. Point it to a file named errors.md to fix the link, then re-run. Or remove the link: "
            };
            assert!(stderr.contains(advice), "{case}, {args}: {stderr}");
        }

        if can_go_back {
            std::fs::write(&target, "mine\n").unwrap();
        } else {
            write(&sb.at("elsewhere/errors.md"), "mine\n");
            replace_with_link(&sb.installed("go/errors.md"), &sb.at("elsewhere/errors.md"));
        }
        for args in WRITING {
            let output = sb.run(args);
            assert_eq!(output.status.code(), Some(0), "{case}, {args}: {output:?}");
        }
    }
}

#[test]
fn a_wrong_link_is_named_on_one_line_when_its_target_has_a_line_break() {
    let sb = with_work_to_do();
    write(&sb.at("outside/a\nb.md"), "mine\n");
    replace_with_link(&sb.installed("go/errors.md"), &sb.at("outside/a\nb.md"));

    let output = sb.run("update");

    let stderr = text(&output.stderr);
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
    assert!(stderr.contains(r"outside/a\u{a}b.md"), "{stderr}");
}

#[test]
fn doing_what_the_error_says_about_a_link_lets_the_command_run() {
    for args in WRITING {
        for is_removed in [true, false] {
            let sb = with_work_to_do();
            let rule = sb.installed("go/errors.md");
            write(&sb.at("outside/notes.md"), "mine\n");
            write(&sb.at("outside/errors.md"), "old\n");
            replace_with_link(&rule, &sb.at("outside/notes.md"));
            assert_eq!(sb.run(args).status.code(), Some(2), "{args}");

            if is_removed {
                std::fs::remove_file(&rule).unwrap();
            } else {
                replace_with_link(&rule, &sb.at("outside/errors.md"));
            }

            let output = sb.run(args);
            assert_eq!(output.status.code(), Some(0), "{args}: {output:?}");
            let restored = sb.run("restore --rule go/errors.md");
            assert_eq!(restored.status.code(), Some(0), "{args}: {restored:?}");
            assert_eq!(sb.run("update").status.code(), Some(0), "{args}");
            assert_eq!(sb.check().0, Some(0), "{args}");
            assert_eq!(
                std::fs::read_to_string(sb.at("outside/notes.md")).unwrap(),
                "mine\n"
            );
        }
    }
}

#[test]
fn new_rules_are_written_into_every_linked_folder() {
    for args in WRITING {
        for linked in [PARENTS.as_slice(), &["go"]].concat() {
            let sb = with_work_to_do();
            sb.swap_for_link(&linked_path(&sb, linked), &sb.at("outside/shared"));

            let output = sb.run(args);

            assert_eq!(output.status.code(), Some(0), "{args}, {linked}");
            let copy = std::fs::canonicalize(sb.installed("go/new.md")).unwrap();
            assert!(copy.starts_with(sb.at("outside").canonicalize().unwrap()));
        }
    }
}

#[test]
fn a_rule_linked_to_another_file_in_the_project_is_still_written() {
    for args in WRITING {
        let sb = with_work_to_do();
        let target = sb.at("project/notes.md");
        write(&target, "mine\n");
        replace_with_link(&sb.installed("go/errors.md"), &target);

        let output = sb.run(args);

        assert_eq!(output.status.code(), Some(0), "{args}: {output:?}");
        let expected = if args.starts_with("restore") {
            "mine\n"
        } else {
            "# lang/go/errors.md\n"
        };
        assert_eq!(std::fs::read_to_string(&target).unwrap(), expected);
    }
}

#[test]
fn a_rule_linked_to_the_project_on_the_data_volume_is_written_there() {
    for args in WRITING {
        let sb = with_work_to_do();
        let target = sb.at("project/notes.md");
        write(&target, "mine\n");
        let Some(other) = on_the_data_volume(&target) else {
            return;
        };
        let rule = sb.installed("go/errors.md");
        replace_with_link(&rule, &other);

        let output = sb.run(args);

        assert_eq!(output.status.code(), Some(0), "{args}: {output:?}");
        let written = std::fs::read_to_string(&target).unwrap();
        if args.starts_with("restore") {
            assert_eq!(written, "mine\n");
        } else {
            assert_eq!(written, "# lang/go/errors.md\n", "{args}");
            let left = backups(rule.parent().unwrap());
            assert!(
                left.iter().any(|(_, content)| content == "mine\n"),
                "{left:?}"
            );
        }

        std::fs::remove_file(&target).unwrap();
        let output = sb.run(args);
        assert_eq!(output.status.code(), Some(2), "{args}: {output:?}");
        let stderr = text(&output.stderr);
        assert!(stderr.contains("Put the file back there"), "{stderr}");
    }
}

#[test]
fn a_rule_linked_out_of_the_project_on_the_data_volume_needs_its_name() {
    for args in WRITING {
        for (file, code) in [("notes.md", 2), ("errors.md", 0)] {
            let sb = with_work_to_do();
            let target = sb.at("project-2").join(file);
            write(&target, "mine\n");
            let Some(other) = on_the_data_volume(&target) else {
                return;
            };
            replace_with_link(&sb.installed("go/errors.md"), &other);
            let before = tree(sb.tmp.path());

            let output = sb.run(args);

            assert_eq!(output.status.code(), Some(code), "{args}: {output:?}");
            if code == 2 {
                assert!(text(&output.stderr).contains("is not named errors.md"));
                assert_eq!(tree(sb.tmp.path()), before, "{args}");
            }
        }
    }
}

#[test]
fn update_removes_orphaned_rules_in_the_project_on_the_data_volume_with_a_backup() {
    for linked in LINKED {
        let sb = with_orphans();
        let path = linked_path(&sb, linked);
        let Some(_) = swap_for_data_link(&sb, &path, &sb.at("project/kept/shared")) else {
            return;
        };

        let output = sb.run("update");

        assert_eq!(output.status.code(), Some(0), "{linked}: {output:?}");
        for orphan in ORPHANS {
            let copy = sb.installed(orphan);
            assert!(is_gone(&copy), "{linked}: {orphan}: {output:?}");
            let name = format!("{}.bak-", copy.file_name().unwrap().to_str().unwrap());
            let left = backups(copy.parent().unwrap());
            assert!(
                left.iter()
                    .any(|(path, _)| path.to_str().unwrap().contains(&name)),
                "{linked}: {left:?}"
            );
        }
    }
}

const SYNCING: [&str; 2] = ["update", "install --lang go"];

fn named_backups(stdout: &str) -> Vec<PathBuf> {
    let written = stdout.lines().filter(|line| line.starts_with("synced: "));
    written
        .map(|line| {
            let (_, backup) = line.split_once(" (backup: ").unwrap();
            PathBuf::from(backup.strip_suffix(')').unwrap())
        })
        .collect()
}

#[test]
fn the_backup_of_a_rule_linked_from_outside_is_beside_the_real_file() {
    for args in SYNCING {
        for case in ["a link", "links to links", "a link in a linked group"] {
            let sb = Sandbox::new();
            let copy = sb.installed("go/errors.md");
            let real = sb.at("outside/deep/errors.md");
            write(&real, MARK);
            match case {
                "links to links" => {
                    link(&real, &sb.at("outside/errors.md"));
                    link(&sb.at("outside/errors.md"), &sb.at("project/hop.md"));
                    replace_with_link(&copy, Path::new("../../../../../hop.md"));
                }
                "a link in a linked group" => {
                    sb.swap_for_link(&sb.installed("go"), &sb.at("outside/go"));
                    replace_with_link(&copy, &real);
                }
                _ => replace_with_link(&copy, &real),
            }

            let output = sb.run(args);

            let case = format!("{args}, {case}");
            assert_eq!(output.status.code(), Some(0), "{case}: {output:?}");
            let folder = std::fs::canonicalize(sb.at("outside/deep")).unwrap();
            let left = backups(&folder);
            assert_eq!(left.len(), 1, "{case}: {left:?}");
            assert_eq!(left[0].1, MARK, "{case}");
            let stdout = text(&output.stdout);
            let line = format!("synced: {} (backup: ", copy.display());
            assert!(stdout.contains(&line), "{case}: {stdout}");
            assert_eq!(named_backups(stdout), [left[0].0.clone()], "{case}");
            assert_eq!(marked(sb.tmp.path()).len(), 1, "{case}");
            assert_eq!(
                std::fs::read_to_string(&real).unwrap(),
                "# lang/go/errors.md\n",
                "{case}"
            );
            let is_link = std::fs::symlink_metadata(&copy).unwrap().is_symlink();
            assert!(is_link, "{case}");
        }
    }
}

#[test]
fn a_backup_outside_is_named_on_one_line_when_its_folder_has_a_line_break() {
    let sb = Sandbox::new();
    write(&sb.at("out\nside/errors.md"), "mine\n");
    replace_with_link(&sb.installed("go/errors.md"), &sb.at("out\nside/errors.md"));

    let output = sb.run("update");

    let stdout = text(&output.stdout);
    assert!(stdout.contains(r"out\u{a}side/errors.md.bak-"), "{stdout}");
    assert_eq!(stdout.lines().count(), 2, "{stdout}");
}

#[test]
fn nothing_changes_when_a_backup_outside_cannot_be_made() {
    for args in SYNCING {
        let sb = with_work_to_do();
        write(&sb.at("outside/locked/errors.md"), MARK);
        replace_with_link(
            &sb.installed("go/errors.md"),
            &sb.at("outside/locked/errors.md"),
        );
        let locked = sb.at("outside/locked");
        let set_mode = |mode| {
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        set_mode(0o555);
        if std::fs::write(locked.join("probe"), "").is_ok() {
            eprintln!("skipped: root can write to every folder");
            return;
        }
        let before = tree(sb.tmp.path());

        let output = sb.run(args);

        set_mode(0o755);
        assert_eq!(output.status.code(), Some(2), "{args}: {output:?}");
        assert!(output.stdout.is_empty(), "{args}: {output:?}");
        assert_eq!(tree(sb.tmp.path()), before, "{args}");
    }
}

fn update_with_the_clock_still(sb: &Sandbox) -> Result<ApplyReport, String> {
    update::run(
        &CodeStyleDeps {
            fs: &create_artifact_fs(),
            clock: &FixedClock,
        },
        &CodeStylePaths {
            source: PluginSource::Folder(sb.at("plugin").to_str().unwrap().to_string()),
            project_dir: sb.at("project").to_str().unwrap().to_string(),
        },
        &Selection::default(),
    )
}

#[test]
fn only_the_backups_outside_are_left_when_a_later_one_cannot_be_made() {
    let sb = with_work_to_do();
    write(&sb.at("outside/open/comments.md"), MARK);
    replace_with_link(
        &sb.installed("base/comments.md"),
        &sb.at("outside/open/comments.md"),
    );
    write(&sb.at("outside/full/errors.md"), MARK);
    replace_with_link(
        &sb.installed("go/errors.md"),
        &sb.at("outside/full/errors.md"),
    );
    let first = format!("errors.md.bak-{TS}");
    let names = (2..=100).map(|n| format!("{first}-{n}"));
    for name in names.chain([first.clone()]) {
        write(&sb.at("outside/full").join(name), "taken\n");
    }
    write(&sb.installed("rust/naming.md"), "edited\n");
    let before = tree(sb.tmp.path());

    let error = update_with_the_clock_still(&sb).unwrap_err();

    assert!(error.contains("no free name for a backup"), "{error}");
    let mut after = tree(sb.tmp.path());
    let made = sb.at(&format!("outside/open/comments.md.bak-{TS}"));
    assert_eq!(std::fs::read_to_string(&made).unwrap(), MARK);
    after.retain(|(path, ..)| *path != made);
    let is_open = |path: &Path| path == sb.at("outside/open");
    let without_open = |mut found: Vec<(PathBuf, SystemTime, Vec<u8>)>| {
        found.retain(|(path, ..)| !is_open(path));
        found
    };
    assert_eq!(without_open(after), without_open(before));
}

#[test]
fn two_links_to_one_rule_outside_both_keep_what_it_was() {
    let sb = Sandbox::new();
    write(&sb.at("outside/naming.md"), MARK);
    for rule in ["go/naming.md", "rust/naming.md"] {
        replace_with_link(&sb.installed(rule), &sb.at("outside/naming.md"));
    }

    let output = sb.run("update");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let mut left = backups(&std::fs::canonicalize(sb.at("outside")).unwrap());
    left.sort();
    let mut named = named_backups(text(&output.stdout));
    named.sort();
    let paths: Vec<PathBuf> = left.iter().map(|(path, _)| path.clone()).collect();
    assert_eq!(paths.len(), 2, "{output:?}");
    assert_eq!(named, paths);
    assert!(left.iter().all(|(_, content)| content == MARK), "{left:?}");
    assert_eq!(marked(&sb.at("project")), NOTHING);
}

#[test]
fn a_link_named_in_another_case_is_backed_up_beside_the_real_file() {
    if !ignores_case() {
        return;
    }
    for (args, is_group_outside, is_written_through) in [
        ("restore --rule go/errors.md", false, true),
        ("restore --rule go/errors.md", true, true),
        ("update", true, true),
        ("install --lang go", true, true),
        ("update", false, false),
        ("install --lang go", false, false),
    ] {
        let case = format!("{args}, group outside: {is_group_outside}");
        let sb = Sandbox::new();
        let record = sb.installed("installed.json");
        let written = std::fs::read_to_string(&record).unwrap();
        write(&record, &written.replace("\"go/errors.md\",", ""));
        std::fs::remove_file(sb.installed("go/errors.md")).unwrap();
        write(&sb.at("outside/deep/errors.md"), MARK);
        link(
            &sb.at("outside/deep/errors.md"),
            &sb.installed("go/Errors.md"),
        );
        if is_group_outside {
            sb.swap_for_link(&sb.installed("go"), &sb.at("outside/go"));
        }

        let output = sb.run(args);

        assert_eq!(output.status.code(), Some(0), "{case}: {output:?}");
        assert_eq!(marked(sb.tmp.path()).len(), 1, "{case}: {output:?}");
        let left = backups(&std::fs::canonicalize(sb.at("outside/deep")).unwrap());
        let real = std::fs::read_to_string(sb.at("outside/deep/errors.md")).unwrap();
        if is_written_through {
            assert_eq!(left.len(), 1, "{case}: {output:?}");
            assert_eq!(left[0].1, MARK, "{case}");
            assert_eq!(real, "# lang/go/errors.md\n", "{case}");
            let named = named_backups(text(&output.stdout));
            assert_eq!(named, [left[0].0.clone()], "{case}");
        } else {
            assert_eq!(left, [], "{case}: {output:?}");
            assert_eq!(real, MARK, "{case}");
        }
        assert_eq!(
            std::fs::read_to_string(sb.installed("go/errors.md")).unwrap(),
            "# lang/go/errors.md\n",
            "{case}"
        );
    }
}

#[test]
fn the_backup_of_a_plain_rule_stays_in_the_linked_folder() {
    for args in SYNCING {
        for linked in [PARENTS.as_slice(), &["go"]].concat() {
            let sb = Sandbox::new();
            write(&sb.installed("go/errors.md"), MARK);
            sb.swap_for_link(&linked_path(&sb, linked), &sb.at("outside/shared"));

            let output = sb.run(args);

            let case = format!("{args}, {linked}");
            assert_eq!(output.status.code(), Some(0), "{case}: {output:?}");
            let left = backups(&sb.installed("go"));
            assert_eq!(left.len(), 1, "{case}: {left:?}");
            assert_eq!(left[0].1, MARK, "{case}");
            assert_eq!(marked(&sb.at("project")), NOTHING, "{case}");
            assert_eq!(marked(&sb.at("outside")).len(), 1, "{case}");
        }
    }
}

#[test]
fn restore_leaves_a_different_rule_with_the_same_name_outside() {
    let sb = Sandbox::new();
    write(&sb.at("outside/errors.md"), MARK);
    replace_with_link(&sb.installed("go/errors.md"), &sb.at("outside/errors.md"));
    let before = tree(sb.tmp.path());

    let output = sb.run("restore --rule go/errors.md");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(tree(sb.tmp.path()), before);
}

#[test]
fn a_record_linked_to_anything_but_a_file_stops_every_command() {
    type Target = fn(&Sandbox) -> PathBuf;
    let cases: [(&str, Target); 7] = [
        ("no file outside", |sb| sb.at("outside/record.json")),
        ("no folder outside", |sb| sb.at("outside/none/record.json")),
        ("no file in the project", |sb| sb.at("project/record.json")),
        ("a line break", |sb| sb.at("outside/re\ncord.json")),
        ("a folder", |sb| sb.at("outside")),
        ("a device", |_| PathBuf::from("/dev/null")),
        ("itself", |_| PathBuf::from("installed.json")),
    ];
    let mut wrong = Vec::new();
    for (case, target) in cases {
        let sb = with_work_to_do();
        replace_with_link(&sb.installed("installed.json"), &target(&sb));
        for args in [
            "install --lang go",
            "update",
            "restore --rule go/new.md",
            "uninstall --lang go",
            "uninstall --lang go --lang rust",
            "check",
        ] {
            let before = tree(sb.tmp.path());

            let output = sb.run(args);

            let stderr = text(&output.stderr);
            if output.status.code() != Some(2)
                || !output.stdout.is_empty()
                || !stderr.starts_with("Error: cannot read the install record: ")
                || stderr.lines().count() != 1
                || tree(sb.tmp.path()) != before
            {
                wrong.push(format!("{case}, {args}: {output:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn uninstall_removes_the_link_to_a_group_it_has_no_permission_to_open() {
    use std::os::unix::fs::PermissionsExt as _;
    let sb = Sandbox::new();
    let folder = sb.installed("go");
    let target = sb.at("outside/go");
    sb.swap_for_link(&folder, &target);
    let before = tree(&sb.at("outside"));
    let set_mode = |mode| {
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    set_mode(0o400);
    let is_root = std::fs::read(target.join("errors.md")).is_ok();
    let output = sb.run("uninstall --lang go");
    set_mode(0o755);
    if is_root {
        eprintln!("skipped: permissions do not stop root");
        return;
    }

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let line = format!(
        "removed: {} (only the link to {})\n",
        folder.display(),
        target.display()
    );
    assert!(text(&output.stdout).contains(&line), "{output:?}");
    assert!(is_gone(&folder));
    assert_eq!(tree(&sb.at("outside")), before);
    assert_eq!(sb.recorded("langs"), serde_json::json!(["rust"]));
    assert_eq!(sb.check().0, Some(0));
}

/// Runs `args` while nobody may read `file`. `None` when that does not stop
/// the user, who is root.
fn run_without_permission_to(sb: &Sandbox, file: &Path, args: &str) -> Option<Output> {
    let mode = || std::fs::metadata(file).unwrap().permissions().mode() & 0o777;
    let set_mode = |mode| {
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let usual = mode();
    set_mode(0o000);
    let is_root = std::fs::read(file).is_ok();
    let output = sb.run(args);
    let left = mode();
    set_mode(usual);
    if is_root {
        eprintln!("skipped: permissions do not stop root");
        return None;
    }
    assert_eq!(left, 0o000, "{args}");
    Some(output)
}

#[test]
fn a_link_to_a_rule_outside_is_removed_without_permission_to_read_it() {
    for (args, is_orphaned, langs) in [
        ("uninstall --lang go", false, Some(["rust"].as_slice())),
        ("uninstall --lang go --lang rust", false, None),
        ("uninstall --lang go", true, Some(&["rust"])),
        ("update", true, Some(&["go", "rust"])),
        ("install --lang go", true, Some(&["go", "rust"])),
    ] {
        let case = format!("{args}, orphaned: {is_orphaned}");
        let sb = Sandbox::new();
        let copy = sb.installed("go/errors.md");
        let real = sb.at("outside/errors.md");
        sb.swap_for_link(&copy, &real);
        if is_orphaned {
            std::fs::remove_file(sb.source("lang/go/errors.md")).unwrap();
        }
        let before = tree(&sb.at("outside"));

        let Some(output) = run_without_permission_to(&sb, &real, args) else {
            return;
        };

        assert_eq!(output.status.code(), Some(0), "{case}: {output:?}");
        let line = format!(
            "removed: {} (only the link to {})\n",
            copy.display(),
            real.display()
        );
        assert!(text(&output.stdout).contains(&line), "{case}: {output:?}");
        assert!(is_gone(&copy), "{case}");
        assert_eq!(tree(&sb.at("outside")), before, "{case}");
        match langs {
            Some(langs) => {
                assert_eq!(sb.recorded("langs"), serde_json::json!(langs), "{case}");
                assert_eq!(sb.check().0, Some(0), "{case}");
            }
            None => assert_eq!(rules_and_record(&sb.installed("")), NOTHING, "{case}"),
        }
    }
}

#[test]
fn an_orphaned_rule_in_a_folder_outside_is_kept_without_permission_to_read_it() {
    let sb = Sandbox::new();
    sb.swap_for_link(&sb.installed("go"), &sb.at("outside/go"));
    std::fs::remove_file(sb.source("lang/go/errors.md")).unwrap();
    let real = sb.at("outside/go/errors.md");
    let before = tree(&sb.at("outside"));

    for (args, code) in [("check", 1), ("update", 0), ("install --lang go", 0)] {
        let Some(output) = run_without_permission_to(&sb, &real, args) else {
            return;
        };

        assert_eq!(output.status.code(), Some(code), "{args}: {output:?}");
        assert!(text(&output.stdout).contains("outside the project, so not removed"));
        assert_eq!(tree(&sb.at("outside")), before, "{args}");
    }
}

#[test]
fn a_rule_that_has_to_be_read_stops_the_command_without_permission() {
    for (target, args) in [
        ("outside/errors.md", "check"),
        ("outside/errors.md", "update"),
        ("outside/errors.md", "install --lang go"),
        ("outside/errors.md", "restore --rule go/errors.md"),
        ("project/kept/errors.md", "uninstall --lang go"),
    ] {
        let sb = Sandbox::new();
        let real = sb.at(target);
        sb.swap_for_link(&sb.installed("go/errors.md"), &real);
        let before = tree(sb.tmp.path());

        let Some(output) = run_without_permission_to(&sb, &real, args) else {
            return;
        };

        let case = format!("{target}, {args}: {output:?}");
        assert_eq!(output.status.code(), Some(2), "{case}");
        let reason = "Error: cannot read the rule go/errors.md: ";
        assert!(text(&output.stderr).starts_with(reason), "{case}");
        assert_eq!(tree(sb.tmp.path()), before, "{case}");
    }
}

#[test]
fn an_orphaned_rule_is_reported_without_permission_to_read_it() {
    for (folder, real, runs) in [
        (
            None,
            "project/.claude/rules/atelier/code-style/go/errors.md",
            [("check", 1), ("update", 2)],
        ),
        (
            None,
            "project/kept/errors.md",
            [("check", 1), ("update", 2)],
        ),
        (
            Some("outside/go"),
            "project/kept/errors.md",
            [("check", 1), ("update", 0)],
        ),
    ] {
        let sb = Sandbox::new();
        let copy = sb.installed("go/errors.md");
        let real = sb.at(real);
        if real != copy {
            sb.swap_for_link(&copy, &real);
        }
        if let Some(folder) = folder {
            sb.swap_for_link(&sb.installed("go"), &sb.at(folder));
        }
        std::fs::remove_file(sb.source("lang/go/errors.md")).unwrap();

        for (args, code) in runs {
            let Some(output) = run_without_permission_to(&sb, &real, args) else {
                return;
            };
            let case = format!("{folder:?}, {}, {args}: {output:?}", real.display());
            assert_eq!(output.status.code(), Some(code), "{case}");
            if args == "check" {
                assert!(
                    text(&output.stdout).contains("go/errors.md=ORPHANED"),
                    "{case}"
                );
            }
            assert!(real.is_file(), "{case}");
        }
    }
}

#[test]
fn a_linked_app_without_a_record_is_kept_outside_when_languages_go() {
    for (args, is_last) in [
        ("uninstall --lang go", false),
        ("uninstall --lang go --lang rust", true),
    ] {
        let sb = Sandbox::new();
        std::fs::remove_file(sb.installed("installed.json")).unwrap();
        let folder = sb.installed("cli");
        sb.swap_for_link(&folder, &sb.at("outside/cli"));
        let before = tree(&sb.at("outside"));

        let output = sb.run(args);

        assert_eq!(output.status.code(), Some(0), "{args}: {output:?}");
        assert_eq!(tree(&sb.at("outside")), before, "{args}");
        assert_eq!(is_gone(&folder), is_last, "{args}: {output:?}");
        if is_last {
            assert_eq!(rules_and_record(&sb.installed("")), NOTHING);
        } else {
            assert_eq!(sb.recorded("langs"), serde_json::json!(["rust"]));
            assert_eq!(sb.recorded("apps"), serde_json::json!(["cli"]));
        }
    }
}

fn mode_of(path: &Path) -> u32 {
    let permissions = std::fs::metadata(path).unwrap().permissions();
    permissions.mode() & 0o7777
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn a_backup_is_as_private_as_the_file_it_keeps() {
    type Prepare = fn(&Sandbox) -> PathBuf;
    let cases: [(&str, &str, Prepare); 5] = [
        ("a changed rule", "update", |sb| {
            sb.installed("go/errors.md")
        }),
        ("an orphaned rule", "update", |sb| sb.installed("go/old.md")),
        ("a removed rule", "uninstall --lang go", |sb| {
            sb.installed("go/errors.md")
        }),
        ("a rule outside", "update", |sb| {
            let real = sb.at("outside/errors.md");
            write(&real, MARK);
            replace_with_link(&sb.installed("go/errors.md"), &real);
            real
        }),
        ("a link in the project", "uninstall --lang go", |sb| {
            let real = sb.at("project/kept.md");
            write(&real, MARK);
            replace_with_link(&sb.installed("go/errors.md"), &real);
            real
        }),
    ];
    for (case, args, prepare) in cases {
        for (mode, expected) in [
            (0o600, 0o600),
            (0o400, 0o400),
            (0o640, 0o640),
            (0o644, 0o644),
            (0o4755, 0o755),
        ] {
            let sb = Sandbox::new();
            let original = prepare(&sb);
            write(&original, MARK);
            set_mode(&original, mode);

            let output = sb.run(args);

            let case = format!("{case}, {mode:o}: {output:?}");
            let stops = mode == 0o400 && args == "update" && !case.contains("orphaned");
            if !stops {
                assert_eq!(output.status.code(), Some(0), "{case}");
            }
            let folders = [sb.installed("go"), original.parent().unwrap().to_path_buf()];
            let mut left: Vec<_> = folders.iter().flat_map(|folder| backups(folder)).collect();
            left.retain(|(_, content)| content == MARK);
            assert!(!left.is_empty(), "{case}");
            for (backup, _) in left {
                assert_eq!(mode_of(&backup), expected, "{case}");
            }
        }
    }
}

#[test]
fn a_backup_with_another_group_is_only_for_its_owner() {
    let groups = std::process::Command::new("id").arg("-G").output().unwrap();
    let sb = Sandbox::new();
    let rule = sb.installed("go/errors.md");
    write(&rule, MARK);
    let usual = std::fs::metadata(&rule).unwrap().gid();
    let mut others = text(&groups.stdout)
        .split_whitespace()
        .map(|group| group.parse::<u32>().unwrap())
        .filter(|group| *group != usual);
    let given = others.find(|group| std::os::unix::fs::chown(&rule, None, Some(*group)).is_ok());
    if given.is_none() {
        eprintln!("skipped: this user has no second group");
        return;
    }
    set_mode(&rule, 0o664);

    let output = sb.run("update");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let left = backups(&sb.installed("go"));
    assert_eq!(left.len(), 1);
    assert_eq!(mode_of(&left[0].0), 0o600);
}

/// A new rule to install, and the record moved to `target` behind a link.
fn with_the_record_at(target: &str) -> Sandbox {
    let sb = with_work_to_do();
    write(&sb.installed("go/errors.md"), "edited\n");
    let record = sb.installed("installed.json");
    let written = std::fs::read_to_string(&record).unwrap();
    write(&record, &written.replacen('{', "{ \"note\": 1,", 1));
    sb.swap_for_link(&record, &sb.at(target));
    sb
}

const CHANGING_THE_RECORD: [&str; 5] = [
    "update",
    "install --lang go",
    "restore --rule go/new.md",
    "uninstall --lang go",
    "uninstall --app cli",
];

#[test]
fn a_record_outside_is_backed_up_there_before_it_changes() {
    for args in CHANGING_THE_RECORD {
        let sb = with_the_record_at("outside/shared/installed.json");
        let real = std::fs::canonicalize(sb.at("outside/shared/installed.json")).unwrap();
        let before = std::fs::read_to_string(&real).unwrap();

        let output = sb.run(args);

        assert_eq!(output.status.code(), Some(0), "{args}: {output:?}");
        let left = backups(real.parent().unwrap());
        assert_eq!(left.len(), 1, "{args}: {output:?}");
        assert_eq!(left[0].1, before, "{args}");
        assert_ne!(std::fs::read_to_string(&real).unwrap(), before, "{args}");
        let record = sb.installed("installed.json");
        assert_eq!(
            text(&output.stdout).lines().next().unwrap(),
            format!(
                "updated: {} (backup: {})",
                record.display(),
                left[0].0.display()
            ),
            "{args}"
        );
        assert!(std::fs::symlink_metadata(&record).unwrap().is_symlink());
    }
}

#[test]
fn a_record_outside_that_stays_as_it_is_has_no_backup() {
    for (args, is_unlinked) in [
        ("update", false),
        ("install --lang go", false),
        ("restore --rule go/naming.md", false),
        ("uninstall --lang go --lang rust", true),
    ] {
        let sb = with_the_record_at("outside/shared/installed.json");
        std::fs::remove_file(sb.source("lang/go/new.md")).unwrap();
        std::fs::remove_file(sb.installed("go/naming.md")).unwrap();
        let folder = sb.at("outside/shared");
        let before = tree(&folder);

        let output = sb.run(args);

        assert_eq!(output.status.code(), Some(0), "{args}: {output:?}");
        assert!(!text(&output.stdout).contains("updated: "), "{output:?}");
        assert_eq!(tree(&folder), before, "{args}");
        assert_eq!(is_gone(&sb.installed("installed.json")), is_unlinked);
    }
}

#[test]
fn a_record_that_is_not_a_link_out_of_the_project_has_no_backup() {
    let linked = PARENTS.iter().map(|part| (*part, "outside/shared"));
    for (linked, target) in linked.chain([("record", "project/kept/installed.json")]) {
        for args in &CHANGING_THE_RECORD[..3] {
            let sb = if linked == "record" {
                with_the_record_at(target)
            } else {
                let sb = with_work_to_do();
                sb.swap_for_link(&linked_path(&sb, linked), &sb.at(target));
                sb
            };

            let output = sb.run(args);

            let case = format!("{args}, {linked}: {output:?}");
            assert_eq!(output.status.code(), Some(0), "{case}");
            assert!(!text(&output.stdout).contains("updated: "), "{case}");
            let named = tree(sb.tmp.path())
                .into_iter()
                .filter(|(path, ..)| path.to_str().unwrap().contains("installed.json.bak-"));
            assert_eq!(named.count(), 0, "{case}");
        }
    }
}

#[test]
fn nothing_changes_when_the_record_outside_cannot_be_backed_up() {
    for args in CHANGING_THE_RECORD {
        let sb = with_the_record_at("outside/locked/installed.json");
        write(&sb.at("outside/open/comments.md"), MARK);
        replace_with_link(
            &sb.installed("base/comments.md"),
            &sb.at("outside/open/comments.md"),
        );
        let locked = sb.at("outside/locked");
        set_mode(&locked, 0o555);
        if std::fs::write(locked.join("probe"), "").is_ok() {
            eprintln!("skipped: root can write to every folder");
            return;
        }
        let before = tree(sb.tmp.path());

        let output = sb.run(args);

        set_mode(&locked, 0o755);
        assert_eq!(output.status.code(), Some(2), "{args}: {output:?}");
        assert!(output.stdout.is_empty(), "{args}: {output:?}");
        let stderr = text(&output.stderr);
        assert!(stderr.contains("outside/locked"), "{args}: {stderr}");
        assert_eq!(stderr.lines().count(), 1, "{args}: {stderr}");
        assert_eq!(tree(sb.tmp.path()), before, "{args}");
        if args.starts_with("uninstall") {
            assert!(stderr.contains(", so nothing was changed: "), "{stderr}");
        }
    }
}

#[test]
fn nothing_changes_when_every_name_for_the_backup_of_the_record_is_taken() {
    let sb = with_the_record_at("outside/shared/installed.json");
    let first = format!("installed.json.bak-{TS}");
    let names = (2..=100).map(|n| format!("{first}-{n}"));
    for name in names.chain([first.clone()]) {
        write(&sb.at("outside/shared").join(name), "taken\n");
    }
    let before = tree(sb.tmp.path());

    let error = update_with_the_clock_still(&sb).unwrap_err();

    assert!(error.contains("no free name for a backup"), "{error}");
    assert_eq!(tree(sb.tmp.path()), before);
}

#[test]
fn the_backup_of_the_record_is_named_on_one_line_when_its_folder_has_a_line_break() {
    let sb = with_the_record_at("out\nside/installed.json");

    let output = sb.run("uninstall --app cli");

    let stdout = text(&output.stdout);
    assert!(stdout.contains(r"out\u{a}side/installed.json.bak-"));
    assert_eq!(stdout.lines().count(), 3, "{stdout}");
}

#[test]
fn a_rule_that_was_just_written_is_not_offered_for_deletion() {
    if !ignores_case() {
        return;
    }
    for args in SYNCING {
        let sb = Sandbox::new();
        let record = sb.installed("installed.json");
        let written = std::fs::read_to_string(&record).unwrap();
        write(&record, &written.replace("\"go/errors.md\",", ""));
        std::fs::remove_file(sb.installed("go/errors.md")).unwrap();
        write(&sb.installed("go/Errors.md"), MARK);
        std::fs::hard_link(sb.installed("go/Errors.md"), sb.installed("go/old.md")).unwrap();
        sb.swap_for_link(&sb.installed("go"), &sb.at("outside/go"));
        let (code, checked) = sb.check();
        assert_eq!(code, Some(1));
        assert!(checked.contains("code-style/go/errors.md=NEW ("));
        assert!(checked.contains("code-style/go/Errors.md=ORPHANED ("));

        let output = sb.run(args);

        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let stdout = text(&output.stdout);
        assert_eq!(named_backups(stdout).len(), 1, "{stdout}");
        let kept: Vec<&str> = stdout
            .lines()
            .filter(|line| line.starts_with("kept: "))
            .collect();
        assert_eq!(kept.len(), 1, "{stdout}");
        assert!(kept[0].contains("go/old.md"), "{stdout}");
        assert!(stdout.contains(", 1 kept"), "{stdout}");
    }
}

/// The code and the errors, or `None` when it has not ended in five seconds.
fn run_for_a_while(sb: &Sandbox, args: &str) -> Option<(Option<i32>, String)> {
    let errors = sb.at("errors");
    let mut started = std::process::Command::new(env!("CARGO_BIN_EXE_atelier"))
        .env("HOME", sb.at("home"))
        .arg("code-style")
        .args(args.split(' '))
        .arg("--plugin-root")
        .arg(sb.at("plugin"))
        .arg("--project-dir")
        .arg(sb.at("project"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&errors).unwrap())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(status) = started.try_wait().unwrap() {
            return Some((status.code(), std::fs::read_to_string(errors).unwrap()));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    started.kill().unwrap();
    started.wait().unwrap();
    None
}

/// What is in `dir`, without opening what is not a file.
fn names_and_rules(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let meta = std::fs::symlink_metadata(&path).unwrap();
        if meta.is_dir() {
            found.extend(names_and_rules(&path));
        }
        let content = if meta.is_file() {
            std::fs::read_to_string(&path).unwrap()
        } else {
            format!("{:?}", meta.file_type())
        };
        found.push((path, content));
    }
    found.sort();
    found
}

#[test]
fn a_new_rule_whose_place_is_taken_in_another_case_stops_before_any_change() {
    if !ignores_case() {
        return;
    }
    for args in SYNCING {
        for kind in ["a pipe", "a link to a pipe", "a folder"] {
            for is_outside in [true, false] {
                let sb = with_work_to_do();
                let taken = sb.installed("go/New.md");
                let pipe = sb.at("project/pipe");
                let made = match kind {
                    "a pipe" => mkfifo(&taken),
                    "a link to a pipe" => {
                        link(&pipe, &taken);
                        mkfifo(&pipe)
                    }
                    _ => std::fs::create_dir(&taken).is_ok(),
                };
                assert!(made);
                if is_outside {
                    sb.swap_for_link(&sb.installed("go"), &sb.at("outside/go"));
                }
                let before = names_and_rules(&sb.at("project"));
                let outside = names_and_rules(&sb.at("outside"));

                let ended = run_for_a_while(&sb, args);

                let case = format!("{args}, {kind}, outside: {is_outside}");
                let (code, stderr) = ended.unwrap_or_else(|| panic!("{case}: does not end"));
                assert_eq!(code, Some(2), "{case}: {stderr}");
                assert!(stderr.contains("go/new.md"), "{case}: {stderr}");
                assert!(stderr.contains("then re-run"), "{case}: {stderr}");
                assert_eq!(names_and_rules(&sb.at("project")), before, "{case}");
                assert_eq!(names_and_rules(&sb.at("outside")), outside, "{case}");
            }
        }
    }
}

fn mkfifo(path: &Path) -> bool {
    let made = std::process::Command::new("mkfifo").arg(path).status();
    made.unwrap().success()
}

#[test]
fn a_new_rule_is_still_written_through_a_broken_link_named_in_another_case() {
    if !ignores_case() {
        return;
    }
    for args in SYNCING {
        let sb = with_work_to_do();
        link(&sb.at("project/made.md"), &sb.installed("go/New.md"));

        let output = sb.run(args);

        assert_eq!(output.status.code(), Some(0), "{args}: {output:?}");
        let made = std::fs::read_to_string(sb.at("project/made.md")).unwrap();
        assert_eq!(made, "# new\n");
    }
}
