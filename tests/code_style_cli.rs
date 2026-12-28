use assert_cmd::Command;
use predicates::prelude::*;
use std::path::Path;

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
        } else {
            std::fs::read(&path).unwrap()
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

/// Runs every command, and names those that did not stop with 2, said that
/// nothing is installed, gave no `reason`, or changed a file in or around the
/// project.
fn commands_that_went_on(
    fx: &Fixture,
    reason: &str,
    around: impl Fn(&mut dyn FnMut()),
) -> Vec<String> {
    let mut wrong = Vec::new();
    for (sub, args) in CALLS {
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
        for call in commands_that_went_on(&fx, reason, |run| run()) {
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
        for call in commands_that_went_on(&fx, reason, |run| run()) {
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
            return;
        }
        let without_permission = |run: &mut dyn FnMut()| {
            set_mode(&folder, mode);
            run();
            set_mode(&folder, 0o755);
        };
        for call in commands_that_went_on(&fx, "no permission to read", without_permission) {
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
fn rules_of_your_own_in_a_folder_without_shipped_rules_are_left_alone() {
    for group in ["go", "cli"] {
        let fx = Fixture::new();
        fx.cmd("install", &["rust"]).assert().success();
        std::fs::remove_file(record_of(&fx)).unwrap();
        write(&fx.copy(group, "mine.md"), "mine\n");

        fx.cmd("check", &[])
            .assert()
            .success()
            .stdout(predicate::str::contains("mine.md").not());
        fx.cmd("update", &[]).assert().success();
        fx.cmd("uninstall", &["rust"]).assert().success();
        assert!(Path::new(&fx.copy(group, "mine.md")).is_file(), "{group}");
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
