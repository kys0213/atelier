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
            "cli" => format!("app/{group}"),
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
        cmd.args(["code-style", sub, "--plugin-root", &self.plugin_root()])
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
