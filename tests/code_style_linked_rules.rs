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

const SELECTIONS: [&str; 5] = [
    "uninstall --lang go",
    "uninstall --lang go --app cli",
    "uninstall --app cli",
    "uninstall --lang go --lang rust",
    "uninstall --lang go --lang rust --app cli",
];

#[test]
fn uninstall_stops_when_a_parent_folder_leads_out_of_the_project() {
    let mut wrong = Vec::new();
    for parent in PARENTS {
        for args in SELECTIONS {
            let sb = Sandbox::new();
            let link = sb.at("project").join(parent);
            sb.swap_for_link(&link, &sb.at("outside/shared"));
            let real = std::fs::canonicalize(sb.installed("")).unwrap();
            let before = tree(sb.tmp.path());

            let output = sb.run(args);

            let expected = format!(
                "Error: the rules are outside the project, so nothing was changed: {} is a symbolic link, and the rules are really in {}. To detach only this project, remove that link yourself; whatever else it leads to is detached too. To remove the rules for everyone who uses them, delete what is in {} yourself.\n",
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
                "yourself, or run uninstall with --project-dir {}.\n",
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
fn a_neighbour_whose_name_starts_like_the_project_is_outside() {
    let sb = Sandbox::new();
    sb.swap_for_link(&sb.at("project/.claude"), &sb.at("project2/.claude"));
    let before = tree(sb.tmp.path());

    let output = sb.run("uninstall --lang go");

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(tree(sb.tmp.path()), before);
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
        for args in ["--lang go", "--lang go --lang rust --lang cli"] {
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
        "outside the project, so not removed — if no one needs it, delete {} yourself",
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
    let sb = with_orphans();
    let copy = sb.installed("go/errors.md");
    sb.swap_for_link(&copy, &sb.at("outside/notes.md"));
    let before = tree(&sb.at("outside"));

    let output = sb.run("update");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let line = format!("removed: {0} (backup: {0}.bak-", copy.display());
    assert!(text(&output.stdout).contains(&line), "{output:?}");
    assert!(is_gone(&copy));
    assert_eq!(tree(&sb.at("outside")), before);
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
    for (group, file, has_record) in [
        ("cli", "output.md", false),
        ("cli", "output.md", true),
        ("base", "comments.md", true),
    ] {
        let sb = Sandbox::new();
        let record = sb.installed("installed.json");
        if has_record {
            let json = std::fs::read_to_string(&record).unwrap();
            let mut json: serde_json::Value = serde_json::from_str(&json).unwrap();
            json["langs"].as_array_mut().unwrap().push(group.into());
            write(&record, &json.to_string());
        } else {
            std::fs::remove_file(&record).unwrap();
        }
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

#[test]
fn a_rule_named_in_another_case_is_backed_up_once_before_it_changes() {
    let probe = tempfile::TempDir::new().unwrap();
    std::fs::write(probe.path().join("probe"), "").unwrap();
    if !probe.path().join("PROBE").exists() {
        eprintln!("skipped: names that differ only in case are two files on this volume");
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
    let cases: [(&str, Prepare, &str); 11] = [
        (
            "another name",
            |sb, rule| {
                write(&sb.at("outside/notes.md"), "mine\n");
                replace_with_link(rule, &sb.at("outside/notes.md"));
            },
            "is not named errors.md",
        ),
        (
            "another name with the content of the rule",
            |sb, rule| {
                write(&sb.at("outside/notes.md"), "# lang/go/errors.md\n");
                replace_with_link(rule, &sb.at("outside/notes.md"));
            },
            "is not named errors.md",
        ),
        (
            "missing, same name",
            |sb, rule| replace_with_link(rule, &sb.at("outside/errors.md")),
            "is not a file",
        ),
        (
            "missing, another name",
            |sb, rule| replace_with_link(rule, &sb.at("outside/notes.md")),
            "is not named errors.md",
        ),
        (
            "a link to a link",
            |sb, rule| {
                write(&sb.at("outside/notes.md"), "mine\n");
                link(Path::new("notes.md"), &sb.at("outside/errors.md"));
                replace_with_link(rule, &sb.at("outside/errors.md"));
            },
            "is not named errors.md",
        ),
        (
            "in a linked group",
            |sb, _| {
                sb.swap_for_link(&sb.installed("go"), &sb.at("outside/go"));
                write(&sb.at("outside/go/notes.txt"), "mine\n");
                replace_with_link(&sb.at("outside/go/errors.md"), Path::new("notes.txt"));
            },
            "is not named errors.md",
        ),
        (
            "another case in the link",
            |sb, rule| {
                write(&sb.at("outside/ERRORS.md"), "mine\n");
                replace_with_link(rule, &sb.at("outside/ERRORS.md"));
            },
            "is not named errors.md",
        ),
        (
            "another case in the folder",
            |sb, rule| {
                write(&sb.at("outside/ERRORS.md"), "mine\n");
                replace_with_link(rule, &sb.at("outside/errors.md"));
            },
            "outside the project",
        ),
        (
            "a folder",
            |sb, rule| {
                std::fs::create_dir(sb.at("outside/errors.md")).unwrap();
                replace_with_link(rule, &sb.at("outside/errors.md"));
            },
            "is not a file",
        ),
        (
            "a loop",
            |_, rule| replace_with_link(rule, rule),
            "cannot be followed",
        ),
        (
            "no parent folder",
            |sb, rule| replace_with_link(rule, &sb.at("outside/none/errors.md")),
            "cannot be followed",
        ),
    ];
    let mut wrong = Vec::new();
    for args in WRITING {
        for (case, prepare, reason) in cases {
            let sb = with_work_to_do();
            let rule = sb.installed("go/errors.md");
            prepare(&sb, &rule);
            let before = tree(sb.tmp.path());

            let output = sb.run(args);

            let stderr = text(&output.stderr);
            let start = format!(
                "Error: nothing was changed: {} is a symbolic link ",
                rule.display()
            );
            if output.status.code() != Some(2)
                || !output.stdout.is_empty()
                || !stderr.starts_with(&start)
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
