//! `code-style` when symbolic links lie on the way to the installed rules.

use assert_cmd::Command;
use predicates::prelude::*;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::SystemTime;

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
        for args in ["--lang go", "--lang go --lang rust --app cli"] {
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
        ("base/comments.md", "uninstall --lang go --lang rust"),
    ] {
        let sb = Sandbox::new();
        let copy = sb.installed(rule);
        let target = sb.at("outside/rule.md");
        sb.swap_for_link(&copy, &target);
        let before = tree(&sb.at("outside"));

        let output = sb.run(args);

        assert_eq!(output.status.code(), Some(0), "{rule}: {output:?}");
        let line = format!(
            "removed: {0} (only the link to {1}, backup: {0}.bak-",
            copy.display(),
            target.display()
        );
        let stdout = text(&output.stdout);
        assert!(stdout.contains(&line), "{rule}: {stdout}");
        assert_eq!(tree(&sb.at("outside")), before, "{rule}");
        assert!(is_gone(&copy), "{rule}");
        let backups = tree(copy.parent().unwrap());
        let backup = format!("{}.bak-", copy.display());
        assert!(
            backups.iter().any(
                |(path, _, content)| path.to_str().unwrap().starts_with(&backup)
                    && *content == std::fs::read(&target).unwrap()
            ),
            "{rule}: {backups:?}"
        );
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
            sb.swap_for_link(&path, &sb.at("outside/shared"));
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
fn update_removes_an_orphaned_rule_through_a_linked_folder_with_a_backup() {
    let sb = Sandbox::new();
    sb.swap_for_link(&sb.installed("go"), &sb.at("outside/go"));
    std::fs::remove_file(sb.source("lang/go/errors.md")).unwrap();

    let output = sb.run("update");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(is_gone(&sb.at("outside/go/errors.md")));
    let left = tree(&sb.at("outside/go"));
    assert!(
        left.iter().any(
            |(path, _, content)| path.to_str().unwrap().contains("errors.md.bak-")
                && content == b"# lang/go/errors.md\n"
        ),
        "{left:?}"
    );
    assert!(std::fs::symlink_metadata(sb.installed("go"))
        .unwrap()
        .is_symlink());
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
