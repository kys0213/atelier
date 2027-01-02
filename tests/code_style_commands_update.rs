mod code_style_mocks;

use atelier::assets::source::PluginSource;
use atelier::code_style::commands::{check, install, restore, update, CodeStyleDeps};
use atelier::code_style::core::types::{ApplyReport, CodeStylePaths};
use atelier::drift::core::artifact::create_artifact_fs;
use code_style_mocks::*;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

fn run(fs: &MemFs, langs: &[&str], apps: &[&str]) -> Result<ApplyReport, String> {
    let clock = FixedClock;
    update::run(&deps(fs, &clock), &paths(), &select(langs, apps))
}

fn check_exit(fs: &MemFs) -> i32 {
    let clock = FixedClock;
    check::run(&deps(fs, &clock), &paths(), &select(&[], &[]))
        .unwrap()
        .exit_code()
}

#[test]
fn drifted_new_and_orphaned_are_all_resolved_then_check_is_clean() {
    let fs = MemFs::installed(&["go"]);
    fs.insert(&copy("go", "go-naming.md"), "locally edited\n");
    fs.insert(&source("base", "testing.md"), "# testing\n");
    fs.delete(&source("go", "go-errors.md"));

    let report = run(&fs, &[], &[]).unwrap();

    let naming_bak = format!("{}.bak-{TS}", copy("go", "go-naming.md"));
    let errors_bak = format!("{}.bak-{TS}", copy("go", "go-errors.md"));
    assert_eq!(
        report.render(),
        format!(
            "installed: {}\nremoved: {} (backup: {errors_bak})\nsynced: {} (backup: {naming_bak})\n\
             → 1 installed, 1 synced, 1 removed, 2 unchanged, 0 excluded\n",
            copy("base", "testing.md"),
            copy("go", "go-errors.md"),
            copy("go", "go-naming.md"),
        )
    );
    assert_eq!(fs.content(&naming_bak).as_deref(), Some("locally edited\n"));
    assert_eq!(fs.content(&errors_bak), Some(body("go", "go-errors.md")));
    assert_eq!(fs.content(&copy("go", "go-errors.md")), None);
    assert_eq!(
        fs.content(&copy("base", "testing.md")).as_deref(),
        Some("# testing\n")
    );
    assert_eq!(
        fs.content(&record_path()),
        Some(record_json(
            &["go"],
            &[],
            &[
                "base/cohesion.md",
                "base/comments.md",
                "base/testing.md",
                "go/go-naming.md"
            ]
        ))
    );
    assert_eq!(check_exit(&fs), 0);
}

#[test]
fn omitted_selection_leaves_groups_not_installed_alone() {
    let fs = MemFs::installed(&["go"]);

    run(&fs, &[], &[]).unwrap();

    assert_eq!(fs.content(&copy("rust", "rust-naming.md")), None);
    assert_eq!(fs.content(&copy("cli", "cli-output.md")), None);
    assert_eq!(fs.mutation_count(), 0);
}

#[test]
fn explicit_lang_limits_update_to_that_language_and_base() {
    let fs = MemFs::installed_with(&["go", "rust"], &["cli"]);
    fs.insert(&copy("go", "go-naming.md"), "locally edited\n");
    fs.insert(&copy("rust", "rust-naming.md"), "locally edited\n");
    fs.insert(&copy("cli", "cli-output.md"), "locally edited\n");

    run(&fs, &["rust"], &[]).unwrap();

    assert_eq!(
        fs.content(&copy("rust", "rust-naming.md")),
        Some(body("rust", "rust-naming.md"))
    );
    assert_eq!(
        fs.content(&copy("go", "go-naming.md")).as_deref(),
        Some("locally edited\n")
    );
    assert_eq!(
        fs.content(&copy("cli", "cli-output.md")).as_deref(),
        Some("locally edited\n")
    );
}

#[test]
fn omitted_selection_updates_installed_apps_too() {
    let fs = MemFs::installed_with(&["go"], &["cli"]);
    fs.insert(&copy("cli", "cli-output.md"), "locally edited\n");

    run(&fs, &[], &[]).unwrap();

    assert_eq!(
        fs.content(&copy("cli", "cli-output.md")),
        Some(body("cli", "cli-output.md"))
    );
}

#[test]
fn excluded_rule_is_not_reinstalled() {
    let fs = MemFs::installed(&["go"]);
    fs.delete(&copy("go", "go-naming.md"));

    let report = run(&fs, &[], &[]).unwrap();

    assert!(report.render().ends_with("1 excluded\n"));
    assert_eq!(fs.content(&copy("go", "go-naming.md")), None);
    assert_eq!(fs.mutation_count(), 0);
}

#[test]
fn old_install_moves_common_to_base_and_gets_a_record() {
    let fs = MemFs::with_sources();
    fs.install_group("go");
    fs.insert(&copy("common", "cohesion.md"), "# old cohesion\n");

    let report = run(&fs, &[], &[]).unwrap();

    let rendered = report.render();
    assert!(rendered.contains(&format!("installed: {}", copy("base", "cohesion.md"))));
    assert!(rendered.contains(&format!(
        "removed: {} (backup: ",
        copy("common", "cohesion.md")
    )));
    assert_eq!(fs.content(&copy("common", "cohesion.md")), None);
    assert_eq!(fs.content(&record_path()), Some(full_record(&["go"], &[])));
    assert_eq!(check_exit(&fs), 0);
}

#[test]
fn language_removed_from_plugin_is_cleaned_and_dropped_from_record() {
    let fs = MemFs::installed(&["go"]);
    fs.insert(&copy("python", "py-naming.md"), "# py\n");
    let mut rules = all_rules(&["go"]);
    rules.push("python/py-naming.md".to_string());
    let refs: Vec<&str> = rules.iter().map(String::as_str).collect();
    fs.insert(&record_path(), &record_json(&["go", "python"], &[], &refs));

    run(&fs, &[], &[]).unwrap();

    assert_eq!(fs.content(&copy("python", "py-naming.md")), None);
    assert_eq!(fs.content(&record_path()), Some(full_record(&["go"], &[])));
}

#[test]
fn non_utf8_copy_is_refused_before_any_write() {
    let fs = MemFs::installed(&["go"]);
    fs.insert(&source("go", "go-testing.md"), "# testing\n");
    fs.insert_bytes(&copy("go", "go-naming.md"), &[0xff, 0xfe]);

    let err = run(&fs, &[], &[]).unwrap_err();

    assert_eq!(
        err,
        format!(
            "{} is not valid UTF-8 — fix its encoding or remove it, then re-run",
            copy("go", "go-naming.md")
        )
    );
    assert_eq!(fs.mutation_count(), 0);
}

#[test]
fn nothing_installed_is_an_error_and_writes_nothing() {
    let fs = MemFs::with_sources();
    assert!(run(&fs, &[], &[]).is_err());
    assert_eq!(fs.mutation_count(), 0);
}

#[test]
fn a_backup_takes_the_next_name_when_the_first_ones_are_taken() {
    let fs = MemFs::installed(&["go"]);
    let naming = copy("go", "go-naming.md");
    let first = format!("{naming}.bak-{TS}");
    fs.insert(&naming, "locally edited\n");
    fs.insert(&first, "older\n");
    fs.insert(&format!("{first}-2"), "old\n");

    let report = run(&fs, &[], &[]).unwrap();

    assert!(report
        .render()
        .contains(&format!("synced: {naming} (backup: {first}-3)\n")));
    assert_eq!(fs.content(&first).as_deref(), Some("older\n"));
    assert_eq!(fs.content(&format!("{first}-2")).as_deref(), Some("old\n"));
    assert_eq!(
        fs.content(&format!("{first}-3")).as_deref(),
        Some("locally edited\n")
    );
}

#[test]
fn a_rule_without_a_free_backup_name_is_not_changed() {
    let fs = MemFs::installed(&["go"]);
    let naming = copy("go", "go-naming.md");
    let first = format!("{naming}.bak-{TS}");
    fs.insert(&naming, "locally edited\n");
    fs.insert(&first, "old\n");
    for n in 2..=99 {
        fs.insert(&format!("{first}-{n}"), "old\n");
    }
    let last = format!("(backup: {first}-100)\n");
    assert!(run(&fs, &[], &[]).unwrap().render().contains(&last));
    fs.insert(&naming, "locally edited\n");
    let before = fs.mutation_count();

    let err = run(&fs, &[], &[]).unwrap_err();

    assert!(err.contains(&first), "{err}");
    assert_eq!(fs.mutation_count(), before);
}

struct OnDisk {
    tmp: tempfile::TempDir,
}

impl OnDisk {
    fn with_source(file: &str) -> Self {
        let disk = OnDisk {
            tmp: tempfile::TempDir::new().unwrap(),
        };
        for dir in ["plugin/rules/code-style/base", "project", "outside"] {
            std::fs::create_dir_all(disk.at(dir)).unwrap();
        }
        let source = disk.at("plugin/rules/code-style/lang/go");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join(file), "new\n").unwrap();
        std::fs::create_dir_all(disk.copy(file).parent().unwrap()).unwrap();
        std::fs::write(disk.copy(file), "locally edited\n").unwrap();
        disk
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.tmp.path().join(rel)
    }

    fn copy(&self, file: &str) -> PathBuf {
        self.at("project/.claude/rules/atelier/code-style/go")
            .join(file)
    }

    fn update(&self) -> Result<ApplyReport, String> {
        let deps = CodeStyleDeps {
            fs: &create_artifact_fs(),
            clock: &FixedClock,
        };
        let paths = CodeStylePaths {
            source: PluginSource::Folder(self.at("plugin").to_str().unwrap().to_string()),
            project_dir: self.at("project").to_str().unwrap().to_string(),
        };
        update::run(&deps, &paths, &select(&[], &[]))
    }
}

#[test]
fn a_backup_is_a_new_file_whatever_has_its_name() {
    let read = |path: &Path| std::fs::read_to_string(path).unwrap();
    for taken in ["nothing", "file", "link", "broken link", "folder"] {
        let disk = OnDisk::with_source("a.md");
        let first = disk.copy(&format!("a.md.bak-{TS}"));
        let target = disk.at("outside/target");
        match taken {
            "nothing" => {}
            "file" => std::fs::write(&first, "old\n").unwrap(),
            "link" => {
                std::fs::write(&target, "old\n").unwrap();
                symlink(&target, &first).unwrap();
            }
            "broken link" => symlink(&target, &first).unwrap(),
            _ => std::fs::create_dir(&first).unwrap(),
        }

        let report = disk.update().unwrap();

        let backup = match taken {
            "nothing" => first.clone(),
            _ => disk.copy(&format!("a.md.bak-{TS}-2")),
        };
        let line = format!("(backup: {})\n", backup.display());
        assert!(report.render().contains(&line), "{taken}: {report:?}");
        assert_eq!(read(&backup), "locally edited\n", "{taken}");
        assert_eq!(read(&disk.copy("a.md")), "new\n", "{taken}");
        let is_link = first.is_symlink();
        match taken {
            "nothing" => {}
            "file" => assert_eq!(read(&first), "old\n"),
            "link" => assert!(is_link && read(&target) == "old\n"),
            "broken link" => assert!(is_link && !target.exists()),
            _ => assert_eq!(std::fs::read_dir(&first).unwrap().count(), 0),
        }
    }
}

#[test]
fn a_rule_whose_backup_cannot_be_written_is_not_changed() {
    let too_long_with_a_suffix = format!("{}.md", "a".repeat(245));
    let disk = OnDisk::with_source(&too_long_with_a_suffix);

    let err = disk.update().unwrap_err();

    assert!(err.contains(&format!(".bak-{TS}")), "{err}");
    let copy = std::fs::read_to_string(disk.copy(&too_long_with_a_suffix)).unwrap();
    assert_eq!(copy, "locally edited\n");
}

#[test]
fn a_file_already_in_the_place_of_a_new_rule_is_backed_up() {
    type Command = fn(&MemFs) -> Result<ApplyReport, String>;
    let commands: [(&str, Command); 3] = [
        ("update", |fs| run(fs, &[], &[])),
        ("install", |fs| {
            install::run(&deps(fs, &FixedClock), &paths(), &select(&["go"], &[]))
        }),
        ("restore", |fs| {
            let rules = ["go/go-naming.md".to_string()];
            restore::run(&deps(fs, &FixedClock), &paths(), &rules)
        }),
    ];
    for (name, command) in commands {
        let naming = copy("go", "go-naming.md");
        let with_file = |bytes: &[u8]| {
            let fs = MemFs::installed(&["go"]);
            let rules = ["base/cohesion.md", "base/comments.md", "go/go-errors.md"];
            fs.insert(&record_path(), &record_json(&["go"], &[], &rules));
            fs.insert_bytes(&naming, bytes);
            fs.unlisted.borrow_mut().insert(naming.clone());
            fs
        };

        let fs = with_file(b"mine\n");
        let report = command(&fs).unwrap().render();
        let backup = format!("{naming}.bak-{TS}");
        let line = format!("synced: {naming} (backup: {backup})\n");
        assert!(report.contains(&line), "{name}: {report}");
        assert_eq!(fs.content(&backup).as_deref(), Some("mine\n"), "{name}");
        assert_eq!(fs.content(&naming), Some(body("go", "go-naming.md")));

        let fs = with_file(&[0xff]);
        let err = command(&fs).unwrap_err();
        assert!(err.contains("is not valid UTF-8"), "{name}: {err}");
        assert_eq!(fs.mutation_count(), 0, "{name}");
    }
}
