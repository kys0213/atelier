use assert_cmd::Command;
use predicates::prelude::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn atelier() -> Command {
    Command::cargo_bin("atelier").expect("locate `atelier` cargo binary")
}

fn write(path: &str, content: &str) {
    let path = Path::new(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

struct Fixture {
    tmp: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let fx = Fixture {
            tmp: tempfile::TempDir::new().unwrap(),
        };
        for (group, file) in [
            ("go", "go-errors.md"),
            ("go", "go-naming.md"),
            ("rust", "rust-naming.md"),
            ("base", "comments.md"),
            ("cli", "cli-output.md"),
            ("library", "library-api.md"),
        ] {
            write(&fx.source(group, file), &format!("# {group}/{file}\n"));
        }
        std::fs::create_dir_all(fx.project_dir()).unwrap();
        fx
    }

    fn at(&self, rel: &str) -> String {
        self.tmp.path().join(rel).to_str().unwrap().to_string()
    }

    fn plugin_root(&self) -> String {
        self.at("plugin")
    }

    fn project_dir(&self) -> String {
        self.at("project")
    }

    fn source(&self, group: &str, file: &str) -> String {
        let dir = match group {
            "base" => "base".to_string(),
            "cli" | "library" => format!("app/{group}"),
            lang => format!("lang/{lang}"),
        };
        self.at(&format!("plugin/rules/code-style/{dir}/{file}"))
    }

    fn copy(&self, group: &str, file: &str) -> String {
        self.at(&format!(
            "project/.claude/rules/atelier/code-style/{group}/{file}"
        ))
    }

    fn cmd(&self, sub: &str, langs: &[&str]) -> Command {
        let mut cmd = atelier();
        cmd.timeout(std::time::Duration::from_secs(20))
            .args(["code-style", sub, "--plugin-root", &self.plugin_root()])
            .args(["--project-dir", &self.project_dir()]);
        for lang in langs {
            cmd.args(["--lang", lang]);
        }
        cmd
    }
}

#[test]
fn code_style_bare_prints_help_and_exits_zero() {
    atelier()
        .arg("code-style")
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

#[test]
fn install_go_installs_base_and_check_is_ok() {
    let fx = Fixture::new();

    fx.cmd("install", &["go"])
        .assert()
        .success()
        .stdout(predicate::str::contains(format!(
            "installed: {}",
            fx.copy("base", "comments.md")
        )))
        .stdout(predicate::str::contains(
            "→ 3 installed, 0 synced, 0 removed, 0 unchanged, 0 excluded",
        ));
    assert!(Path::new(&fx.copy("go", "go-naming.md")).is_file());
    assert!(!Path::new(&fx.copy("rust", "rust-naming.md")).exists());

    fx.cmd("check", &[]).assert().success().stdout(
        "code-style/base/comments.md=OK\n\
         code-style/go/go-errors.md=OK\n\
         code-style/go/go-naming.md=OK\n\
         → 3 checked, 0 drifted, 0 new, 0 orphaned, 0 excluded\n",
    );
    assert!(Path::new(&fx.at("project/.claude/rules/atelier/code-style/installed.json")).is_file());
}

#[test]
fn install_with_app_installs_it_beside_the_language() {
    let fx = Fixture::new();

    fx.cmd("install", &["go"])
        .args(["--app", "cli"])
        .assert()
        .success();

    assert_eq!(
        std::fs::read_to_string(fx.copy("cli", "cli-output.md")).unwrap(),
        "# cli/cli-output.md\n"
    );
    fx.cmd("check", &[])
        .assert()
        .success()
        .stdout(predicate::str::contains("code-style/cli/cli-output.md=OK"));
}

#[test]
fn deleted_copy_is_excluded_until_restored() {
    let fx = Fixture::new();
    fx.cmd("install", &["go"]).assert().success();
    std::fs::remove_file(fx.copy("base", "comments.md")).unwrap();

    fx.cmd("check", &[])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "code-style/base/comments.md=EXCLUDED",
        ));
    fx.cmd("update", &[]).assert().success();
    assert!(!Path::new(&fx.copy("base", "comments.md")).exists());

    atelier()
        .args(["code-style", "restore", "--plugin-root", &fx.plugin_root()])
        .args(["--project-dir", &fx.project_dir()])
        .args(["--rule", "base/comments.md"])
        .assert()
        .success()
        .stdout(predicate::str::contains(format!(
            "installed: {}",
            fx.copy("base", "comments.md")
        )));
    fx.cmd("check", &[])
        .assert()
        .success()
        .stdout(predicate::str::contains("code-style/base/comments.md=OK"));
}

#[test]
fn uninstall_drops_the_language_and_keeps_the_rest() {
    let fx = Fixture::new();
    fx.cmd("install", &["go", "rust"]).assert().success();

    fx.cmd("uninstall", &["rust"]).assert().success();

    assert!(!Path::new(&fx.copy("rust", "rust-naming.md")).exists());
    assert!(Path::new(&fx.copy("base", "comments.md")).is_file());
    fx.cmd("check", &[]).assert().success();
}

#[test]
fn uninstall_points_to_app_for_an_installed_app_given_as_a_language() {
    let fx = Fixture::new();
    fx.cmd("install", &["go"])
        .args(["--app", "cli"])
        .assert()
        .success();
    let before = project_files(Path::new(&fx.project_dir()));

    for (name, hint) in [
        ("cli", ". cli is an app, so use --app cli"),
        ("library", ""),
        ("nope", ""),
    ] {
        fx.cmd("uninstall", &[name])
            .assert()
            .code(2)
            .stdout(predicate::str::is_empty())
            .stderr(format!(
                "Error: language not installed: {name} (installed: go){hint}\n"
            ));
    }
    assert_eq!(project_files(Path::new(&fx.project_dir())), before);

    fx.cmd("uninstall", &[])
        .args(["--app", "cli"])
        .assert()
        .success();
}

#[test]
fn project_dir_defaults_to_cwd() {
    let fx = Fixture::new();
    atelier()
        .current_dir(fx.project_dir())
        .args(["code-style", "install", "--plugin-root", &fx.plugin_root()])
        .args(["--lang", "rust"])
        .assert()
        .success();
    assert!(Path::new(&fx.copy("rust", "rust-naming.md")).is_file());
}

#[test]
fn modified_source_is_drifted_then_update_restores_ok_with_backup() {
    let fx = Fixture::new();
    fx.cmd("install", &["go"]).assert().success();
    write(&fx.source("go", "go-naming.md"), "# go naming v2\n");

    fx.cmd("check", &["go"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains(format!(
            "code-style/go/go-naming.md=DRIFTED ({})",
            fx.copy("go", "go-naming.md")
        )));
    fx.cmd("update", &[])
        .assert()
        .success()
        .stdout(predicate::str::contains(format!(
            "synced: {} (backup: ",
            fx.copy("go", "go-naming.md")
        )));
    fx.cmd("check", &[]).assert().success();

    assert_eq!(
        std::fs::read_to_string(fx.copy("go", "go-naming.md")).unwrap(),
        "# go naming v2\n"
    );
    let backups: Vec<_> = std::fs::read_dir(fx.at("project/.claude/rules/atelier/code-style/go"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("go-naming.md.bak-")
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(
        std::fs::read_to_string(backups[0].path()).unwrap(),
        "# go/go-naming.md\n"
    );
}

#[test]
fn new_source_file_is_new_then_update_installs_it() {
    let fx = Fixture::new();
    fx.cmd("install", &["go"]).assert().success();
    write(&fx.source("base", "testing.md"), "# testing\n");

    fx.cmd("check", &[])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("code-style/base/testing.md=NEW"));
    fx.cmd("update", &[])
        .assert()
        .success()
        .stdout(predicate::str::contains(format!(
            "installed: {}",
            fx.copy("base", "testing.md")
        )));
    fx.cmd("check", &[]).assert().success();
}

#[test]
fn removed_source_is_orphaned_then_update_removes_copy() {
    let fx = Fixture::new();
    fx.cmd("install", &["go"]).assert().success();
    std::fs::remove_file(fx.source("go", "go-errors.md")).unwrap();

    fx.cmd("check", &[])
        .assert()
        .code(1)
        .stdout(predicate::str::contains(
            "code-style/go/go-errors.md=ORPHANED",
        ))
        .stdout(predicate::str::contains("1 orphaned"));
    fx.cmd("update", &[])
        .assert()
        .success()
        .stdout(predicate::str::contains(format!(
            "removed: {} (backup: ",
            fx.copy("go", "go-errors.md")
        )));
    assert!(!Path::new(&fx.copy("go", "go-errors.md")).exists());
    fx.cmd("check", &[]).assert().success();
}

#[test]
fn unknown_lang_exits_two() {
    let fx = Fixture::new();
    for sub in ["install", "update", "check"] {
        fx.cmd(sub, &["cobol"])
            .assert()
            .code(2)
            .stderr(predicate::str::contains(
                "Error: unknown language: cobol — expected one of: go, rust",
            ));
    }
    assert!(!Path::new(&fx.at("project/.claude")).exists());
}

#[test]
fn install_without_lang_exits_two() {
    let fx = Fixture::new();
    fx.cmd("install", &[])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("at least one --lang is required"));
}

#[test]
fn check_with_nothing_installed_says_so_on_one_line_and_exits_two() {
    let fx = Fixture::new();
    let root = fx.at("project/.claude/rules/atelier/code-style");
    let is_not_installed = || {
        fx.cmd("check", &[])
            .assert()
            .code(2)
            .stdout(format!("code-style=NOT_INSTALLED ({root})\n"))
            .stderr(format!(
                "Error: no code-style language installed in {root} — pass --lang or run install\n"
            ));
    };

    is_not_installed();
    write(&fx.copy("base", "comments.md"), "# base/comments.md\n");
    is_not_installed();

    fx.cmd("update", &[])
        .assert()
        .code(2)
        .stdout(predicate::str::is_empty());
    fx.cmd("check", &["go"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("code-style/go/go-naming.md=NEW"))
        .stdout(predicate::str::contains("NOT_INSTALLED").not());
}

/// How a script that knows the status line finds that nothing is installed.
fn status_line_says_not_installed(checked: &std::process::Output) -> bool {
    let stdout = std::str::from_utf8(&checked.stdout).unwrap();
    checked.status.code() == Some(2)
        && stdout
            .lines()
            .any(|line| line.starts_with("code-style=NOT_INSTALLED"))
}

/// How the plugins that read the error message find it.
fn error_says_not_installed(checked: &std::process::Output) -> bool {
    checked.status.code() == Some(2)
        && checked
            .stderr
            .starts_with(b"Error: no code-style language installed")
}

#[test]
fn both_ways_to_find_a_missing_install_agree() {
    let record = "project/.claude/rules/atelier/code-style/installed.json";
    let absent = Fixture::new();
    let base_only = Fixture::new();
    write(
        &base_only.copy("base", "comments.md"),
        "# base/comments.md\n",
    );
    let broken = Fixture::new();
    write(&broken.at(record), "{");
    let repeated = Fixture::new();
    write(&repeated.at(record), r#"{"langs":["go"],"x":1,"x":2}"#);
    let not_utf8 = Fixture::new();
    write(&not_utf8.at(record), "");
    std::fs::write(not_utf8.at(record), [0xff]).unwrap();
    let no_source = Fixture::new();
    std::fs::remove_dir_all(no_source.plugin_root()).unwrap();
    let installed = Fixture::new();
    installed.cmd("install", &["go"]).assert().success();

    for (case, fx, code, is_missing) in [
        ("absent", &absent, 2, true),
        ("base only", &base_only, 2, true),
        ("broken record", &broken, 2, false),
        ("repeated key", &repeated, 2, false),
        ("record not in UTF-8", &not_utf8, 2, false),
        ("no source", &no_source, 2, false),
        ("installed", &installed, 0, false),
    ] {
        let checked = fx.cmd("check", &[]).output().unwrap();
        assert_eq!(checked.status.code(), Some(code), "{case}");
        assert_eq!(
            status_line_says_not_installed(&checked),
            is_missing,
            "{case}: {checked:?}"
        );
        assert_eq!(
            error_says_not_installed(&checked),
            is_missing,
            "{case}: {checked:?}"
        );
        if code == 2 && !is_missing {
            assert!(checked.stdout.is_empty(), "{case}: {checked:?}");
        }
    }
}

#[test]
fn a_missing_install_is_one_line_when_the_project_path_has_a_line_break() {
    let fx = Fixture::new();
    atelier()
        .args(["code-style", "check", "--plugin-root", &fx.plugin_root()])
        .args(["--project-dir", &fx.at("a\nfake=OK")])
        .assert()
        .code(2)
        .stdout(format!(
            "code-style=NOT_INSTALLED ({})\n",
            fx.at(r"a\u{a}fake=OK/.claude/rules/atelier/code-style")
        ));
}

/// The status a script reads for `name`, up to a space or the end of the line.
fn status_of(stdout: &[u8], name: &str) -> String {
    let statuses: Vec<&str> = std::str::from_utf8(stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(found, _)| *found == name)
        .map(|(_, rest)| rest.split(' ').next().unwrap())
        .collect();
    assert_eq!(statuses.len(), 1, "{name}: {statuses:?}");
    statuses[0].to_string()
}

/// Changes a file so that one rule gets `status`.
fn bring_about(fx: &Fixture, status: &str) {
    match status {
        "OK" => {}
        "EXCLUDED" => std::fs::remove_file(fx.copy("rust", "rust-naming.md")).unwrap(),
        "DRIFTED" => write(&fx.copy("go", "go-naming.md"), "changed\n"),
        "NEW" => write(&fx.source("base", "testing.md"), "# testing\n"),
        "ORPHANED" => std::fs::remove_file(fx.source("go", "go-errors.md")).unwrap(),
        _ => panic!("no way to bring about {status}"),
    }
}

#[test]
fn check_prints_the_status_of_each_rule_and_exits_one_when_update_has_work() {
    let cases = [
        ("OK", "code-style/base/comments.md", 0),
        ("EXCLUDED", "code-style/rust/rust-naming.md", 0),
        ("DRIFTED", "code-style/go/go-naming.md", 1),
        ("NEW", "code-style/base/testing.md", 1),
        ("ORPHANED", "code-style/go/go-errors.md", 1),
    ];
    let installed = || {
        let fx = Fixture::new();
        fx.cmd("install", &["go", "rust"]).assert().success();
        fx
    };

    let all = installed();
    for (status, name, code) in cases {
        let fx = installed();
        bring_about(&fx, status);
        let checked = fx.cmd("check", &[]).assert().code(code);
        assert_eq!(status_of(&checked.get_output().stdout, name), status);
        bring_about(&all, status);
    }

    let checked = all.cmd("check", &[]).assert().code(1);
    for (status, name, _) in cases {
        assert_eq!(status_of(&checked.get_output().stdout, name), status);
    }
}

#[test]
fn check_keeps_each_rule_on_one_line_when_a_file_name_has_a_line_break() {
    let fx = Fixture::new();
    fx.cmd("install", &["rust"]).assert().success();
    let file = "x\nfake=OK (\u{1b}[2K.md";
    write(&fx.copy("base", file), "# mine\n");

    let shown = r"x\u{a}fake=OK (\u{1b}[2K.md";
    fx.cmd("check", &[]).assert().code(1).stdout(format!(
        "code-style/base/comments.md=OK\n\
         code-style/base/{shown}=ORPHANED ({})\n\
         code-style/rust/rust-naming.md=OK\n\
         → 3 checked, 0 drifted, 0 new, 1 orphaned, 0 excluded\n",
        fx.copy("base", shown)
    ));
}

#[test]
fn record_fields_this_version_does_not_know_survive_every_rewrite() {
    let fx = Fixture::new();
    let run = |sub: &str, args: &[&str]| {
        fx.cmd(sub, &[])
            .args(args)
            .env("HOME", fx.at("home"))
            .assert()
            .success();
    };
    run("install", &["--lang", "go"]);
    let path = fx.at("project/.claude/rules/atelier/code-style/installed.json");
    let written = std::fs::read_to_string(&path).unwrap();
    let unknown = ",\n  \"pinned\": {\n    \"z\": 1.50,\n    \"a\": 18446744073709551616\n  }\n}\n";
    let body = written.strip_suffix("\n}\n").unwrap();
    write(&path, &format!("{body}{unknown}"));
    let rewrite = |sub: &str, args: &[&str]| {
        let before = std::fs::read_to_string(&path).unwrap();
        run(sub, args);
        let after = std::fs::read_to_string(&path).unwrap();
        assert_ne!(after, before, "{sub} did not rewrite the record");
        assert!(after.ends_with(unknown), "{sub}: {after}");
    };

    rewrite("install", &["--lang", "rust"]);
    write(&fx.source("base", "testing.md"), "# testing\n");
    rewrite("update", &[]);
    rewrite("uninstall", &["--lang", "rust"]);
}

fn project_files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(project_files(&path));
        } else {
            let content = std::fs::read(&path).unwrap();
            files.insert(path, content);
        }
    }
    files
}

fn installed_with_a_drifted_rule() -> Fixture {
    let fx = Fixture::new();
    fx.cmd("install", &["go", "rust"])
        .args(["--app", "cli"])
        .env("HOME", fx.at("home"))
        .assert()
        .success();
    write(&fx.copy("go", "go-naming.md"), "changed\n");
    fx
}

fn problem_unless_refused(fx: &Fixture, sub: &str, args: &[&str]) -> Option<String> {
    let project = fx.project_dir();
    let before = project_files(Path::new(&project));
    let output = fx
        .cmd(sub, &[])
        .args(args)
        .env("HOME", fx.at("home"))
        .output()
        .unwrap();
    let is_kept = project_files(Path::new(&project)) == before;
    let is_refused = output.status.code() == Some(2) && output.stdout.is_empty();
    (!is_refused || !is_kept).then(|| {
        format!(
            "{sub} {args:?}: exit {:?}, project kept: {is_kept}",
            output.status.code()
        )
    })
}

#[test]
fn a_record_with_a_wrong_name_is_refused_and_kept() {
    let record = "project/.claude/rules/atelier/code-style/installed.json";
    let names = ["", ".", "..", "a/b", "/a", "a/", "a\0b", "z/.."];
    let rules = ["", "a", "a/", "/a", "a/b/c", "a/..", "./a", "a/b\0", "z/.."];
    let cases = names
        .iter()
        .flat_map(|name| [("langs", name), ("apps", name)])
        .chain(rules.iter().map(|rule| ("rules", rule)));

    let mut wrong = Vec::new();
    for (field, name) in cases {
        for (sub, args) in [
            ("check", &[][..]),
            ("restore", &["--rule", "go/go-naming.md"]),
            ("update", &[]),
            ("install", &["--lang", "go"]),
            ("uninstall", &["--lang", "go"]),
        ] {
            let fx = installed_with_a_drifted_rule();
            let path = fx.at(record);
            let written = std::fs::read_to_string(&path).unwrap();
            let mut json: serde_json::Value = serde_json::from_str(&written).unwrap();
            json[field].as_array_mut().unwrap().push((*name).into());
            write(&path, &json.to_string());

            if let Some(problem) = problem_unless_refused(&fx, sub, args) {
                wrong.push(format!("{field} {name:?}, {problem}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_wrong_name_in_the_arguments_is_refused() {
    let fx = installed_with_a_drifted_rule();
    let mut wrong = Vec::new();
    for name in ["", ".", "..", "a/b", "/a", "go/"] {
        for (sub, args) in [
            ("install", ["--lang", "go", "--lang", name]),
            ("install", ["--lang", "go", "--app", name]),
            ("update", ["--lang", "go", "--lang", name]),
            ("update", ["--lang", "go", "--app", name]),
            ("check", ["--lang", "go", "--lang", name]),
            ("check", ["--lang", "go", "--app", name]),
            ("uninstall", ["--lang", "go", "--lang", name]),
            ("uninstall", ["--lang", "go", "--app", name]),
        ] {
            wrong.extend(problem_unless_refused(&fx, sub, &args));
        }
    }
    for rule in ["", "a.md", "/a.md", "./a.md", "../a.md", "go/a/b.md", "go/"] {
        wrong.extend(problem_unless_refused(&fx, "restore", &["--rule", rule]));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_recorded_language_the_plugin_does_not_have_is_orphaned_then_removed() {
    let fx = Fixture::new();
    fx.cmd("install", &["go"]).assert().success();
    let record = fx.at("project/.claude/rules/atelier/code-style/installed.json");
    write(
        &record,
        r#"{"langs": ["common", "go"], "apps": [], "rules": ["common/old.md"]}"#,
    );
    write(&fx.copy("common", "old.md"), "# old\n");

    fx.cmd("check", &[])
        .assert()
        .code(1)
        .stdout(predicate::str::contains(
            "code-style/common/old.md=ORPHANED",
        ));
    fx.cmd("update", &[])
        .assert()
        .success()
        .stdout(predicate::str::contains("1 removed"));
    assert!(!Path::new(&fx.copy("common", "old.md")).exists());
    fx.cmd("check", &[]).assert().success();
    assert!(!std::fs::read_to_string(&record).unwrap().contains("common"));
}

#[test]
fn a_record_with_a_key_twice_is_refused_and_kept() {
    let fx = Fixture::new();
    fx.cmd("install", &["go", "rust"]).assert().success();
    let path = fx.at("project/.claude/rules/atelier/code-style/installed.json");
    let written = std::fs::read_to_string(&path).unwrap();
    let copy = fx.copy("go", "go-naming.md");
    std::fs::write(&copy, "changed\n").unwrap();
    for repeated in [r#""x": 1, "x": 2,"#, r#""x": {"y": [{"z": 1, "z": 2}]},"#] {
        let record = written.replacen('{', &format!("{{{repeated}"), 1);
        write(&path, &record);
        for (sub, args) in [
            ("check", &[][..]),
            ("restore", &["--rule", "go/go-naming.md"]),
            ("update", &[]),
            ("install", &["--lang", "go"]),
            ("uninstall", &["--lang", "rust"]),
        ] {
            fx.cmd(sub, &[])
                .args(args)
                .assert()
                .code(2)
                .stdout(predicate::str::is_empty())
                .stderr(predicate::str::contains("installed.json"));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), record, "{sub}");
            assert_eq!(
                std::fs::read_to_string(&copy).unwrap(),
                "changed\n",
                "{sub}"
            );
        }
    }
}

const INSTALL_DIR: &str = "project/.claude/rules/atelier/code-style";

/// Every path under `dir` with when it was written and the content or the
/// target it has.
fn tree(dir: &Path) -> Vec<(std::path::PathBuf, std::time::SystemTime, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let meta = std::fs::symlink_metadata(&path).unwrap();
        let kind = meta.file_type();
        let content = if kind.is_symlink() {
            let target = std::fs::read_link(&path).unwrap();
            target.to_str().unwrap().as_bytes().to_vec()
        } else if kind.is_dir() {
            found.extend(tree(&path));
            Vec::new()
        } else if kind.is_file() {
            std::fs::read(&path).unwrap()
        } else {
            b"neither a file nor a folder".to_vec()
        };
        found.push((path, meta.modified().unwrap(), content));
    }
    found.sort();
    found
}

/// A project with `go` installed, `comments.md` left out, and no record.
fn without_a_record() -> Fixture {
    let fx = Fixture::new();
    fx.cmd("install", &["go"]).assert().success();
    std::fs::remove_file(fx.copy("base", "comments.md")).unwrap();
    std::fs::remove_file(fx.at(&format!("{INSTALL_DIR}/installed.json"))).unwrap();
    fx
}

fn link(target: &str, path: &str) {
    std::fs::create_dir_all(Path::new(path).parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(target, path).unwrap();
}

type Call = (&'static str, &'static [&'static str]);

/// Calls that all need the record.
const CALLS: &[Call] = &[
    ("check", &[]),
    ("check", &["--lang", "go"]),
    ("install", &["--lang", "rust"]),
    ("update", &[]),
    ("restore", &["--rule", "base/comments.md"]),
    ("uninstall", &["--lang", "go"]),
];

/// Runs `calls`, and names those that did not stop with 2, said that nothing
/// is installed, gave no `reason`, or changed a file in or around the project.
fn commands_that_went_on(
    fx: &Fixture,
    calls: &[Call],
    reason: &str,
    around: impl Fn(&mut dyn FnMut()),
) -> Vec<String> {
    let mut wrong = Vec::new();
    for (sub, args) in calls {
        let before = tree(fx.tmp.path());
        let mut output = None;
        around(&mut || output = Some(fx.cmd(sub, &[]).args(*args).output().unwrap()));
        let output = output.unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        let has_stopped = output.status.code() == Some(2)
            && output.stdout.is_empty()
            && stderr.starts_with("Error: ")
            && stderr.contains(reason)
            && !stderr.contains("not installed")
            && !stderr.contains("no code-style language installed");
        if !has_stopped || tree(fx.tmp.path()) != before {
            wrong.push(format!("{sub} {args:?}: {:?} {stderr}", output.status));
        }
    }
    wrong
}

#[test]
fn a_record_that_is_there_but_not_a_readable_file_stops_every_command() {
    let record = format!("{INSTALL_DIR}/installed.json");
    let mut wrong = Vec::new();
    for (state, copies, reason) in [
        (
            "link to a missing folder",
            "no copies",
            "broken symbolic link",
        ),
        (
            "link to a missing folder",
            "every copy",
            "broken symbolic link",
        ),
        (
            "link to a missing folder",
            "a rule left out",
            "broken symbolic link",
        ),
        (
            "link to a missing file",
            "a rule left out",
            "broken symbolic link",
        ),
        (
            "link to a missing file outside",
            "a rule left out",
            "broken symbolic link",
        ),
        ("link to itself", "a rule left out", "installed.json: "),
        ("folder", "no copies", "not a regular file"),
        ("folder", "a rule left out", "not a regular file"),
        ("device", "a rule left out", "not a regular file"),
    ] {
        let fx = match copies {
            "no copies" => Fixture::new(),
            "every copy" => {
                let fx = without_a_record();
                write(&fx.copy("base", "comments.md"), "# base/comments.md\n");
                fx
            }
            _ => without_a_record(),
        };
        let path = fx.at(&record);
        match state {
            "link to a missing folder" => link("gone/record", &path),
            "link to a missing file" => link("gone", &path),
            "link to a missing file outside" => {
                write(&fx.at("outside/other.json"), "{}");
                link(&fx.at("outside/installed.json"), &path);
            }
            "link to itself" => link("installed.json", &path),
            "folder" => std::fs::create_dir_all(&path).unwrap(),
            "device" => link("/dev/null", &path),
            _ => panic!("no way to make {state}"),
        }
        for call in commands_that_went_on(&fx, CALLS, reason, |run| run()) {
            wrong.push(format!("{state}, {copies}: {call}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn an_install_folder_that_cannot_be_looked_into_stops_every_command() {
    let mut wrong = Vec::new();
    for (path, is_link, reason) in [
        (INSTALL_DIR, false, "is not a folder"),
        ("project/.claude", false, "is not a folder"),
        (INSTALL_DIR, true, "broken symbolic link"),
        ("project/.claude", true, "broken symbolic link"),
    ] {
        let fx = Fixture::new();
        if is_link {
            link("gone", &fx.at(path));
        } else {
            write(&fx.at(path), "");
        }
        for call in commands_that_went_on(&fx, CALLS, reason, |run| run()) {
            wrong.push(format!("{path} (link: {is_link}): {call}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_folder_without_permission_stops_every_command() {
    use std::os::unix::fs::PermissionsExt as _;
    let set_mode = |path: &str, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap()
    };
    let mut wrong = Vec::new();
    for (folder, mode) in [
        (INSTALL_DIR, 0o600),
        (INSTALL_DIR, 0o000),
        ("project/.claude/rules", 0o000),
    ] {
        let fx = Fixture::new();
        fx.cmd("install", &["go"]).assert().success();
        std::fs::remove_file(fx.copy("base", "comments.md")).unwrap();
        let folder = fx.at(folder);
        let record = fx.at(&format!("{INSTALL_DIR}/installed.json"));
        set_mode(&folder, mode);
        let is_root = std::fs::symlink_metadata(&record).is_ok();
        set_mode(&folder, 0o755);
        if is_root {
            eprintln!("skipped: permissions do not stop root");
            return;
        }
        let without_permission = |run: &mut dyn FnMut()| {
            set_mode(&folder, mode);
            run();
            set_mode(&folder, 0o755);
        };
        for call in commands_that_went_on(&fx, CALLS, "no permission to read", without_permission) {
            wrong.push(format!("{folder} {mode:o}: {call}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_record_behind_a_link_is_read_and_written() {
    let fx = Fixture::new();
    fx.cmd("install", &["go"]).assert().success();
    std::fs::remove_file(fx.copy("base", "comments.md")).unwrap();
    let record = fx.at(&format!("{INSTALL_DIR}/installed.json"));
    let shared = fx.at("shared.json");
    std::fs::rename(&record, &shared).unwrap();
    link(&shared, &record);

    fx.cmd("check", &[])
        .assert()
        .success()
        .stdout(predicate::str::contains("base/comments.md=EXCLUDED"));
    fx.cmd("install", &["rust"]).assert().success();
    assert!(std::fs::read_to_string(&shared).unwrap().contains("rust"));
    assert_eq!(std::fs::read_link(&record).unwrap(), Path::new(&shared));
}

#[test]
fn an_install_without_a_record_is_still_read_from_its_folders() {
    let fx = without_a_record();
    fx.cmd("check", &[])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("code-style/go/go-naming.md=OK"))
        .stdout(predicate::str::contains("code-style/base/comments.md=NEW"));
    fx.cmd("uninstall", &["go"]).assert().success();
    assert!(!Path::new(&fx.copy("go", "go-naming.md")).exists());
    let checked = fx.cmd("check", &[]).output().unwrap();
    assert!(status_line_says_not_installed(&checked), "{checked:?}");
}

const LOSS: &str = "Without the old record, rules you left out on purpose come back.";

/// `go` and `apps` installed with `comments.md` left out, and `moved` put
/// aside as `kept`.
fn with_a_part_put_aside(moved: &str, apps: &[&str]) -> Fixture {
    let fx = Fixture::new();
    fx.cmd("install", &["go"]).args(apps).assert().success();
    std::fs::remove_file(fx.copy("base", "comments.md")).unwrap();
    std::fs::rename(fx.at(moved), fx.at("kept")).unwrap();
    fx
}

fn assert_stops_with(fx: &Fixture, message: &str) {
    fx.cmd("check", &[])
        .assert()
        .code(2)
        .stdout(predicate::str::is_empty())
        .stderr(format!(
            "Error: cannot read the install record: {message} {LOSS}\n"
        ));
}

fn assert_works_and_leaves_the_rule_out(fx: &Fixture) {
    let is_left_out = || {
        fx.cmd("check", &[])
            .assert()
            .success()
            .stdout(predicate::str::contains("base/comments.md=EXCLUDED"));
    };
    is_left_out();
    fx.cmd("update", &[]).assert().success();
    fx.cmd("install", &["go"]).assert().success();
    is_left_out();
}

/// What `check` answers once the obstacle is gone but the record is too.
enum Without {
    Record,
    Install,
}

struct Advice {
    /// What is put aside before the obstacle takes its place.
    moved: String,
    block: fn(&Fixture),
    message: fn(&Fixture) -> String,
    put_back: fn(&Fixture),
    clear: fn(&Fixture),
    left: Without,
}

fn record_of(fx: &Fixture) -> String {
    fx.at(&format!("{INSTALL_DIR}/installed.json"))
}

fn put_kept_at(fx: &Fixture, path: &str) {
    std::fs::create_dir_all(Path::new(path).parent().unwrap()).unwrap();
    std::fs::rename(fx.at("kept"), path).unwrap();
}

fn move_away(fx: &Fixture, path: &str) {
    std::fs::rename(path, fx.at("away")).unwrap();
}

#[test]
fn doing_what_the_error_says_makes_the_commands_work_again() {
    let record = format!("{INSTALL_DIR}/installed.json");
    let cases = [
        Advice {
            moved: record.clone(),
            block: |fx| link(&fx.at("shared/gone/record.json"), &record_of(fx)),
            message: |fx| {
                format!(
                    "{} is a broken symbolic link to {}, and the folder {} is missing. Put the folder back with the record in it or fix the link, then re-run. Or remove the link and run install.",
                    record_of(fx),
                    fx.at("shared/gone/record.json"),
                    fx.at("shared")
                )
            },
            put_back: |fx| put_kept_at(fx, &fx.at("shared/gone/record.json")),
            clear: |fx| std::fs::remove_file(record_of(fx)).unwrap(),
            left: Without::Record,
        },
        Advice {
            moved: record.clone(),
            block: |fx| link("gone.json", &record_of(fx)),
            message: |fx| {
                format!(
                    "{} is a broken symbolic link to gone.json, and the file {} is missing. Put the record back there or fix the link, then re-run. Or remove the link and run install.",
                    record_of(fx),
                    fx.at(&format!("{INSTALL_DIR}/gone.json"))
                )
            },
            put_back: |fx| {
                std::fs::remove_file(record_of(fx)).unwrap();
                link(&fx.at("kept"), &record_of(fx));
            },
            clear: |fx| std::fs::remove_file(record_of(fx)).unwrap(),
            left: Without::Record,
        },
        Advice {
            moved: record.clone(),
            block: |fx| {
                link(&fx.at("folder/record.json"), &record_of(fx));
                link("gone", &fx.at("folder"));
            },
            message: |fx| {
                format!(
                    "{} is a broken symbolic link to {}, and the folder {} is missing. Put the folder back with the record in it or fix the link, then re-run. Or remove the link and run install.",
                    record_of(fx),
                    fx.at("folder/record.json"),
                    fx.at("gone")
                )
            },
            put_back: |fx| put_kept_at(fx, &fx.at("gone/record.json")),
            clear: |fx| std::fs::remove_file(record_of(fx)).unwrap(),
            left: Without::Record,
        },
        Advice {
            moved: record.clone(),
            block: |fx| std::fs::create_dir(record_of(fx)).unwrap(),
            message: |fx| {
                format!(
                    "{} is not a regular file. Move it away and put the record back, then re-run. Or move it away and run install.",
                    record_of(fx)
                )
            },
            put_back: |fx| {
                move_away(fx, &record_of(fx));
                put_kept_at(fx, &record_of(fx));
            },
            clear: |fx| move_away(fx, &record_of(fx)),
            left: Without::Record,
        },
        Advice {
            moved: "project/.claude".to_string(),
            block: |fx| link("gone", &fx.at("project/.claude")),
            message: |fx| {
                format!(
                    "{} is a broken symbolic link to gone, and the folder {} is missing. Put the folder back with the record in it or fix the link, then re-run. Or remove the link and run install.",
                    fx.at("project/.claude"),
                    fx.at("project/gone")
                )
            },
            put_back: |fx| put_kept_at(fx, &fx.at("project/gone")),
            clear: |fx| std::fs::remove_file(fx.at("project/.claude")).unwrap(),
            left: Without::Install,
        },
        Advice {
            moved: "project/.claude/rules".to_string(),
            block: |fx| write(&fx.at("project/.claude/rules"), ""),
            message: |fx| {
                format!(
                    "{} is not a folder. Move it away and put the folder back with the record in it, then re-run. Or move it away and run install.",
                    fx.at("project/.claude/rules")
                )
            },
            put_back: |fx| {
                move_away(fx, &fx.at("project/.claude/rules"));
                put_kept_at(fx, &fx.at("project/.claude/rules"));
            },
            clear: |fx| move_away(fx, &fx.at("project/.claude/rules")),
            left: Without::Install,
        },
    ];
    for (case, apps) in cases
        .iter()
        .flat_map(|case| [(case, &[][..]), (case, &["--app", "cli"])])
    {
        let fx = with_a_part_put_aside(&case.moved, apps);
        (case.block)(&fx);
        assert_stops_with(&fx, &(case.message)(&fx));
        (case.put_back)(&fx);
        assert_works_and_leaves_the_rule_out(&fx);

        let fx = with_a_part_put_aside(&case.moved, apps);
        (case.block)(&fx);
        (case.clear)(&fx);
        let (code, answer) = match case.left {
            Without::Record => (1, "base/comments.md=NEW"),
            Without::Install => (2, "code-style=NOT_INSTALLED"),
        };
        fx.cmd("check", &[])
            .assert()
            .code(code)
            .stdout(predicate::str::contains(answer))
            .stdout(predicate::str::contains("ORPHANED").not());
        fx.cmd("install", &["go"]).args(apps).assert().success();
        let checked = fx
            .cmd("check", &[])
            .assert()
            .success()
            .stdout(predicate::str::contains("base/comments.md=OK"));
        if !apps.is_empty() {
            checked.stdout(predicate::str::contains("cli/cli-output.md=OK"));
        }
    }
}

#[test]
fn giving_the_permission_the_error_asks_for_makes_the_commands_work_again() {
    use std::os::unix::fs::PermissionsExt as _;
    let set_mode = |path: &str, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap()
    };
    for (denied, mode, is_linked) in [
        (format!("{INSTALL_DIR}/installed.json"), 0o600, false),
        (INSTALL_DIR.to_string(), 0o700, false),
        ("project/.claude/rules".to_string(), 0o700, false),
        ("outside".to_string(), 0o700, true),
    ] {
        let fx = with_a_part_put_aside(&format!("{INSTALL_DIR}/installed.json"), &[]);
        if is_linked {
            put_kept_at(&fx, &fx.at("outside/record.json"));
            link(&fx.at("outside/record.json"), &record_of(&fx));
        } else {
            put_kept_at(&fx, &record_of(&fx));
        }
        let denied = fx.at(&denied);
        set_mode(&denied, 0o000);
        let is_root = std::fs::read(record_of(&fx)).is_ok();
        let checked = fx.cmd("check", &[]).output().unwrap();
        set_mode(&denied, mode);
        if is_root {
            eprintln!("skipped: permissions do not stop root");
            return;
        }
        assert_eq!(checked.status.code(), Some(2), "{denied}");
        assert!(checked.stdout.is_empty(), "{denied}");
        assert_eq!(
            String::from_utf8(checked.stderr).unwrap(),
            format!(
                "Error: cannot read the install record: no permission to read {denied}. Give your user permission to read and write it, and to open it if it is a folder, then re-run. {LOSS}\n"
            )
        );
        assert_works_and_leaves_the_rule_out(&fx);
    }
}

#[test]
fn an_unreadable_record_is_one_line_when_its_paths_have_line_breaks() {
    let fx = Fixture::new();
    let root = "a\nfake=OK/.claude/rules/atelier/code-style";
    link("b\n\u{1b}[2K", &fx.at(&format!("{root}/installed.json")));
    let shown = fx.at(r"a\u{a}fake=OK/.claude/rules/atelier/code-style");
    atelier()
        .args(["code-style", "check", "--plugin-root", &fx.plugin_root()])
        .args(["--project-dir", &fx.at("a\nfake=OK")])
        .assert()
        .code(2)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::starts_with(format!(
            "Error: cannot read the install record: {shown}/installed.json is a broken symbolic link to b\\u{{a}}\\u{{1b}}[2K, and the file {shown}/b\\u{{a}}\\u{{1b}}[2K is missing."
        )))
        .stderr(predicate::function(|text: &str| text.lines().count() == 1));
}

#[test]
fn a_first_install_works_whatever_empty_folders_are_there() {
    for (made, linked) in [
        (None, None),
        (Some("project/.claude"), None),
        (Some("project/.claude/rules"), None),
        (Some("project/.claude/rules/atelier"), None),
        (Some(INSTALL_DIR), None),
        (None, Some("project/.claude")),
        (None, Some("project/.claude/rules")),
        (None, Some(INSTALL_DIR)),
    ] {
        let fx = Fixture::new();
        if let Some(folder) = made {
            std::fs::create_dir_all(fx.at(folder)).unwrap();
        }
        if let Some(folder) = linked {
            std::fs::create_dir(fx.at("shared")).unwrap();
            link(&fx.at("shared"), &fx.at(folder));
        }
        let case = format!("made: {made:?}, linked: {linked:?}");
        let run = |sub: &str, langs: &[&str]| fx.cmd(sub, langs).output().unwrap();

        let checked = run("check", &[]);
        assert!(
            status_line_says_not_installed(&checked),
            "{case}: {checked:?}"
        );
        let installed = run("install", &["go"]);
        assert_eq!(installed.status.code(), Some(0), "{case}: {installed:?}");
        assert!(Path::new(&record_of(&fx)).is_file(), "{case}");
        assert_eq!(run("check", &[]).status.code(), Some(0), "{case}");
        if let Some(folder) = linked {
            assert_eq!(
                std::fs::read_link(fx.at(folder)).unwrap(),
                Path::new(&fx.at("shared")),
                "{case}"
            );
        }
    }
}

/// `go`, `rust` and `cli` installed, `comments.md` left out, and a folder
/// outside the project.
fn with_two_languages() -> Fixture {
    let fx = Fixture::new();
    write(&fx.source("base", "testing.md"), "# base/testing.md\n");
    fx.cmd("install", &["go", "rust"])
        .args(["--app", "cli"])
        .assert()
        .success();
    std::fs::remove_file(fx.copy("base", "comments.md")).unwrap();
    write(&fx.at("outside/other.md"), "other\n");
    fx
}

fn pipe(path: &str) {
    let made = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .unwrap();
    assert!(made.success());
}

fn swap_for_link(fx: &Fixture, path: &str, target: &str) {
    std::fs::rename(path, fx.at("kept")).unwrap();
    link(target, path);
}

/// Calls that all need `go-errors.md`.
const GO_CALLS: &[Call] = &[
    ("check", &[]),
    ("check", &["--lang", "go"]),
    ("update", &[]),
    ("install", &["--lang", "go"]),
    ("restore", &["--rule", "go/go-errors.md"]),
    (
        "restore",
        &["--rule", "base/comments.md", "--rule", "go/go-errors.md"],
    ),
    ("uninstall", &["--lang", "go"]),
    ("uninstall", &["--lang", "go", "--lang", "rust"]),
];

type Change = fn(&Fixture);

/// Each way a rule of `go` is there but cannot be read.
const BROKEN: &[(&str, &str, Change)] = &[
    ("a file missing outside", "broken symbolic link", |fx| {
        swap_for_link(fx, &fx.copy("go", "go-errors.md"), &fx.at("outside/x.md"))
    }),
    ("a folder missing outside", "broken symbolic link", |fx| {
        swap_for_link(
            fx,
            &fx.copy("go", "go-errors.md"),
            &fx.at("outside/no/x.md"),
        )
    }),
    ("a file missing beside", "broken symbolic link", |fx| {
        swap_for_link(fx, &fx.copy("go", "go-errors.md"), "gone.md")
    }),
    (
        "the folder is a broken link",
        "broken symbolic link",
        |fx| {
            swap_for_link(
                fx,
                &fx.at(&format!("{INSTALL_DIR}/go")),
                &fx.at("outside/go"),
            )
        },
    ),
    ("the folder is a file", "is not a folder", |fx| {
        let folder = fx.at(&format!("{INSTALL_DIR}/go"));
        std::fs::rename(&folder, fx.at("kept")).unwrap();
        write(&folder, "");
    }),
    ("the folder is a link to a file", "is not a folder", |fx| {
        swap_for_link(
            fx,
            &fx.at(&format!("{INSTALL_DIR}/go")),
            &fx.at("outside/other.md"),
        )
    }),
    (
        "the folder is a link to itself",
        "following it fails",
        |fx| swap_for_link(fx, &go_folder(fx), "go"),
    ),
    ("a folder", "is a folder, not a file", |fx| {
        let copy = fx.copy("go", "go-errors.md");
        std::fs::rename(&copy, fx.at("kept")).unwrap();
        write(&format!("{copy}/inside.md"), "mine\n");
    }),
    ("a link to a folder", "is a folder, not a file", |fx| {
        swap_for_link(fx, &fx.copy("go", "go-errors.md"), &fx.at("outside"))
    }),
    ("a link to itself", "following it fails", |fx| {
        swap_for_link(fx, &fx.copy("go", "go-errors.md"), "go-errors.md")
    }),
    ("a link to a device", "is not a regular file", |fx| {
        swap_for_link(fx, &fx.copy("go", "go-errors.md"), "/dev/null")
    }),
    ("a link through a file", "is not a folder", |fx| {
        swap_for_link(
            fx,
            &fx.copy("go", "go-errors.md"),
            &fx.at("outside/other.md/x.md"),
        )
    }),
    ("a link with a long name", "following it fails", |fx| {
        swap_for_link(fx, &fx.copy("go", "go-errors.md"), &"x".repeat(300))
    }),
    ("a pipe", "is not a regular file", |fx| {
        let copy = fx.copy("go", "go-errors.md");
        std::fs::rename(&copy, fx.at("kept")).unwrap();
        pipe(&copy);
    }),
    ("a link to a pipe", "is not a regular file", |fx| {
        pipe(&fx.at("outside/pipe"));
        swap_for_link(fx, &fx.copy("go", "go-errors.md"), &fx.at("outside/pipe"));
    }),
];

/// Each way permissions hide a rule of `go`: how to set it up, and what is
/// denied with which mode.
const DENIED: &[(Change, &str, u32)] = &[
    (|_| {}, "project/.claude/rules/atelier/code-style/go", 0o400),
    (|_| {}, "project/.claude/rules/atelier/code-style/go", 0o000),
    (|_| {}, "project/.claude/rules/atelier/code-style/go", 0o300),
    (
        |_| {},
        "project/.claude/rules/atelier/code-style/go/go-errors.md",
        0o000,
    ),
    (
        |fx| {
            let copy = fx.copy("go", "go-errors.md");
            put_kept_behind(fx, &copy, &fx.at("private/go-errors.md"));
        },
        "private",
        0o000,
    ),
    (
        |fx| put_kept_behind(fx, &go_folder(fx), &fx.at("private/go")),
        "private",
        0o000,
    ),
];

/// Moves `path` to `target` and leaves a link in its place.
fn put_kept_behind(fx: &Fixture, path: &str, target: &str) {
    swap_for_link(fx, path, target);
    put_kept_at(fx, target);
}

#[test]
fn a_rule_that_cannot_be_read_stops_every_command_that_needs_it() {
    let mut wrong = Vec::new();
    for (state, reason, make) in BROKEN {
        let fx = with_two_languages();
        make(&fx);
        for call in commands_that_went_on(&fx, GO_CALLS, reason, |run| run()) {
            wrong.push(format!("{state}: {call}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn base_and_app_rules_that_cannot_be_read_stop_the_commands_that_need_them() {
    let base = with_two_languages();
    swap_for_link(&base, &base.copy("base", "testing.md"), "gone.md");
    let app = with_two_languages();
    swap_for_link(&app, &app.at(&format!("{INSTALL_DIR}/cli")), "gone");
    let last: Call = ("uninstall", &["--lang", "go", "--lang", "rust"]);

    let base_calls = [
        ("check", &[][..]),
        ("check", &["--lang", "go"]),
        ("update", &[]),
        ("install", &["--lang", "go"]),
        ("restore", &["--rule", "base/testing.md"]),
        last,
    ];
    let app_calls = [
        ("check", &[][..]),
        ("update", &[]),
        ("restore", &["--rule", "cli/cli-output.md"]),
        ("uninstall", &["--app", "cli"]),
        last,
    ];
    let mut wrong = commands_that_went_on(&base, &base_calls, "base/testing.md", |run| run());
    wrong.extend(commands_that_went_on(&app, &app_calls, "of cli", |run| {
        run()
    }));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_broken_link_is_not_written_through_when_the_rule_is_not_on_record() {
    let calls: &[Call] = &[
        ("check", &[]),
        ("check", &["--lang", "go"]),
        ("update", &[]),
        ("install", &["--lang", "go"]),
        ("restore", &["--rule", "go/go-errors.md"]),
        ("uninstall", &["--lang", "go"]),
    ];
    let fx = with_two_languages();
    std::fs::remove_file(record_of(&fx)).unwrap();
    swap_for_link(&fx, &fx.copy("go", "go-errors.md"), &fx.at("outside/x.md"));
    let wrong = commands_that_went_on(&fx, calls, "broken symbolic link", |run| run());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_rule_that_cannot_be_read_leaves_the_other_rules_working() {
    for (state, _, make) in BROKEN {
        for has_record in [true, false] {
            for (sub, args) in [
                ("check", ["--lang", "rust"]),
                ("update", ["--lang", "rust"]),
                ("install", ["--lang", "rust"]),
                ("restore", ["--rule", "rust/rust-naming.md"]),
                ("uninstall", ["--lang", "rust"]),
            ] {
                let fx = with_two_languages();
                write(&fx.copy("base", "comments.md"), "# base/comments.md\n");
                if !has_record {
                    std::fs::remove_file(record_of(&fx)).unwrap();
                }
                make(&fx);
                let output = fx.cmd(sub, &[]).args(args).output().unwrap();
                assert_eq!(
                    output.status.code(),
                    Some(0),
                    "{state}, record: {has_record}, {sub}: {output:?}"
                );
            }
        }
    }
    let fx = with_two_languages();
    swap_for_link(&fx, &fx.copy("go", "go-errors.md"), "gone.md");
    fx.cmd("restore", &[])
        .args(["--rule", "go/go-naming.md"])
        .assert()
        .success();
}

struct RuleAdvice {
    block: Change,
    message: fn(&Fixture) -> String,
    put_back: Change,
    clear: Change,
    restored: &'static [&'static str],
}

fn go_folder(fx: &Fixture) -> String {
    fx.at(&format!("{INSTALL_DIR}/go"))
}

#[test]
fn doing_what_a_rule_error_says_makes_the_commands_work_again() {
    let one = &["go/go-errors.md"][..];
    let both = &["go/go-errors.md", "go/go-naming.md"][..];
    let cases = [
        RuleAdvice {
            block: |fx| {
                swap_for_link(
                    fx,
                    &fx.copy("go", "go-errors.md"),
                    &fx.at("outside/go-errors.md"),
                )
            },
            message: |fx| {
                format!(
                    "the rule go/go-errors.md: {} is a broken symbolic link to {target}, and the file {target} is missing. Put the file back there or fix the link, then re-run. Or remove the link: the rule then counts as left out, and restore --rule go/go-errors.md brings it back.",
                    fx.copy("go", "go-errors.md"),
                    target = fx.at("outside/go-errors.md")
                )
            },
            put_back: |fx| put_kept_at(fx, &fx.at("outside/go-errors.md")),
            clear: |fx| std::fs::remove_file(fx.copy("go", "go-errors.md")).unwrap(),
            restored: one,
        },
        RuleAdvice {
            block: |fx| {
                swap_for_link(
                    fx,
                    &fx.copy("go", "go-errors.md"),
                    &fx.at("outside/no/go-errors.md"),
                )
            },
            message: |fx| {
                format!(
                    "the rule go/go-errors.md: {} is a broken symbolic link to {}, and the folder {} is missing. Put the folder back with what was in it or fix the link, then re-run. Or remove the link: the rule then counts as left out, and restore --rule go/go-errors.md brings it back.",
                    fx.copy("go", "go-errors.md"),
                    fx.at("outside/no/go-errors.md"),
                    fx.at("outside/no")
                )
            },
            put_back: |fx| {
                std::fs::remove_file(fx.copy("go", "go-errors.md")).unwrap();
                let elsewhere = fx.at("elsewhere/go-errors.md");
                put_kept_at(fx, &elsewhere);
                link(&elsewhere, &fx.copy("go", "go-errors.md"));
            },
            clear: |fx| std::fs::remove_file(fx.copy("go", "go-errors.md")).unwrap(),
            restored: one,
        },
        RuleAdvice {
            block: |fx| swap_for_link(fx, &go_folder(fx), &fx.at("outside/go")),
            message: |fx| {
                format!(
                    "the rules of go: {} is a broken symbolic link to {target}, and the folder {target} is missing. Put the folder back with what was in it or fix the link, then re-run. Or remove the link: the rules of go on record then count as left out, and restore --rule brings each back.",
                    go_folder(fx),
                    target = fx.at("outside/go")
                )
            },
            put_back: |fx| put_kept_at(fx, &fx.at("outside/go")),
            clear: |fx| std::fs::remove_file(go_folder(fx)).unwrap(),
            restored: both,
        },
        RuleAdvice {
            block: |fx| {
                std::fs::rename(go_folder(fx), fx.at("kept")).unwrap();
                write(&go_folder(fx), "");
            },
            message: |fx| {
                format!(
                    "the rules of go: {} is not a folder. Move it away and put the folder back with what was in it, then re-run. Or only move it away: the rules of go on record then count as left out, and restore --rule brings each back.",
                    go_folder(fx)
                )
            },
            put_back: |fx| {
                move_away(fx, &go_folder(fx));
                put_kept_at(fx, &go_folder(fx));
            },
            clear: |fx| move_away(fx, &go_folder(fx)),
            restored: both,
        },
    ];
    for case in cases {
        let blocked = || {
            let fx = with_two_languages();
            (case.block)(&fx);
            fx.cmd("check", &[])
                .assert()
                .code(2)
                .stdout(predicate::str::is_empty())
                .stderr(format!("Error: cannot read {}\n", (case.message)(&fx)));
            fx
        };
        let status = |fx: &Fixture, rule: &str| {
            let checked = fx.cmd("check", &[]).assert().success();
            status_of(&checked.get_output().stdout, &format!("code-style/{rule}"))
        };

        let fx = blocked();
        (case.put_back)(&fx);
        assert_works_and_leaves_the_rule_out(&fx);
        assert_eq!(status(&fx, "go/go-errors.md"), "OK");
        assert_eq!(status(&fx, "go/go-naming.md"), "OK");

        let fx = blocked();
        (case.clear)(&fx);
        assert_works_and_leaves_the_rule_out(&fx);
        for rule in case.restored {
            assert_eq!(status(&fx, rule), "EXCLUDED");
            fx.cmd("restore", &[])
                .args(["--rule", rule])
                .assert()
                .success();
            assert_eq!(status(&fx, rule), "OK");
        }
        assert_eq!(status(&fx, "base/comments.md"), "EXCLUDED");
        assert_eq!(
            tree(&fx.tmp.path().join("outside")).len(),
            1,
            "wrote outside the project"
        );
    }
}

#[test]
fn a_rule_error_does_not_promise_what_removing_the_link_cannot_do() {
    let fx = with_two_languages();
    std::fs::remove_file(record_of(&fx)).unwrap();
    swap_for_link(&fx, &fx.copy("go", "go-errors.md"), "gone\n.md");
    fx.cmd("check", &["go"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains(r"link to gone\u{a}.md, and"))
        .stderr(predicate::str::ends_with(
            " Or remove the link: the rule then counts as new, and install brings it in.\n",
        ));
    std::fs::remove_file(fx.copy("go", "go-errors.md")).unwrap();
    fx.cmd("check", &["go"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("go/go-errors.md=NEW"));
    fx.cmd("install", &["go"]).assert().success();
    fx.cmd("check", &["go"]).assert().success();

    let fx = Fixture::new();
    link("gone", &go_folder(&fx));
    fx.cmd("check", &["go"])
        .assert()
        .code(2)
        .stderr(predicate::str::ends_with(
            " Or remove the link: the rules of go then count as new, and install brings them in.\n",
        ));
    std::fs::remove_file(go_folder(&fx)).unwrap();
    fx.cmd("install", &["go"]).assert().success();

    let fx = with_two_languages();
    std::fs::remove_file(fx.source("go", "go-errors.md")).unwrap();
    swap_for_link(&fx, &fx.copy("go", "go-errors.md"), "gone.md");
    fx.cmd("check", &[])
        .assert()
        .code(2)
        .stderr(predicate::str::ends_with(" Or remove the link.\n"));
    std::fs::remove_file(fx.copy("go", "go-errors.md")).unwrap();
    fx.cmd("check", &[]).assert().success();
}

#[test]
fn links_and_folders_that_hold_no_broken_rule_are_judged_as_before() {
    let fx = with_two_languages();
    link("gone", &fx.copy("go", "notes.txt"));
    assert_works_and_leaves_the_rule_out(&fx);
    for file in ["go-errors.md", "go-naming.md"] {
        std::fs::remove_file(fx.copy("go", file)).unwrap();
    }
    let checked = fx.cmd("check", &[]).assert().success();
    for file in ["go-errors.md", "go-naming.md"] {
        let name = format!("code-style/go/{file}");
        assert_eq!(status_of(&checked.get_output().stdout, &name), "EXCLUDED");
    }
}

#[test]
fn a_rule_behind_a_link_is_updated_there_and_uninstalled_here() {
    let fx = with_two_languages();
    let outside = fx.at("outside/go-errors.md");
    let copy = fx.copy("go", "go-errors.md");
    swap_for_link(&fx, &copy, &outside);
    write(&outside, "old\n");

    fx.cmd("update", &[]).assert().success();
    let updated = "# go/go-errors.md\n";
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), updated);
    assert_eq!(std::fs::read_link(&copy).unwrap(), Path::new(&outside));

    fx.cmd("uninstall", &["go"]).assert().success();
    assert!(std::fs::symlink_metadata(&copy).is_err());
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), updated);
}

/// Takes the permission to write away until it is dropped.
struct ReadOnly {
    path: String,
    usual: std::fs::Permissions,
}

impl ReadOnly {
    fn new(path: String) -> Self {
        let usual = std::fs::metadata(&path).unwrap().permissions();
        let mut without = usual.clone();
        without.set_readonly(true);
        std::fs::set_permissions(&path, without).unwrap();
        ReadOnly { path, usual }
    }

    fn stops_nobody(&self) -> bool {
        let path = Path::new(&self.path);
        let is_writable = if path.is_dir() {
            std::fs::write(path.join("probe"), "").is_ok()
        } else {
            std::fs::OpenOptions::new().append(true).open(path).is_ok()
        };
        if is_writable {
            eprintln!("skipped: permissions do not stop root");
        }
        is_writable
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.path, self.usual.clone());
    }
}

fn link_the_record(fx: &Fixture) {
    let record = record_of(fx);
    std::fs::rename(&record, fx.at("outside/record.json")).unwrap();
    link(&fx.at("outside/record.json"), &record);
}

const ONE: &[&str] = &["--lang", "go"];
const APP: &[&str] = &["--app", "cli"];
const LAST: &[&str] = &["--lang", "go", "--lang", "rust"];

#[test]
fn uninstall_changes_nothing_when_it_cannot_write_everything() {
    let kept_out: Change = |fx| {
        swap_for_link(fx, &go_folder(fx), &fx.at("outside/go"));
        put_kept_at(fx, &fx.at("outside/go"));
    };
    let without_record: Change = |fx| std::fs::remove_file(record_of(fx)).unwrap();
    let as_it_is: Change = |_| {};
    let record = &format!("{INSTALL_DIR}/installed.json");
    let folder = |group: &str| format!("{INSTALL_DIR}/{group}");
    let mut wrong = Vec::new();
    for (prepare, denied, problem, named, calls) in [
        (
            as_it_is,
            record.as_str(),
            "write to",
            record.as_str(),
            &[ONE, APP][..],
        ),
        (
            link_the_record,
            "outside/record.json",
            "write to",
            record,
            &[ONE, APP],
        ),
        (
            as_it_is,
            &folder("go"),
            "write to",
            &folder("go"),
            &[ONE, LAST],
        ),
        (
            as_it_is,
            &folder("rust"),
            "write to",
            &folder("rust"),
            &[LAST],
        ),
        (
            as_it_is,
            &folder("base"),
            "write to",
            &folder("base"),
            &[LAST],
        ),
        (
            as_it_is,
            &folder("cli"),
            "write to",
            &folder("cli"),
            &[APP, LAST],
        ),
        (as_it_is, INSTALL_DIR, "remove", record, &[LAST]),
        (kept_out, INSTALL_DIR, "remove", &folder("go"), &[ONE, LAST]),
        (
            without_record,
            INSTALL_DIR,
            "write to",
            INSTALL_DIR,
            &[ONE, APP],
        ),
    ] {
        for args in calls {
            let fx = with_two_languages();
            prepare(&fx);
            let read_only = ReadOnly::new(fx.at(denied));
            if read_only.stops_nobody() {
                return;
            }
            let before = tree(fx.tmp.path());

            let stopped = fx.cmd("uninstall", &[]).args(*args).output().unwrap();

            let stderr = String::from_utf8(stopped.stderr.clone()).unwrap();
            let expected = format!("Error: cannot {problem} {}", fx.at(named));
            if stopped.status.code() != Some(2)
                || !stopped.stdout.is_empty()
                || !stderr.starts_with(&expected)
                || !stderr.contains(&fx.at(denied))
                || !stderr.contains(", so nothing was changed: ")
                || stderr.lines().count() != 1
                || tree(fx.tmp.path()) != before
            {
                wrong.push(format!("{denied} {args:?}: {stopped:?}"));
                continue;
            }
            drop(read_only);
            fx.cmd("uninstall", &[]).args(*args).assert().success();
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn uninstall_needs_no_permission_for_what_it_does_not_write() {
    let kept_out: Change = |fx| {
        swap_for_link(fx, &go_folder(fx), &fx.at("outside/go"));
        put_kept_at(fx, &fx.at("outside/go"));
    };
    let without_record: Change = |fx| std::fs::remove_file(record_of(fx)).unwrap();
    let without_rules: Change = |fx| {
        for file in ["go-errors.md", "go-naming.md"] {
            std::fs::remove_file(fx.copy("go", file)).unwrap();
        }
    };
    let as_it_is: Change = |_| {};
    let record = format!("{INSTALL_DIR}/installed.json");
    let folder = |group: &str| format!("{INSTALL_DIR}/{group}");
    for (prepare, denied, args) in [
        (as_it_is, record.as_str(), LAST),
        (link_the_record, "outside/record.json", LAST),
        (as_it_is, INSTALL_DIR, ONE),
        (as_it_is, INSTALL_DIR, APP),
        (without_record, INSTALL_DIR, LAST),
        (as_it_is, &folder("rust"), ONE),
        (as_it_is, &folder("base"), ONE),
        (as_it_is, &folder("go/go-errors.md"), ONE),
        (kept_out, "outside/go", ONE),
        (without_rules, &folder("go"), ONE),
    ] {
        let fx = with_two_languages();
        prepare(&fx);
        let read_only = ReadOnly::new(fx.at(denied));
        if read_only.stops_nobody() {
            return;
        }
        let output = fx.cmd("uninstall", &[]).args(args).output().unwrap();
        let case = format!("{denied} {args:?}: {output:?}");
        assert_eq!(output.status.code(), Some(0), "{case}");
    }
}

/// Gives `path` an access list until it is dropped.
#[cfg(target_os = "macos")]
struct AccessList(String);

#[cfg(target_os = "macos")]
impl AccessList {
    fn new(path: String, entry: &str) -> Self {
        let list = AccessList(path);
        list.chmod(&["+a", entry]);
        list
    }

    fn chmod(&self, args: &[&str]) {
        let status = std::process::Command::new("/bin/chmod")
            .args(args)
            .arg(&self.0)
            .status()
            .unwrap();
        assert!(status.success(), "{args:?} {}", self.0);
    }
}

#[cfg(target_os = "macos")]
impl Drop for AccessList {
    fn drop(&mut self) {
        let _ = std::process::Command::new("/bin/chmod")
            .args(["-N", &self.0])
            .status();
    }
}

#[cfg(target_os = "macos")]
#[test]
fn an_access_list_that_allows_what_uninstall_does_lets_it_run() {
    for (is_read_only, entry, is_linked) in [
        (false, "everyone deny add_subdirectory", false),
        (true, "everyone allow add_file,delete_child", false),
        (true, "everyone allow delete_child", true),
    ] {
        let fx = with_two_languages();
        let mut denied = go_folder(&fx);
        if is_linked {
            swap_for_link(&fx, &go_folder(&fx), &fx.at("outside/go"));
            put_kept_at(&fx, &fx.at("outside/go"));
            denied = fx.at(INSTALL_DIR);
        }
        let _list = AccessList::new(denied.clone(), entry);
        let _read_only = is_read_only.then(|| ReadOnly::new(denied));

        let output = fx.cmd("uninstall", &[]).args(ONE).output().unwrap();

        assert_eq!(output.status.code(), Some(0), "{entry}: {output:?}");
        assert!(std::fs::read_dir(go_folder(&fx)).map_or(true, |left| {
            left.flatten()
                .all(|file| file.file_name().to_string_lossy().contains(".bak-"))
        }));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn uninstall_changes_nothing_when_an_access_list_stops_it() {
    let rule = format!("{INSTALL_DIR}/go/go-naming.md");
    let record = format!("{INSTALL_DIR}/installed.json");
    for (path, entry, args, problem) in [
        ("go", "everyone deny add_file", ONE, "write to"),
        ("go", "everyone deny delete_child", ONE, "remove"),
        (&rule, "everyone deny delete", ONE, "remove"),
        (&record, "everyone deny delete", LAST, "remove"),
        (&record, "everyone deny write", ONE, "write to"),
    ] {
        let fx = with_two_languages();
        let path = match path {
            "go" => go_folder(&fx),
            other => fx.at(other),
        };
        let list = AccessList::new(path, entry);
        let before = tree(fx.tmp.path());

        let stopped = fx.cmd("uninstall", &[]).args(args).output().unwrap();

        let case = format!("{entry}: {stopped:?}");
        assert_eq!(stopped.status.code(), Some(2), "{case}");
        let stderr = String::from_utf8(stopped.stderr.clone()).unwrap();
        assert!(
            stderr.starts_with(&format!("Error: cannot {problem} ")),
            "{case}"
        );
        assert_eq!(tree(fx.tmp.path()), before, "{case}");
        drop(list);
        fx.cmd("uninstall", &[]).args(args).assert().success();
    }
}

#[test]
fn apps_stay_apps_when_the_unreadable_record_is_removed() {
    for (sub, args) in [
        (
            "install",
            &["--lang", "go", "--lang", "rust", "--app", "cli"][..],
        ),
        ("install", &["--lang", "go"]),
        ("update", &[]),
    ] {
        let fx = Fixture::new();
        fx.cmd("install", &["go", "rust"])
            .args(["--app", "cli"])
            .assert()
            .success();
        std::fs::remove_file(record_of(&fx)).unwrap();
        link("gone.json", &record_of(&fx));
        fx.cmd("check", &[]).assert().code(2);
        std::fs::remove_file(record_of(&fx)).unwrap();

        fx.cmd(sub, &[]).args(args).assert().success();
        let record: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(record_of(&fx)).unwrap()).unwrap();
        let case = format!("{sub} {args:?}");
        assert_eq!(record["langs"], serde_json::json!(["go", "rust"]), "{case}");
        assert_eq!(record["apps"], serde_json::json!(["cli"]), "{case}");
        let is_kept = || {
            fx.cmd("check", &[])
                .assert()
                .success()
                .stdout(predicate::str::contains("cli/cli-output.md=OK"));
        };
        is_kept();
        fx.cmd("update", &[]).assert().success();
        is_kept();
    }
}

#[test]
fn an_app_without_a_record_is_not_a_language() {
    let without_a_record = || {
        let fx = Fixture::new();
        fx.cmd("install", &["go"])
            .args(["--app", "cli"])
            .assert()
            .success();
        std::fs::remove_file(record_of(&fx)).unwrap();
        fx
    };

    let fx = without_a_record();
    fx.cmd("uninstall", &["cli"]).assert().code(2);
    fx.cmd("uninstall", &[])
        .args(["--app", "cli"])
        .assert()
        .success();
    assert!(!Path::new(&fx.copy("cli", "cli-output.md")).exists());
    fx.cmd("check", &[]).assert().success();

    let fx = without_a_record();
    fx.cmd("uninstall", &["go"]).assert().success();
    assert!(!Path::new(&fx.copy("cli", "cli-output.md")).exists());

    let fx = Fixture::new();
    write(&fx.copy("cli", "cli-output.md"), "# cli/cli-output.md\n");
    let checked = fx.cmd("check", &[]).output().unwrap();
    assert!(status_line_says_not_installed(&checked), "{checked:?}");
}

#[test]
fn a_project_dir_that_is_not_a_folder_is_not_to_be_moved_away() {
    let fx = Fixture::new();
    write(&fx.at("notes.txt"), "mine\n");
    link("gone", &fx.at("broken"));
    link("notes.txt", &fx.at("alias"));
    let not_a_folder = |path: &str| format!("{} is not a folder", fx.at(path));
    for (dir, cause) in [
        ("notes.txt", not_a_folder("notes.txt")),
        ("notes.txt/project", not_a_folder("notes.txt")),
        ("alias", not_a_folder("alias")),
        (
            "broken",
            format!(
                "{} is a broken symbolic link to gone, and the folder {} is missing",
                fx.at("broken"),
                fx.at("gone")
            ),
        ),
    ] {
        for (sub, args) in CALLS {
            let before = tree(fx.tmp.path());
            atelier()
                .args(["code-style", sub, "--plugin-root", &fx.plugin_root()])
                .args(["--project-dir", &fx.at(dir)])
                .args(*args)
                .assert()
                .code(2)
                .stdout(predicate::str::is_empty())
                .stderr(format!(
                    "Error: cannot read the install record: {cause}. Check that --project-dir is the folder of the project, then re-run.\n"
                ));
            assert_eq!(tree(fx.tmp.path()), before, "{dir}: {sub} {args:?}");
        }
    }
}

#[test]
fn a_rule_that_permissions_hide_stops_every_command_that_needs_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let mut wrong = Vec::new();
    for (prepare, denied, mode) in DENIED {
        let fx = with_two_languages();
        prepare(&fx);
        let path = fx.at(denied);
        let usual = std::fs::metadata(&path).unwrap().permissions();
        let deny = || {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(*mode)).unwrap();
        };
        let allow = || std::fs::set_permissions(&path, usual.clone()).unwrap();
        deny();
        let is_root = std::fs::read(fx.copy("go", "go-errors.md")).is_ok()
            && std::fs::File::open(&path).is_ok();
        allow();
        if is_root {
            eprintln!("skipped: permissions do not stop root");
            return;
        }
        let around = |run: &mut dyn FnMut()| {
            deny();
            run();
            allow();
        };
        let reason = format!("no permission to read {path}");
        for call in commands_that_went_on(&fx, GO_CALLS, &reason, around) {
            wrong.push(format!("{denied} {mode:o}: {call}"));
        }

        around(&mut || {
            let stopped = fx.cmd("check", &[]).assert().code(2);
            let stderr = String::from_utf8(stopped.get_output().stderr.clone()).unwrap();
            let advice =
                "Give your user permission to read and write it, and to open it if it is a folder";
            assert!(stderr.contains(advice), "{denied}: {stderr}");
            assert!(!stderr.contains("old record"), "{denied}: {stderr}");
            if path == go_folder(&fx) {
                let whole = format!("cannot read the rules of go: {reason}");
                assert!(stderr.contains(&whole), "{denied}: {stderr}");
            }
        });
        assert_works_and_leaves_the_rule_out(&fx);
        fx.cmd("check", &[])
            .assert()
            .stdout(predicate::str::contains("go/go-errors.md=OK"));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn place_of(fx: &Fixture, state: &str) -> String {
    if state.starts_with("the folder") {
        go_folder(fx)
    } else {
        fx.copy("go", "go-errors.md")
    }
}

#[test]
fn removing_what_the_rule_error_names_always_works() {
    for (state, _, make) in BROKEN {
        let blocked = || {
            let fx = with_two_languages();
            make(&fx);
            let stopped = fx.cmd("check", &[]).assert().code(2);
            let stderr = String::from_utf8(stopped.get_output().stderr.clone()).unwrap();
            (fx, stderr)
        };
        let is_link = |path: &str| std::fs::symlink_metadata(path).unwrap().is_symlink();

        let (fx, stderr) = blocked();
        let place = place_of(&fx, state);
        assert!(
            stderr.contains(&format!(": {place} is ")),
            "{state}: {stderr}"
        );
        assert_eq!(stderr.lines().count(), 1, "{state}: {stderr}");
        assert!(!stderr.contains("record in it"), "{state}: {stderr}");
        if is_link(&place) {
            assert!(
                stderr.contains("ix the link, then re-run."),
                "{state}: {stderr}"
            );
            assert!(
                stderr.contains(" Or remove the link: "),
                "{state}: {stderr}"
            );
            let target = std::fs::read_link(&place).unwrap();
            let shown = format!("symbolic link to {}", target.display());
            assert!(stderr.contains(&shown), "{state}: {stderr}");
        } else {
            assert!(
                stderr.contains(" Move it away and put the f"),
                "{state}: {stderr}"
            );
            assert!(
                stderr.contains(" Or only move it away: "),
                "{state}: {stderr}"
            );
        }
        assert!(
            stderr.contains("left out, and restore --rule "),
            "{state}: {stderr}"
        );

        move_away(&fx, &place);
        assert_works_and_leaves_the_rule_out(&fx);
        fx.cmd("check", &[])
            .assert()
            .stdout(predicate::str::contains("go/go-errors.md=EXCLUDED"));
        fx.cmd("restore", &[])
            .args(["--rule", "go/go-errors.md"])
            .assert()
            .success();
        fx.cmd("check", &[])
            .assert()
            .success()
            .stdout(predicate::str::contains("go/go-errors.md=OK"));

        let (fx, _) = blocked();
        move_away(&fx, &place_of(&fx, state));
        put_kept_at(&fx, &place_of(&fx, state));
        assert_works_and_leaves_the_rule_out(&fx);
        fx.cmd("check", &[])
            .assert()
            .stdout(predicate::str::contains("go/go-errors.md=OK"));
    }
}

#[test]
fn what_is_not_a_rule_is_passed_over_whatever_it_is() {
    let fx = with_two_languages();
    let calls = || {
        for (sub, args) in [
            ("check", &[][..]),
            ("update", &[]),
            ("install", &["--lang", "go"]),
            ("restore", &["--rule", "go/go-errors.md"]),
        ] {
            fx.cmd(sub, &[]).args(args).assert().success();
        }
        let checked = fx.cmd("check", &[]).assert().success();
        String::from_utf8(checked.get_output().stdout.clone()).unwrap()
    };
    let usual = calls();
    for name in ["notes.txt", "own.md"] {
        std::fs::create_dir(fx.copy("go", &format!("folder-{name}"))).unwrap();
        pipe(&fx.copy("go", &format!("pipe-{name}")));
        link("gone", &fx.copy("go", &format!("broken-{name}")));
        let looped = format!("loop-{name}");
        link(&looped, &fx.copy("go", &looped));
        link("/dev/null", &fx.copy("go", &format!("device-{name}")));
    }
    assert_eq!(calls(), usual);
    fx.cmd("uninstall", &["go"]).assert().success();
    for kind in ["folder", "pipe", "broken", "loop", "device"] {
        for name in ["notes.txt", "own.md"] {
            let path = fx.copy("go", &format!("{kind}-{name}"));
            assert!(std::fs::symlink_metadata(&path).is_ok(), "{path}");
        }
    }
}

#[test]
fn uninstall_tells_a_link_that_works_from_one_that_does_not() {
    for (place, target, code) in [
        ("go", "outside/go", 0),
        ("go", "outside/gone", 2),
        ("go", "outside/other.md", 2),
        ("go", "project/.claude/rules/atelier/code-style/go", 2),
        ("go/go-errors.md", "outside/x.md", 0),
        ("go/go-errors.md", "outside/gone.md", 2),
        ("go/go-errors.md", "outside", 2),
    ] {
        for args in [&["go"][..], &["go", "rust"]] {
            let fx = with_two_languages();
            let path = fx.at(&format!("{INSTALL_DIR}/{place}"));
            swap_for_link(&fx, &path, &fx.at(target));
            if code == 0 {
                put_kept_at(&fx, &fx.at(target));
            }
            let before = tree(fx.tmp.path());
            let output = fx.cmd("uninstall", args).output().unwrap();
            let case = format!("{place} -> {target}, {args:?}: {output:?}");
            assert_eq!(output.status.code(), Some(code), "{case}");
            assert_eq!(tree(fx.tmp.path()) == before, code == 2, "{case}");
        }
    }
}

#[test]
fn a_link_to_a_folder_without_permission_is_named_with_its_target() {
    use std::os::unix::fs::PermissionsExt as _;
    let fx = with_two_languages();
    let target = fx.at("outside/go");
    put_kept_behind(&fx, &go_folder(&fx), &target);
    let set_mode = |mode| {
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    set_mode(0o400);
    let is_root = std::fs::read(fx.copy("go", "go-errors.md")).is_ok();
    let output = fx.cmd("check", &[]).output().unwrap();
    set_mode(0o755);
    if is_root {
        eprintln!("skipped: permissions do not stop root");
        return;
    }
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    let said = format!(
        "cannot read the rules of go: {} is a symbolic link to {target}, \
         which your user has no permission to read. Give your user permission",
        go_folder(&fx)
    );
    assert!(stderr.contains(&said), "{stderr}");
}

#[test]
fn an_app_taken_out_does_not_come_back_when_the_record_is_lost() {
    let fx = Fixture::new();
    fx.cmd("install", &["go"])
        .args(["--app", "cli"])
        .assert()
        .success();
    fx.cmd("uninstall", &[])
        .args(["--app", "cli"])
        .assert()
        .success();
    std::fs::remove_file(record_of(&fx)).unwrap();
    link("gone.json", &record_of(&fx));
    fx.cmd("check", &[]).assert().code(2);
    std::fs::remove_file(record_of(&fx)).unwrap();
    fx.cmd("install", &["go"]).assert().success();

    fx.cmd("check", &[])
        .assert()
        .success()
        .stdout(predicate::str::contains("cli-output.md").not());
    fx.cmd("update", &[]).assert().success();
    assert!(!Path::new(&fx.copy("cli", "cli-output.md")).exists());
}

#[test]
fn a_folder_named_like_an_app_without_its_rules_is_not_the_app() {
    let mut wrong = Vec::new();
    for file in [None, Some("mine.md"), Some("notes.txt")] {
        for (sub, args, code) in [
            ("check", &[][..], None),
            ("update", &[], Some(0)),
            ("uninstall", &["--app", "cli"], Some(2)),
            ("uninstall", &["--lang", "go"], Some(0)),
        ] {
            let fx = Fixture::new();
            fx.cmd("install", &["go"]).assert().success();
            std::fs::remove_file(record_of(&fx)).unwrap();
            std::fs::create_dir(fx.at(&format!("{INSTALL_DIR}/cli"))).unwrap();
            if let Some(file) = file {
                write(&fx.copy("cli", file), "mine\n");
            }

            let output = fx.cmd(sub, &[]).args(args).output().unwrap();
            let stdout = String::from_utf8(output.stdout).unwrap();
            let has_lost_a_file = sub == "uninstall"
                && file.is_some_and(|file| !Path::new(&fx.copy("cli", file)).is_file());
            if code.is_some_and(|code| output.status.code() != Some(code))
                || stdout.contains("cli-output.md")
                || Path::new(&fx.copy("cli", "cli-output.md")).exists()
                || has_lost_a_file
            {
                wrong.push(format!(
                    "{file:?} {sub} {args:?}: {:?} {stdout}",
                    output.status.code()
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn without_a_language_only_the_chosen_apps_are_removed_until_none_is_left() {
    let apps_only = || {
        let fx = Fixture::new();
        for (group, file) in [
            ("base", "comments.md"),
            ("cli", "cli-output.md"),
            ("library", "library-api.md"),
        ] {
            write(&fx.copy(group, file), &format!("# {group}/{file}\n"));
        }
        fx
    };
    let is_there =
        |fx: &Fixture, group: &str, file: &str| Path::new(&fx.copy(group, file)).exists();

    let fx = apps_only();
    fx.cmd("uninstall", &[])
        .args(["--app", "cli"])
        .assert()
        .success();
    assert!(!is_there(&fx, "cli", "cli-output.md"));
    assert!(is_there(&fx, "library", "library-api.md"));
    assert!(is_there(&fx, "base", "comments.md"));

    let fx = apps_only();
    fx.cmd("uninstall", &[])
        .args(["--app", "cli", "--app", "library"])
        .assert()
        .success();
    assert!(!is_there(&fx, "cli", "cli-output.md"));
    assert!(!is_there(&fx, "library", "library-api.md"));
    assert!(!is_there(&fx, "base", "comments.md"));
    assert!(!Path::new(&record_of(&fx)).exists());
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Folder {
    Absent,
    Installed,
    Empty,
    BackupOnly,
}

const FOLDERS: [Folder; 4] = [
    Folder::Absent,
    Folder::Installed,
    Folder::Empty,
    Folder::BackupOnly,
];

const GROUPS: [(&str, &[&str]); 4] = [
    ("go", &["go-errors.md", "go-naming.md"]),
    ("rust", &["rust-naming.md"]),
    ("cli", &["cli-output.md"]),
    ("library", &["library-api.md"]),
];

fn project_with(state: [Folder; 4], has_record: bool) -> Fixture {
    let fx = Fixture::new();
    write(&fx.copy("base", "comments.md"), "# base/comments.md\n");
    let mut rules = vec!["base/comments.md".to_string()];
    let mut installed = Vec::new();
    for ((group, files), folder) in GROUPS.into_iter().zip(state) {
        if folder != Folder::Absent {
            std::fs::create_dir(fx.at(&format!("{INSTALL_DIR}/{group}"))).unwrap();
        }
        for file in files {
            let content = format!("# {group}/{file}\n");
            match folder {
                Folder::Absent | Folder::Empty => {}
                Folder::Installed => {
                    write(&fx.copy(group, file), &content);
                    rules.push(format!("{group}/{file}"));
                }
                Folder::BackupOnly => write(&fx.copy(group, &format!("{file}.bak-1")), &content),
            }
        }
        if folder == Folder::Installed {
            installed.push(group);
        }
    }
    if has_record {
        let (langs, apps): (Vec<&str>, Vec<&str>) = installed
            .into_iter()
            .partition(|group| ["go", "rust"].contains(group));
        let record = serde_json::json!({"langs": langs, "apps": apps, "rules": rules});
        write(&record_of(&fx), &record.to_string());
    }
    fx
}

fn outcome(fx: &Fixture, sub: &str, args: &[&str]) -> (Option<i32>, String, Vec<String>) {
    let output = fx
        .cmd(sub, &[])
        .args(args)
        .env("HOME", fx.at("home"))
        .output()
        .unwrap();
    let without_the_run = |text: &str| {
        let mut parts = text.split(".bak-");
        let mut shown = parts.next().unwrap().to_string();
        for part in parts {
            shown.push_str(".bak");
            shown.push_str(part.trim_start_matches(|c: char| c.is_ascii_digit() || c == '-'));
        }
        shown.replace(fx.tmp.path().to_str().unwrap(), "")
    };
    let printed = [output.stdout, output.stderr].map(|bytes| String::from_utf8(bytes).unwrap());
    let left = tree(&fx.tmp.path().join("project"))
        .into_iter()
        .filter(|(path, _, _)| *path != Path::new(&record_of(fx)))
        .map(|(path, _, content)| {
            let content = String::from_utf8(content).unwrap();
            without_the_run(&format!("{}: {content}", path.display()))
        })
        .collect();
    (
        output.status.code(),
        without_the_run(&printed.join("--\n")),
        left,
    )
}

const CALLS_ON_ANY_STATE: &[Call] = &[
    ("check", &[]),
    ("update", &[]),
    ("uninstall", &["--lang", "go"]),
    ("uninstall", &["--lang", "go", "--lang", "rust"]),
    ("uninstall", &["--app", "cli"]),
    ("uninstall", &["--app", "cli", "--app", "library"]),
    ("uninstall", &["--lang", "go", "--app", "cli"]),
    ("uninstall", &["--lang", "cli"]),
];

fn every_state() -> impl Iterator<Item = [Folder; 4]> {
    (0..256).map(|n| [n / 64, n / 16 % 4, n / 4 % 4, n % 4].map(|folder| FOLDERS[folder]))
}

fn has_no_rules(folder: Folder) -> bool {
    matches!(folder, Folder::Empty | Folder::BackupOnly)
}

#[test]
fn a_lost_record_changes_nothing_when_no_rule_was_left_out() {
    let mut wrong = Vec::new();
    for state in every_state() {
        for (sub, args) in CALLS_ON_ANY_STATE {
            let expected = outcome(&project_with(state, true), sub, args);
            let found = outcome(&project_with(state, false), sub, args);
            if found != expected {
                wrong.push(format!(
                    "{state:?} {sub} {args:?}: {expected:?} -> {found:?}"
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} differ\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn no_command_puts_the_rules_of_an_app_in_its_folder_without_rules() {
    let more_calls: &[Call] = &[
        ("install", &["--lang", "go"]),
        ("restore", &["--rule", "base/comments.md"]),
    ];
    let mut wrong = Vec::new();
    for state in every_state() {
        for (sub, args) in CALLS_ON_ANY_STATE.iter().chain(more_calls) {
            let fx = project_with(state, false);
            fx.cmd(sub, &[]).args(*args).output().unwrap();
            for ((group, files), folder) in GROUPS.into_iter().zip(state).skip(2) {
                if has_no_rules(folder)
                    && files
                        .iter()
                        .any(|file| Path::new(&fx.copy(group, file)).exists())
                {
                    wrong.push(format!("{state:?} {sub} {args:?}: {group}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn update_brings_nothing_back_once_every_language_is_taken_out() {
    for (langs, apps) in [
        (&["go"][..], &[][..]),
        (&["go", "rust"], &[]),
        (&["go"], &["--app", "cli"]),
    ] {
        let fx = Fixture::new();
        fx.cmd("install", langs).args(apps).assert().success();
        fx.cmd("uninstall", langs).assert().success();
        let before = tree(fx.tmp.path());

        let checked = fx.cmd("check", &[]).output().unwrap();
        assert!(
            status_line_says_not_installed(&checked),
            "{langs:?} {apps:?}: {checked:?}"
        );
        fx.cmd("update", &[]).assert().code(2);
        assert_eq!(tree(fx.tmp.path()), before, "{langs:?} {apps:?}");
    }
}

#[test]
fn a_folder_the_plugin_does_not_know_counts_only_with_a_rule_in_it() {
    for file in [None, Some("old.md.bak-1"), Some("notes.txt")] {
        let fx = Fixture::new();
        fx.cmd("install", &["go"]).assert().success();
        std::fs::create_dir(fx.at(&format!("{INSTALL_DIR}/common"))).unwrap();
        if let Some(file) = file {
            write(&fx.copy("common", file), "old\n");
        }
        fx.cmd("uninstall", &["go"]).assert().success();
        let before = tree(fx.tmp.path());

        let checked = fx.cmd("check", &[]).output().unwrap();
        assert!(status_line_says_not_installed(&checked), "{checked:?}");
        fx.cmd("update", &[]).assert().code(2);
        assert_eq!(tree(fx.tmp.path()), before, "{file:?}");
    }
}

#[test]
fn a_language_with_every_rule_deleted_and_no_record_is_not_installed() {
    let fx = without_a_record();
    for file in ["go-errors.md", "go-naming.md"] {
        std::fs::remove_file(fx.copy("go", file)).unwrap();
    }

    let checked = fx.cmd("check", &[]).output().unwrap();
    assert!(status_line_says_not_installed(&checked), "{checked:?}");
}

#[test]
fn a_language_without_rules_is_not_the_last_one_to_take_out() {
    use Folder::{Absent, BackupOnly, Empty, Installed};
    for (state, lang) in [
        ([BackupOnly, Absent, Installed, Absent], "go"),
        ([Absent, Absent, Empty, Installed], "cli"),
    ] {
        let fx = project_with(state, false);
        let before = tree(fx.tmp.path());

        fx.cmd("uninstall", &[lang]).assert().code(2);

        assert_eq!(tree(fx.tmp.path()), before, "{lang}");
    }
}

#[test]
fn taking_out_a_language_keeps_what_an_unreadable_rule_of_an_unknown_one_needs() {
    for state in ["a broken link", "a folder"] {
        let fx = Fixture::new();
        fx.cmd("install", &["go"])
            .args(["--app", "cli"])
            .assert()
            .success();
        std::fs::remove_file(record_of(&fx)).unwrap();
        let unreadable = fx.copy("common", "old.md");
        if state == "a folder" {
            std::fs::create_dir_all(&unreadable).unwrap();
        } else {
            link("gone.md", &unreadable);
        }

        fx.cmd("uninstall", &["go"]).assert().success();

        assert!(!Path::new(&fx.copy("go", "go-errors.md")).exists());
        for (group, file) in [("cli", "cli-output.md"), ("base", "comments.md")] {
            assert!(
                Path::new(&fx.copy(group, file)).is_file(),
                "{state}: {file}"
            );
        }
    }
}

#[test]
fn a_folder_that_permissions_hide_counts_without_a_record() {
    use std::os::unix::fs::PermissionsExt as _;
    for group in ["go", "cli", "common"] {
        for mode in [0o000, 0o300, 0o400] {
            let fx = Fixture::new();
            fx.cmd("install", &["go", "rust"])
                .args(["--app", "cli"])
                .assert()
                .success();
            std::fs::remove_file(record_of(&fx)).unwrap();
            write(&fx.copy("common", "old.md"), "old\n");
            let folder = fx.at(&format!("{INSTALL_DIR}/{group}"));
            let usual = std::fs::metadata(&folder).unwrap().permissions();
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
            let is_root = std::fs::read_dir(&folder).is_ok()
                && std::fs::metadata(folder.clone() + "/.").is_ok();

            let all = fx.cmd("check", &[]).output().unwrap();
            let rust = fx.cmd("check", &["rust"]).output().unwrap();

            std::fs::set_permissions(&folder, usual).unwrap();
            if is_root {
                eprintln!("skipped: permissions do not stop root");
                return;
            }
            let case = format!("{group} {mode:o}");
            let stderr = String::from_utf8(all.stderr).unwrap();
            assert_eq!(all.status.code(), Some(2), "{case}: {stderr}");
            assert!(
                stderr.contains(&format!("cannot read the rules of {group}: ")),
                "{case}: {stderr}"
            );
            assert_eq!(rust.status.code(), Some(0), "{case}: {rust:?}");
        }
    }
}

/// No record, the rules of an app and base, and no rule of the plugin in the
/// folder of `group`. Gives the app rule that is there.
fn beside_an_app(group: &str) -> (Fixture, String) {
    use Folder::{Absent, Installed};
    let (state, app, file) = if group == "cli" {
        (
            [Absent, Absent, Absent, Installed],
            "library",
            "library-api.md",
        )
    } else {
        ([Absent, Absent, Installed, Absent], "cli", "cli-output.md")
    };
    let fx = project_with(state, false);
    let app_rule = fx.copy(app, file);
    (fx, app_rule)
}

#[test]
fn rules_of_your_own_without_a_record_are_orphaned_and_taken_out_alone() {
    for group in ["go", "cli", "common"] {
        let (fx, app_rule) = beside_an_app(group);
        let mine = fx.copy(group, "mine.md");
        write(&mine, "mine\n");

        fx.cmd("check", &[])
            .assert()
            .code(1)
            .stdout(predicate::str::contains(format!(
                "{group}/mine.md=ORPHANED"
            )));
        fx.cmd("uninstall", &[group]).assert().success();

        assert!(!Path::new(&mine).exists(), "{group}");
        let folder = Path::new(&mine).parent().unwrap();
        let left: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
            .collect();
        assert_eq!(left, ["mine\n"], "{group}");
        assert!(Path::new(&app_rule).is_file(), "{group}");
        assert!(Path::new(&fx.copy("base", "comments.md")).is_file());
    }
}

#[test]
fn rules_of_your_own_without_a_record_are_checked_beside_a_language() {
    for group in ["go", "cli", "common"] {
        let fx = Fixture::new();
        fx.cmd("install", &["rust"]).assert().success();
        std::fs::remove_file(record_of(&fx)).unwrap();
        write(&fx.copy(group, "mine.md"), "mine\n");

        fx.cmd("check", &[])
            .assert()
            .code(1)
            .stdout(predicate::str::contains(format!(
                "{group}/mine.md=ORPHANED"
            )));
    }
}

#[test]
fn a_linked_folder_without_shipped_rules_is_only_unlinked_without_a_record() {
    use std::os::unix::fs::PermissionsExt as _;
    for group in ["go", "cli", "common"] {
        for target in ["outside/shared", "project/shared"] {
            for (file, mode) in [
                (None, 0o755),
                (Some("go-errors.md.bak-1"), 0o755),
                (Some("mine.md"), 0o755),
                (Some("mine.md"), 0o400),
            ] {
                if group == "cli" && mode == 0o400 {
                    continue;
                }
                let (fx, app_rule) = beside_an_app(group);
                let real = fx.at(target);
                std::fs::create_dir_all(&real).unwrap();
                if let Some(file) = file {
                    write(&format!("{real}/{file}"), "shared\n");
                }
                let folder = fx.at(&format!("{INSTALL_DIR}/{group}"));
                link(&real, &folder);
                let before = tree(Path::new(&real));
                let set_mode = |mode| {
                    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(mode)).unwrap();
                };

                set_mode(mode);
                let output = fx.cmd("uninstall", &[group]).output().unwrap();
                set_mode(0o755);

                let case = format!("{group} {target} {file:?} {mode:o}: {output:?}");
                assert_eq!(output.status.code(), Some(0), "{case}");
                assert!(std::fs::symlink_metadata(&folder).is_err(), "{case}");
                assert_eq!(tree(Path::new(&real)), before, "{case}");
                assert!(Path::new(&app_rule).is_file(), "{case}");
                assert!(Path::new(&fx.copy("base", "comments.md")).is_file());
            }
        }
    }
}

fn with_an_app_recorded_as_a_language(apps: &[&str]) -> Fixture {
    let fx = Fixture::new();
    write(
        &fx.source("cli", "cli-structure.md"),
        "# cli/cli-structure.md\n",
    );
    fx.cmd("install", &["go", "rust"])
        .args(["--app", "cli"])
        .assert()
        .success();
    let mut record = record_in(&fx);
    record["langs"] = serde_json::json!(["cli", "go", "rust"]);
    record["apps"] = serde_json::json!(apps);
    record["pinned"] = serde_json::json!({"z": 1});
    write(&record_of(&fx), &record.to_string());
    fx
}

fn record_in(fx: &Fixture) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(record_of(fx)).unwrap()).unwrap()
}

#[test]
fn an_app_recorded_as_a_language_keeps_its_rules_and_check_only_reads() {
    for apps in [&[][..], &["cli"]] {
        let fx = with_an_app_recorded_as_a_language(apps);
        let before = tree(fx.tmp.path());
        fx.cmd("check", &[])
            .assert()
            .success()
            .stdout(predicate::str::contains("cli/cli-output.md=OK"))
            .stdout(predicate::str::contains("cli/cli-structure.md=OK"));
        assert_eq!(tree(fx.tmp.path()), before, "{apps:?}");

        fx.cmd("install", &["go"])
            .args(["--app", "cli"])
            .assert()
            .success();
        fx.cmd("update", &[]).assert().success();
        for file in ["cli-output.md", "cli-structure.md"] {
            assert!(
                Path::new(&fx.copy("cli", file)).is_file(),
                "{apps:?} {file}"
            );
        }
        fx.cmd("check", &[]).assert().success();
    }
}

#[test]
fn every_command_that_writes_the_record_moves_an_app_out_of_the_languages() {
    for apps in [&[][..], &["cli"]] {
        for (sub, args, langs) in [
            ("install", &["--lang", "go"][..], &["go", "rust"][..]),
            ("update", &[], &["go", "rust"]),
            ("update", &["--lang", "go"], &["go", "rust"]),
            ("restore", &["--rule", "base/comments.md"], &["go", "rust"]),
            ("uninstall", &["--lang", "rust"], &["go"]),
        ] {
            let case = format!("{apps:?} {sub} {args:?}");
            let fx = with_an_app_recorded_as_a_language(apps);
            fx.cmd(sub, &[]).args(args).assert().success();

            let record = record_in(&fx);
            assert_eq!(record["langs"], serde_json::json!(langs), "{case}");
            assert_eq!(record["apps"], serde_json::json!(["cli"]), "{case}");
            assert_eq!(record["pinned"], serde_json::json!({"z": 1}), "{case}");
            assert!(record["rules"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("cli/cli-structure.md")));
            assert!(
                Path::new(&fx.copy("cli", "cli-output.md")).is_file(),
                "{case}"
            );
        }
    }
}

#[test]
fn an_app_recorded_as_a_language_is_taken_out_as_an_app() {
    for apps in [&[][..], &["cli"]] {
        let fx = with_an_app_recorded_as_a_language(apps);
        fx.cmd("uninstall", &["cli"]).assert().code(2);
        fx.cmd("uninstall", &[])
            .args(["--app", "cli"])
            .assert()
            .success();
        assert!(!Path::new(&fx.copy("cli", "cli-output.md")).exists());
        let record = record_in(&fx);
        assert_eq!(record["langs"], serde_json::json!(["go", "rust"]));
        assert_eq!(record["apps"], serde_json::json!([]));

        let fx = with_an_app_recorded_as_a_language(apps);
        fx.cmd("uninstall", &["go", "rust"]).assert().success();
        assert!(!Path::new(&record_of(&fx)).exists(), "{apps:?}");
        assert!(!Path::new(&fx.copy("base", "comments.md")).exists());
    }
}

#[test]
fn rules_left_out_of_an_app_recorded_as_a_language_stay_out() {
    for apps in [&[][..], &["cli"]] {
        for left_out in [
            &["cli-structure.md"][..],
            &["cli-output.md", "cli-structure.md"],
        ] {
            let fx = with_an_app_recorded_as_a_language(apps);
            for file in left_out {
                std::fs::remove_file(fx.copy("cli", file)).unwrap();
            }
            for _ in 0..2 {
                let mut checked = fx.cmd("check", &[]).assert().success();
                for file in left_out {
                    checked =
                        checked.stdout(predicate::str::contains(format!("cli/{file}=EXCLUDED")));
                }
                fx.cmd("update", &[]).assert().success();
                for file in left_out {
                    assert!(
                        !Path::new(&fx.copy("cli", file)).exists(),
                        "{apps:?} {file}"
                    );
                }
            }
        }
    }
}

/// `rust` and `library` installed, and a record that names `langs` as the only
/// groups and has no rule of `cli`.
fn with_only_the_name_of_cli(langs: &[&str]) -> Fixture {
    let fx = Fixture::new();
    fx.cmd("install", &["rust"])
        .args(["--app", "library"])
        .assert()
        .success();
    let mut record = record_in(&fx);
    record["langs"] = serde_json::json!(langs);
    record["apps"] = serde_json::json!([]);
    write(&record_of(&fx), &record.to_string());
    fx
}

fn assert_the_rest_is_there(fx: &Fixture, case: &str) {
    for (group, file) in [
        ("rust", "rust-naming.md"),
        ("library", "library-api.md"),
        ("base", "comments.md"),
    ] {
        assert!(Path::new(&fx.copy(group, file)).is_file(), "{case}: {file}");
    }
}

#[test]
fn rules_of_your_own_under_the_name_of_an_app_recorded_as_a_language_are_orphaned() {
    for langs in [&["cli", "library", "rust"][..], &["cli", "library"]] {
        let fx = with_only_the_name_of_cli(langs);
        let mine = fx.copy("cli", "mine.md");
        write(&mine, "mine\n");

        fx.cmd("check", &[])
            .assert()
            .code(1)
            .stdout(predicate::str::contains("cli/mine.md=ORPHANED"))
            .stdout(predicate::str::contains("library/library-api.md=OK"));
        fx.cmd("uninstall", &["cli"]).assert().success();

        assert!(!Path::new(&mine).exists(), "{langs:?}");
        assert_the_rest_is_there(&fx, &format!("{langs:?}"));
        assert_eq!(record_in(&fx)["apps"], serde_json::json!(["library"]));
    }
}

#[test]
fn a_linked_folder_under_the_name_of_an_app_recorded_as_a_language_is_only_unlinked() {
    for langs in [&["cli", "library", "rust"][..], &["cli", "library"]] {
        for file in [None, Some("cli-output.md.bak-1"), Some("mine.md")] {
            let fx = with_only_the_name_of_cli(langs);
            let real = fx.at("outside/shared");
            std::fs::create_dir_all(&real).unwrap();
            if let Some(file) = file {
                write(&format!("{real}/{file}"), "shared\n");
            }
            let folder = fx.at(&format!("{INSTALL_DIR}/cli"));
            link(&real, &folder);
            let before = tree(Path::new(&real));

            fx.cmd("uninstall", &["cli"]).assert().success();

            let case = format!("{langs:?} {file:?}");
            assert!(std::fs::symlink_metadata(&folder).is_err(), "{case}");
            assert_eq!(tree(Path::new(&real)), before, "{case}");
            assert_the_rest_is_there(&fx, &case);
        }
    }
}

#[test]
fn installing_an_app_takes_its_name_out_of_the_languages() {
    for has_record in [true, false] {
        let fx = with_only_the_name_of_cli(&["cli", "library", "rust"]);
        write(&fx.copy("cli", "mine.md"), "mine\n");
        if !has_record {
            std::fs::remove_file(record_of(&fx)).unwrap();
        }

        fx.cmd("install", &["rust"])
            .args(["--app", "cli"])
            .assert()
            .success();

        let record = record_in(&fx);
        assert_eq!(record["langs"], serde_json::json!(["rust"]));
        assert_eq!(record["apps"], serde_json::json!(["cli", "library"]));
    }
}

#[test]
fn an_app_with_only_its_name_left_among_the_languages_is_not_installed() {
    let fx = with_an_app_recorded_as_a_language(&[]);
    for file in ["cli-output.md", "cli-structure.md"] {
        std::fs::remove_file(fx.copy("cli", file)).unwrap();
    }
    let mut record = record_in(&fx);
    record["rules"]
        .as_array_mut()
        .unwrap()
        .retain(|rule| !rule.as_str().unwrap().starts_with("cli/"));
    write(&record_of(&fx), &record.to_string());

    fx.cmd("check", &[])
        .assert()
        .success()
        .stdout(predicate::str::contains("/cli/").not());
    fx.cmd("uninstall", &[])
        .args(["--app", "cli"])
        .assert()
        .code(2);
    fx.cmd("update", &[]).assert().success();
    assert!(!Path::new(&fx.copy("cli", "cli-output.md")).exists());
    let record = record_in(&fx);
    assert_eq!(record["langs"], serde_json::json!(["go", "rust"]));
    assert_eq!(record["apps"], serde_json::json!([]));
    assert_eq!(record["pinned"], serde_json::json!({"z": 1}));
}

#[test]
fn an_app_whose_rules_are_all_unreadable_is_still_the_app_without_a_record() {
    for (sub, args) in [
        ("check", &[][..]),
        ("update", &[]),
        ("uninstall", &["--app", "cli"]),
        ("uninstall", &["--lang", "go"]),
    ] {
        let fx = Fixture::new();
        fx.cmd("install", &["go"])
            .args(["--app", "cli"])
            .assert()
            .success();
        std::fs::remove_file(record_of(&fx)).unwrap();
        let copy = fx.copy("cli", "cli-output.md");
        std::fs::remove_file(&copy).unwrap();
        link(&fx.at("gone.md"), &copy);
        let before = tree(fx.tmp.path());

        fx.cmd(sub, &[])
            .args(args)
            .assert()
            .code(2)
            .stdout("")
            .stderr(predicate::str::contains(
                "cannot read the rule cli/cli-output.md",
            ));
        assert_eq!(tree(fx.tmp.path()), before, "{sub} {args:?}");
    }
}

const HOSTILE: &str = "x\u{1b}[31m\u{200b}\nfake";
const SHOWN: &str = "x\\u{1b}[31m\u{200b}\\u{a}fake";

/// Runs `sub` and returns what it printed, as the code and both outputs.
fn printed(fx: &Fixture, sub: &str, args: &[&str]) -> (Option<i32>, String) {
    let output = fx.cmd(sub, &[]).args(args).output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
    let all = text(&output.stdout) + &text(&output.stderr);
    (output.status.code(), all)
}

#[track_caller]
fn assert_shows_the_name_on_one_line(shown: &str) {
    assert!(shown.contains(SHOWN), "{shown:?}");
    assert!(!shown.contains('\u{1b}'), "{shown:?}");
    let broken = shown.lines().find(|line| line.starts_with("fake"));
    assert_eq!(broken, None, "{shown:?}");
}

#[test]
fn a_recorded_name_with_control_characters_is_shown_on_one_line() {
    let fx = with_two_languages();
    let record = record_of(&fx);
    let mut content: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&record).unwrap()).unwrap();
    for field in ["langs", "apps"] {
        let name = format!("{field}-{HOSTILE}");
        content[field].as_array_mut().unwrap().push(name.into());
    }
    std::fs::write(&record, content.to_string()).unwrap();

    for (sub, args) in [
        ("uninstall", ["--lang", "none"]),
        ("uninstall", ["--app", "none"]),
        ("restore", ["--rule", "none/x.md"]),
    ] {
        let (code, shown) = printed(&fx, sub, &args);
        assert_eq!(code, Some(2), "{shown}");
        assert_shows_the_name_on_one_line(&shown);
        assert_eq!(shown.lines().count(), 1, "{shown}");
    }
    write(
        &fx.at(&format!("{INSTALL_DIR}/langs-{HOSTILE}/r.md")),
        "mine\n",
    );
    for (sub, code) in [("check", 1), ("update", 0)] {
        let (found, shown) = printed(&fx, sub, &[]);
        assert_eq!(found, Some(code), "{shown}");
        assert_shows_the_name_on_one_line(&shown);
    }
}

#[test]
fn an_argument_with_control_characters_is_shown_on_one_line() {
    let fx = with_two_languages();
    let rule = format!("{HOSTILE}/x.md");
    let missing = format!("go/{HOSTILE}.md");
    let option = format!("--{HOSTILE}");
    for (sub, args) in [
        ("install", vec!["--lang", HOSTILE]),
        ("install", vec!["--lang", "go", "--app", HOSTILE]),
        ("update", vec!["--lang", HOSTILE]),
        ("check", vec!["--app", HOSTILE]),
        ("uninstall", vec!["--lang", HOSTILE]),
        ("uninstall", vec!["--app", HOSTILE]),
        ("restore", vec!["--rule", HOSTILE]),
        ("restore", vec!["--rule", &rule]),
        ("restore", vec!["--rule", &missing]),
        ("check", vec![HOSTILE]),
        ("update", vec![&option]),
    ] {
        let (code, shown) = printed(&fx, sub, &args);
        assert_eq!(code, Some(2), "{sub} {args:?}: {shown}");
        assert_shows_the_name_on_one_line(&shown);
    }
    let unknown = atelier().args(["code-style", HOSTILE]).output().unwrap();
    assert_eq!(unknown.status.code(), Some(2));
    assert_shows_the_name_on_one_line(std::str::from_utf8(&unknown.stderr).unwrap());
}

#[test]
fn a_file_with_control_characters_is_shown_on_one_line() {
    let fx = with_two_languages();
    let file = format!("{HOSTILE}.md");
    write(&fx.copy("go", &file), "mine\n");
    let removed = printed(&fx, "update", &[]);
    write(&fx.source("go", &file), "new\n");
    let installed = printed(&fx, "install", &["--lang", "go"]);
    write(&fx.copy("go", &file), "mine\n");
    let synced = printed(&fx, "update", &[]);
    std::fs::remove_file(fx.copy("go", &file)).unwrap();
    let restored = printed(&fx, "restore", &["--rule", "go/go-errors.md"]);
    write(&fx.copy("go", &file), "mine\n");
    let uninstalled = printed(&fx, "uninstall", &["--lang", "go"]);

    for ((code, shown), lines) in [(removed, 2), (installed, 2), (synced, 2), (uninstalled, 4)] {
        assert_eq!(code, Some(0), "{shown}");
        assert_shows_the_name_on_one_line(&shown);
        assert_eq!(shown.lines().count(), lines, "{shown}");
    }
    assert_eq!(restored.0, Some(0));
}

#[test]
fn a_folder_with_control_characters_is_shown_on_one_line() {
    let fx = with_two_languages();
    let project = fx.at(HOSTILE);
    std::fs::rename(fx.project_dir(), &project).unwrap();
    let run = |sub: &str, args: &[&str]| {
        let output = atelier()
            .args(["code-style", sub, "--plugin-root", &fx.plugin_root()])
            .args(["--project-dir", &project])
            .args(args)
            .output()
            .unwrap();
        let shown = [output.stdout, output.stderr].concat();
        (output.status.code(), String::from_utf8(shown).unwrap())
    };
    let moved = |path: String| path.replace(&fx.project_dir(), &project);
    let rule = moved(fx.copy("go", "go-errors.md"));
    let record = moved(record_of(&fx));

    write(&rule, "mine\n");
    let synced = run("update", &[]);
    std::fs::write(&rule, b"\xff").unwrap();
    let not_utf_8 = run("update", &[]);
    let uninstalled = run("uninstall", &["--app", "cli"]);
    std::fs::remove_file(&rule).unwrap();
    let restored = run("restore", &["--rule", "go/go-errors.md"]);
    write(&record, "{");
    let broken = ["check", "update"].map(|sub| run(sub, &[]));

    let failed = [not_utf_8].into_iter().chain(broken);
    let worked = [synced, uninstalled, restored].map(|(code, shown)| (code, 0, shown));
    let all = failed.map(|(code, shown)| (code, 2, shown)).chain(worked);
    for (code, expected, shown) in all {
        assert_eq!(code, Some(expected), "{shown}");
        assert_shows_the_name_on_one_line(&shown);
        assert_eq!(shown.lines().count(), if expected == 0 { 2 } else { 1 });
    }
}

#[test]
fn output_of_several_lines_keeps_its_lines() {
    let fx = Fixture::new();
    let (code, shown) = printed(&fx, "install", &["--lang", "go", "--app", "cli"]);
    assert_eq!(code, Some(0));
    assert_eq!(shown.lines().count(), 5, "{shown}");

    let usage = atelier()
        .args(["code-style", "check", "--unknown"])
        .output()
        .unwrap();
    assert_eq!(usage.status.code(), Some(2));
    let usage = String::from_utf8(usage.stderr).unwrap();
    assert!(usage.contains("\n\nUsage: code-style check "), "{usage}");

    for args in [&["--help"][..], &["check", "--help"], &["--version"]] {
        let output = atelier().arg("code-style").args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(!output.stdout.is_empty() && output.stderr.is_empty());
    }
}
