mod drift_mocks;

use atelier::assets::source::PluginSource;
use atelier::drift::commands::{sync, DriftDeps};
use atelier::drift::core::artifact::create_artifact_fs;
use atelier::drift::core::types::{
    template_policy_rule_rel, DriftPaths, SyncTarget, BEGIN_MARKER, END_MARKER, POLICY_RULES,
    TEMPLATE_CLAUDE_MD_REL,
};
use drift_mocks::*;
use std::fs::Permissions;
use std::os::unix::fs::{symlink, PermissionsExt as _};
use std::path::Path;

fn run_named(fs: &MemFs, target: SyncTarget, name: Option<&str>) -> Result<String, String> {
    let clock = FixedClock;
    sync::run(&deps(fs, &clock), &paths(), target, name)
        .map(|reports| reports.iter().map(|r| r.render()).collect())
}

fn run(fs: &MemFs, target: SyncTarget) -> Result<String, String> {
    run_named(fs, target, None)
}

#[test]
fn sync_claude_md_replaces_block_and_preserves_user_lines() {
    let fs = MemFs::with_sources("new body");
    fs.insert(
        USER_CLAUDE_MD,
        &format!("# mine\n{}tail\n", block("old body")),
    );

    let line = run(&fs, SyncTarget::ClaudeMd).unwrap();
    let backup = format!("{USER_CLAUDE_MD}.bak-{TS}");
    assert_eq!(
        line,
        format!("synced: coding-style block in {USER_CLAUDE_MD} (backup: {backup})\n")
    );
    assert_eq!(
        fs.content(USER_CLAUDE_MD).unwrap(),
        format!("# mine\n{}tail\n", block("new body"))
    );
    assert_eq!(
        fs.writes.borrow()[0],
        (backup, format!("# mine\n{}tail\n", block("old body")))
    );
}

#[test]
fn resync_is_idempotent() {
    let fs = MemFs::with_sources("body");
    fs.insert(USER_CLAUDE_MD, &block("old"));

    run(&fs, SyncTarget::ClaudeMd).unwrap();
    let first = fs.content(USER_CLAUDE_MD).unwrap();
    run(&fs, SyncTarget::ClaudeMd).unwrap();
    assert_eq!(fs.content(USER_CLAUDE_MD).unwrap(), first);
}

#[test]
fn sync_user_rules_overwrites_every_copy_with_one_backup_timestamp() {
    let fs = MemFs::with_sources("body");
    fs.install_user_rule_copies();
    fs.insert(USER_RULE_COPY, "locally edited\n");

    let lines = run(&fs, SyncTarget::UserRules).unwrap();
    let expected: String = POLICY_RULES
        .iter()
        .map(|name| {
            let copy = user_rule_copy(name);
            format!("synced: {copy} (backup: {copy}.bak-{TS})\n")
        })
        .collect();
    assert_eq!(lines, expected);
    assert_eq!(fs.content(USER_RULE_COPY).unwrap(), USER_RULE_BODY);
    assert_eq!(
        fs.writes.borrow()[0],
        (
            format!("{USER_RULE_COPY}.bak-{TS}"),
            "locally edited\n".to_string()
        )
    );
}

#[test]
fn sync_user_rules_with_name_syncs_only_that_file() {
    let fs = MemFs::with_sources("body");
    fs.insert(USER_RULE_COPY, "locally edited\n");

    let line = run_named(&fs, SyncTarget::UserRules, Some(POLICY_RULES[0])).unwrap();
    assert_eq!(
        line,
        format!("synced: {USER_RULE_COPY} (backup: {USER_RULE_COPY}.bak-{TS})\n")
    );
    assert_eq!(fs.content(USER_RULE_COPY).unwrap(), USER_RULE_BODY);
    assert_eq!(fs.write_count(), 2);
}

#[test]
fn sync_named_new_file_installs_it_without_backup() {
    let fs = MemFs::with_sources("body");
    fs.install_user_rule_copies();
    let added = POLICY_RULES[POLICY_RULES.len() - 1];
    fs.files.borrow_mut().remove(&user_rule_copy(added));

    let line = run_named(&fs, SyncTarget::UserRules, Some(added)).unwrap();
    assert_eq!(line, format!("installed: {}\n", user_rule_copy(added)));
    assert_eq!(fs.content(&user_rule_copy(added)).unwrap(), USER_RULE_BODY);
    assert_eq!(fs.write_count(), 1);
}

#[test]
fn sync_scope_installs_new_files_and_overwrites_existing_ones() {
    let fs = MemFs::with_sources("body");
    fs.install_user_rule_copies();
    fs.insert(USER_RULE_COPY, "locally edited\n");
    let added = POLICY_RULES[POLICY_RULES.len() - 1];
    fs.files.borrow_mut().remove(&user_rule_copy(added));

    let lines = run(&fs, SyncTarget::UserRules).unwrap();
    let expected: String = POLICY_RULES
        .iter()
        .map(|name| {
            let copy = user_rule_copy(name);
            if *name == added {
                format!("installed: {copy}\n")
            } else {
                format!("synced: {copy} (backup: {copy}.bak-{TS})\n")
            }
        })
        .collect();
    assert_eq!(lines, expected);
    assert_eq!(fs.content(&user_rule_copy(added)).unwrap(), USER_RULE_BODY);
    assert_eq!(fs.content(USER_RULE_COPY).unwrap(), USER_RULE_BODY);
}

#[test]
fn refuses_named_file_when_scope_has_no_copies_with_zero_writes() {
    let fs = MemFs::with_sources("body");

    let err = run_named(&fs, SyncTarget::UserRules, Some(POLICY_RULES[0])).unwrap_err();
    assert_eq!(
        err,
        format!("not installed: {USER_RULE_COPY} — run /atelier:setup")
    );
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn refuses_unknown_user_rule_name_with_zero_writes() {
    let fs = MemFs::with_sources("body");
    fs.install_user_rule_copies();

    let err = run_named(&fs, SyncTarget::UserRules, Some("bogus.md")).unwrap_err();
    assert!(err.starts_with("unknown policy rule: bogus.md"));
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn refuses_name_on_non_policy_target_with_zero_writes() {
    let fs = MemFs::with_sources("body");
    fs.insert(USER_CLAUDE_MD, &block("body"));

    let err = run_named(&fs, SyncTarget::ClaudeMd, Some(POLICY_RULES[0])).unwrap_err();
    assert_eq!(err, "--name is only supported with --target user-rules");
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn refuses_user_rules_when_scope_has_no_copies_with_zero_writes() {
    let fs = MemFs::with_sources("body");

    let err = run(&fs, SyncTarget::UserRules).unwrap_err();
    assert_eq!(
        err,
        format!("not installed: {USER_RULE_COPY} — run /atelier:setup")
    );
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn non_utf8_user_rule_copy_blocks_whole_scope_with_zero_writes() {
    let fs = MemFs::with_sources("body");
    fs.install_user_rule_copies();
    fs.insert_bytes(USER_RULE_COPY, b"\xff\xfe not utf-8");

    let err = run(&fs, SyncTarget::UserRules).unwrap_err();
    assert_eq!(
        err,
        format!(
            "{USER_RULE_COPY} is not valid UTF-8 — fix encoding or run /atelier:setup to reinstall"
        )
    );
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn refuses_when_user_rule_source_missing_with_zero_writes() {
    let fs = MemFs::with_sources("body");
    fs.install_user_rule_copies();
    fs.files.borrow_mut().remove(TEMPLATE_USER_RULE);

    let err = run(&fs, SyncTarget::UserRules).unwrap_err();
    assert_eq!(
        err,
        format!("plugin source file not found: {TEMPLATE_USER_RULE}")
    );
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn refuses_when_claude_md_absent_with_zero_writes() {
    let fs = MemFs::with_sources("body");

    let err = run(&fs, SyncTarget::ClaudeMd).unwrap_err();
    assert_eq!(
        err,
        format!("coding-style block not installed in {USER_CLAUDE_MD} — run /atelier:setup")
    );
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn refuses_when_no_marker_with_zero_writes() {
    let fs = MemFs::with_sources("body");
    fs.insert(USER_CLAUDE_MD, "# my own file\n");

    let err = run(&fs, SyncTarget::ClaudeMd).unwrap_err();
    assert_eq!(
        err,
        format!("coding-style block not installed in {USER_CLAUDE_MD} — run /atelier:setup")
    );
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn refuses_when_one_marker_missing_with_zero_writes() {
    let fs = MemFs::with_sources("body");
    fs.insert(USER_CLAUDE_MD, &format!("{BEGIN_MARKER}\nbody\n"));

    let err = run(&fs, SyncTarget::ClaudeMd).unwrap_err();
    assert_eq!(
        err,
        format!(
            "broken coding-style block in {USER_CLAUDE_MD} (one marker missing) — run /atelier:setup to reinstall"
        )
    );
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn refuses_duplicated_markers_with_zero_writes() {
    let fs = MemFs::with_sources("body");
    fs.insert(
        USER_CLAUDE_MD,
        &format!("{BEGIN_MARKER}\n{BEGIN_MARKER}\nbody\n{END_MARKER}\n"),
    );

    let err = run(&fs, SyncTarget::ClaudeMd).unwrap_err();
    assert_eq!(
        err,
        format!(
            "broken coding-style block in {USER_CLAUDE_MD} (markers duplicated: begin=2, end=1) — run /atelier:setup to reinstall"
        )
    );
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn refuses_reversed_markers_with_zero_writes() {
    let fs = MemFs::with_sources("body");
    fs.insert(
        USER_CLAUDE_MD,
        &format!("{END_MARKER}\nbody\n{BEGIN_MARKER}\n"),
    );

    let err = run(&fs, SyncTarget::ClaudeMd).unwrap_err();
    assert_eq!(
        err,
        format!(
            "broken coding-style block in {USER_CLAUDE_MD} (markers out of order) — run /atelier:setup to reinstall"
        )
    );
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn refuses_when_plugin_source_missing_with_zero_writes() {
    let fs = MemFs::default();
    fs.insert(USER_CLAUDE_MD, &block("body"));

    let err = run(&fs, SyncTarget::ClaudeMd).unwrap_err();
    assert_eq!(
        err,
        format!("plugin source file not found: {TEMPLATE_CLAUDE_MD}")
    );
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn refuses_crlf_claude_md_with_zero_writes() {
    let fs = MemFs::with_sources("new body");
    fs.insert(
        USER_CLAUDE_MD,
        &format!("# mine\n{}tail\n", block("old body")).replace('\n', "\r\n"),
    );

    let err = run(&fs, SyncTarget::ClaudeMd).unwrap_err();
    assert_eq!(
        err,
        format!(
            "{USER_CLAUDE_MD} uses CRLF line endings — convert to LF or run /atelier:setup to reinstall"
        )
    );
    assert_eq!(fs.write_count(), 0);
}

#[test]
fn refuses_non_utf8_claude_md_with_zero_writes() {
    let fs = MemFs::with_sources("body");
    fs.insert_bytes(USER_CLAUDE_MD, b"\xff\xfe not utf-8");

    let err = run(&fs, SyncTarget::ClaudeMd).unwrap_err();
    assert_eq!(
        err,
        format!(
            "{USER_CLAUDE_MD} is not valid UTF-8 — fix encoding or run /atelier:setup to reinstall"
        )
    );
    assert_eq!(fs.write_count(), 0);
}

/// Files in a folder that is removed afterwards, with the clock standing still.
struct OnDisk {
    tmp: tempfile::TempDir,
    paths: DriftPaths,
}

impl OnDisk {
    fn with_each_source() -> [Self; 2] {
        let tmp = tempfile::TempDir::new().unwrap();
        let plugin = tmp.path().join("plugin").to_str().unwrap().to_string();
        let folder = PluginSource::Folder(plugin);
        let rule = template_policy_rule_rel(POLICY_RULES[0]);
        for (original, content) in [
            (folder.locate(TEMPLATE_CLAUDE_MD_REL), block("new")),
            (folder.locate(&rule), "new\n".to_string()),
        ] {
            std::fs::create_dir_all(Path::new(&original).parent().unwrap()).unwrap();
            std::fs::write(original, content).unwrap();
        }
        let other = tempfile::TempDir::new().unwrap();
        [(tmp, folder), (other, PluginSource::BuiltIn)].map(|(tmp, source)| Self::new(tmp, source))
    }

    fn new(tmp: tempfile::TempDir, source: PluginSource) -> Self {
        let at = |rel: &str| tmp.path().join(rel).to_str().unwrap().to_string();
        let paths = DriftPaths {
            source,
            claude_md: at("home/CLAUDE.md"),
            user_rules_dir: at("home/rules"),
        };
        let rule = POLICY_RULES[0];
        for (path, content) in [
            (paths.claude_md.clone(), block("old")),
            (paths.user_rule_copy(rule), "old\n".to_string()),
        ] {
            std::fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        OnDisk { tmp, paths }
    }

    fn targets(&self) -> [(SyncTarget, Option<&'static str>, String); 2] {
        let rule = POLICY_RULES[0];
        [
            (SyncTarget::ClaudeMd, None, self.paths.claude_md.clone()),
            (
                SyncTarget::UserRules,
                Some(rule),
                self.paths.user_rule_copy(rule),
            ),
        ]
    }

    fn sync(&self, target: SyncTarget, name: Option<&str>) -> Result<String, String> {
        let deps = DriftDeps {
            fs: &create_artifact_fs(),
            clock: &FixedClock,
        };
        let reports = sync::run(&deps, &self.paths, target, name)?;
        Ok(reports[0].backup.clone().unwrap())
    }
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn a_second_sync_in_the_same_second_keeps_the_first_backup() {
    for disk in OnDisk::with_each_source() {
        for (target, name, path) in disk.targets() {
            let old = read(&path);
            let first = disk.sync(target, name).unwrap();
            let synced = read(&path);
            let second = disk.sync(target, name).unwrap();
            assert_eq!(first, format!("{path}.bak-{TS}"));
            assert_ne!(first, second);
            assert_eq!((read(&first), read(&second)), (old, synced));
        }
    }
}

#[test]
fn what_already_has_the_name_of_a_backup_is_left_alone() {
    for disk in OnDisk::with_each_source() {
        let other = disk.tmp.path().join("other.md");
        std::fs::write(&other, "other\n").unwrap();
        let missing = disk.tmp.path().join("missing.md");
        for (target, name, path) in disk.targets() {
            let old = read(&path);
            let taken = ["", "-2", "-3"].map(|end| format!("{path}.bak-{TS}{end}"));
            std::fs::write(&taken[0], "mine\n").unwrap();
            symlink(&other, &taken[1]).unwrap();
            symlink(&missing, &taken[2]).unwrap();

            let backup = disk.sync(target, name).unwrap();

            assert_eq!(backup, format!("{path}.bak-{TS}-4"));
            assert_eq!(read(&backup), old);
            assert_eq!(read(&taken[0]), "mine\n");
            assert_eq!(read(&taken[1]), "other\n");
            assert!(!missing.exists());
        }
    }
}

#[test]
fn nothing_is_overwritten_when_every_name_of_a_backup_is_taken() {
    for disk in OnDisk::with_each_source() {
        for (target, name, path) in disk.targets() {
            let old = read(&path);
            let first = format!("{path}.bak-{TS}");
            let others = (2..=100).map(|n| format!("{first}-{n}"));
            for taken in others.chain([first.clone()]) {
                std::fs::write(taken, "mine\n").unwrap();
            }
            let error = disk.sync(target, name).unwrap_err();
            assert!(error.contains("no free name for a backup"), "{error}");
            assert_eq!(read(&path), old);
        }
    }
}

#[test]
fn a_backup_is_as_private_as_the_original() {
    for mode in [0o600, 0o400, 0o640, 0o644] {
        for disk in OnDisk::with_each_source() {
            for (target, name, path) in disk.targets() {
                // given
                std::fs::set_permissions(&path, Permissions::from_mode(mode)).unwrap();
                let is_writable = mode & 0o200 != 0;
                // when
                let synced = disk.sync(target, name);
                // then
                if is_writable {
                    assert!(synced.is_ok(), "{mode:o}: {synced:?}");
                }
                let backup = std::fs::metadata(format!("{path}.bak-{TS}")).unwrap();
                assert_eq!(backup.permissions().mode() & 0o7777, mode, "{path}");
            }
        }
    }
}
