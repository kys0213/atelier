mod drift_mocks;

use assert_cmd::Command;
use atelier::drift::core::types::{
    POLICY_RULES, TEMPLATE_CLAUDE_MD_REL, TEMPLATE_POLICY_RULES_DIR_REL,
};
use drift_mocks::{block, USER_RULE_BODY};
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
    fn new(tpl_body: &str) -> Self {
        let fx = Fixture {
            tmp: tempfile::TempDir::new().unwrap(),
        };
        write(
            &fx.at(&format!("plugin/{TEMPLATE_CLAUDE_MD_REL}")),
            &block(tpl_body),
        );
        for name in POLICY_RULES {
            write(
                &fx.at(&format!("plugin/{TEMPLATE_POLICY_RULES_DIR_REL}/{name}")),
                USER_RULE_BODY,
            );
        }
        fx
    }

    fn at(&self, rel: &str) -> String {
        self.tmp.path().join(rel).to_str().unwrap().to_string()
    }

    fn plugin_root(&self) -> String {
        self.at("plugin")
    }

    fn claude_md(&self) -> String {
        self.at("home/.claude/CLAUDE.md")
    }

    fn user_rules_dir(&self) -> String {
        self.at("home/.claude/rules/atelier")
    }

    fn install(&self, claude_md_body: &str) {
        write(
            &self.claude_md(),
            &format!("# mine\n{}tail\n", block(claude_md_body)),
        );
        for name in POLICY_RULES {
            write(&format!("{}/{name}", self.user_rules_dir()), USER_RULE_BODY);
        }
    }

    fn path_flags(&self) -> [String; 6] {
        [
            "--plugin-root".into(),
            self.plugin_root(),
            "--claude-md".into(),
            self.claude_md(),
            "--user-rules-dir".into(),
            self.user_rules_dir(),
        ]
    }

    fn check(&self) -> Command {
        let mut cmd = atelier();
        cmd.args(["drift", "check"]).args(self.path_flags());
        cmd
    }

    fn sync(&self, target: &str) -> Command {
        let mut cmd = atelier();
        cmd.args(["drift", "sync", "--target", target])
            .args(self.path_flags());
        cmd
    }
}

#[test]
fn drift_bare_prints_help_and_exits_zero() {
    atelier()
        .arg("drift")
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

#[test]
fn drift_check_in_sync_exits_zero() {
    let fx = Fixture::new("shared body");
    fx.install("shared body");
    fx.check()
        .assert()
        .success()
        .stdout(predicate::str::contains("claude-md-coding-style-block=OK"))
        .stdout(predicate::str::contains(format!(
            "user-rules/{}=OK",
            POLICY_RULES[0]
        )))
        .stdout(predicate::str::contains(format!(
            "→ {} checked, 0 drifted, 0 new, 0 missing",
            1 + POLICY_RULES.len()
        )));
}

#[test]
fn drift_sync_user_rules_then_check_roundtrip() {
    let fx = Fixture::new("body");
    fx.install("body");
    write(
        &format!("{}/{}", fx.user_rules_dir(), POLICY_RULES[0]),
        "locally edited\n",
    );
    fx.sync("user-rules")
        .assert()
        .success()
        .stdout(predicate::str::contains("synced: "));
    fx.check().assert().success();
}

#[test]
fn drift_new_manifest_file_check_sync_roundtrip() {
    let fx = Fixture::new("body");
    fx.install("body");
    let added = POLICY_RULES[POLICY_RULES.len() - 1];
    let copy = format!("{}/{added}", fx.user_rules_dir());
    std::fs::remove_file(&copy).unwrap();

    fx.check()
        .assert()
        .code(1)
        .stdout(predicate::str::contains(format!("user-rules/{added}=NEW")));
    fx.sync("user-rules")
        .args(["--name", added])
        .assert()
        .success()
        .stdout(format!("installed: {copy}\n"));
    fx.check().assert().success();
}

#[test]
fn drift_check_drifted_is_a_finding_not_an_error() {
    let fx = Fixture::new("new body");
    fx.install("old body");
    fx.check().assert().code(1).stdout(predicate::str::contains(
        "claude-md-coding-style-block=DRIFTED",
    ));
}

/// The checks and statuses a script reads: `<check>=<STATUS>`, then the end of
/// the line or a space.
fn statuses(stdout: &[u8]) -> Vec<(String, String)> {
    std::str::from_utf8(stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(check, rest)| {
            let status = rest.split(' ').next().unwrap();
            (check.to_string(), status.to_string())
        })
        .collect()
}

#[test]
fn drift_check_prints_one_line_with_the_status_of_each_check() {
    let expected = |block: &str, rules: &[&str]| -> Vec<(String, String)> {
        let rules = POLICY_RULES.iter().zip(rules);
        std::iter::once((
            "claude-md-coding-style-block".to_string(),
            block.to_string(),
        ))
        .chain(rules.map(|(name, status)| (format!("user-rules/{name}"), status.to_string())))
        .collect()
    };
    let every = |status| vec![status; POLICY_RULES.len()];
    let rule = |fx: &Fixture, at: usize| format!("{}/{}", fx.user_rules_dir(), POLICY_RULES[at]);

    let fx = Fixture::new("body");
    let absent = fx.check().output().unwrap();
    assert_eq!(
        statuses(&absent.stdout),
        expected("NOT_INSTALLED", &every("NOT_INSTALLED"))
    );

    fx.install("body");
    let intact = fx.check().output().unwrap();
    assert_eq!(statuses(&intact.stdout), expected("OK", &every("OK")));

    fx.install("old body");
    write(&rule(&fx, 0), "changed");
    std::fs::remove_file(rule(&fx, 1)).unwrap();
    let mut rules = every("OK");
    rules[..2].copy_from_slice(&["DRIFTED", "NEW"]);
    let changed = fx.check().output().unwrap();
    assert_eq!(statuses(&changed.stdout), expected("DRIFTED", &rules));
}

#[test]
fn drift_check_keeps_each_check_on_one_line_when_a_path_has_a_line_break() {
    let fx = Fixture::new("body");
    let rules_dir = fx.at("rules\nfake=OK");
    let checked = atelier()
        .args(["drift", "check", "--plugin-root", &fx.plugin_root()])
        .args(["--claude-md", &fx.at("home\nfake=OK/CLAUDE.md")])
        .args(["--user-rules-dir", &rules_dir])
        .assert()
        .success();

    let stdout = &checked.get_output().stdout;
    let shown = std::str::from_utf8(stdout).unwrap();
    assert_eq!(shown.lines().count(), 2 + POLICY_RULES.len(), "{shown}");
    assert!(shown.contains(r"home\u{a}fake=OK/CLAUDE.md)"), "{shown}");
    assert!(shown.contains(r"rules\u{a}fake=OK/"), "{shown}");
}

#[test]
fn drift_sync_then_check_roundtrip_leaves_backup() {
    let fx = Fixture::new("new body");
    fx.install("old body");
    fx.sync("claude-md")
        .assert()
        .success()
        .stdout(predicate::str::contains("synced: coding-style block in"));
    fx.check().assert().success();

    let backups: Vec<_> = std::fs::read_dir(fx.at("home/.claude"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("CLAUDE.md.bak-")
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(
        std::fs::read_to_string(backups[0].path()).unwrap(),
        format!("# mine\n{}tail\n", block("old body"))
    );
}

#[test]
fn drift_sync_bad_target_is_clap_usage_error() {
    let fx = Fixture::new("body");
    atelier()
        .args([
            "drift",
            "sync",
            "--target",
            "bogus",
            "--plugin-root",
            &fx.plugin_root(),
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("invalid value"));
}

#[test]
fn drift_check_missing_plugin_source_exits_two() {
    let tmp = tempfile::TempDir::new().unwrap();
    atelier()
        .args([
            "drift",
            "check",
            "--plugin-root",
            tmp.path().to_str().unwrap(),
            "--claude-md",
            tmp.path().join("CLAUDE.md").to_str().unwrap(),
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains(
            "Error: plugin source file not found:",
        ));
}
