use atelier::status::core::claude_cli::{ListError, PluginList};
use atelier::status::core::old_plugin::{
    InstalledPlugin, OldPluginCheck, OldPluginStatus, Scope, UnverifiedReason,
};
use serde_json::{json, Value};
use std::time::Duration;

struct MemPluginList(Result<Vec<u8>, ListError>);

impl PluginList for MemPluginList {
    fn read(&self) -> Result<Vec<u8>, ListError> {
        self.0.clone()
    }
}

fn check_output(output: &[u8]) -> OldPluginStatus {
    OldPluginCheck::new(&MemPluginList(Ok(output.to_vec()))).run()
}

fn check(plugins: Value) -> OldPluginStatus {
    check_output(plugins.to_string().as_bytes())
}

fn atelier(version: &str, scope: &str) -> Value {
    json!({
        "id": "atelier@kys-claude-plugin",
        "version": version,
        "scope": scope,
        "someFutureField": {"nested": true},
    })
}

fn installed(version: &str, scope: Scope) -> InstalledPlugin {
    InstalledPlugin {
        scope,
        version: version.to_string(),
        project_path: None,
    }
}

fn unreadable(version: &str) -> OldPluginStatus {
    OldPluginStatus::Unverified(UnverifiedReason::UnreadableVersion(version.to_string()))
}

const UNRECOGNIZED: OldPluginStatus =
    OldPluginStatus::Unverified(UnverifiedReason::UnrecognizedOutput);

#[test]
fn a_list_without_the_plugin_is_not_installed() {
    assert_eq!(check(json!([])), OldPluginStatus::NotInstalled);
    assert_eq!(
        check(json!([
            {"id": "atelier@another-marketplace", "version": "0.1.0", "scope": "user", "enabled": true},
            {"id": "other@kys-claude-plugin", "version": 7},
        ])),
        OldPluginStatus::NotInstalled
    );
}

#[test]
fn versions_from_the_minimum_up_are_up_to_date() {
    for version in ["0.68.1", "0.68.1+build", "0.68.2-rc.1", "0.100.0", "1.0.0"] {
        assert_eq!(
            check(json!([atelier(version, "user")])),
            OldPluginStatus::UpToDate,
            "{version}"
        );
    }
}

#[test]
fn versions_below_the_minimum_are_outdated() {
    for version in ["0.68.0", "0.68.1-rc.1", "0.9.0", "0.68.0+build"] {
        assert_eq!(
            check(json!([atelier(version, "user")])),
            OldPluginStatus::Outdated(vec![installed(version, Scope::User)]),
            "{version}"
        );
    }
}

#[test]
fn every_scope_is_judged_and_only_old_ones_are_listed() {
    assert_eq!(
        check(json!([
            atelier("0.67.0", "user"),
            atelier("0.68.1", "project"),
            atelier("0.68.0", "local"),
            atelier("0.1.0", "managed"),
        ])),
        OldPluginStatus::Outdated(vec![
            installed("0.67.0", Scope::User),
            installed("0.68.0", Scope::Local),
            installed("0.1.0", Scope::Managed),
        ])
    );
}

fn atelier_in(version: &str, scope: &str, path: Value) -> Value {
    let mut plugin = atelier(version, scope);
    plugin["projectPath"] = path;
    plugin
}

#[test]
fn project_and_local_entries_keep_the_folder_they_belong_to() {
    assert_eq!(
        check(json!([
            atelier_in("0.68.0", "project", json!("/work/a")),
            atelier_in("0.68.0", "project", json!("/work/b")),
            atelier_in("0.67.0", "local", json!("/work/a")),
        ])),
        OldPluginStatus::Outdated(vec![
            InstalledPlugin {
                project_path: Some("/work/a".to_string()),
                ..installed("0.68.0", Scope::Project)
            },
            InstalledPlugin {
                project_path: Some("/work/b".to_string()),
                ..installed("0.68.0", Scope::Project)
            },
            InstalledPlugin {
                project_path: Some("/work/a".to_string()),
                ..installed("0.67.0", Scope::Local)
            },
        ])
    );
}

#[test]
fn a_path_that_cannot_locate_the_project_does_not_hide_an_old_version() {
    for path in [json!(null), json!(7), json!(""), json!("relative/dir")] {
        assert_eq!(
            check(json!([atelier_in("0.68.0", "project", path)])),
            OldPluginStatus::Outdated(vec![installed("0.68.0", Scope::Project)])
        );
    }
}

#[test]
fn a_path_on_a_scope_without_a_folder_is_ignored() {
    for (name, scope) in [("user", Scope::User), ("managed", Scope::Managed)] {
        assert_eq!(
            check(json!([atelier_in("0.68.0", name, json!("/work/a"))])),
            OldPluginStatus::Outdated(vec![installed("0.68.0", scope)])
        );
    }
}

#[test]
fn an_unreadable_version_is_unverified_even_beside_a_current_one() {
    assert_eq!(
        check(json!([
            atelier("0.68.1", "user"),
            atelier("unknown", "project"),
        ])),
        unreadable("unknown")
    );
}

#[test]
fn a_missing_or_non_text_version_is_unverified() {
    for version in [json!(null), json!(68)] {
        let mut plugin = atelier("0.68.1", "user");
        plugin["version"] = version.clone();
        assert_eq!(check(json!([plugin])), unreadable(&version.to_string()));
    }
    let mut plugin = atelier("0.68.1", "user");
    plugin.as_object_mut().unwrap().shift_remove("version");
    assert_eq!(check(json!([plugin])), unreadable("null"));
}

#[test]
fn a_certain_old_version_outranks_entries_that_cannot_be_read() {
    let old = atelier("0.68.0", "user");
    let expected = OldPluginStatus::Outdated(vec![installed("0.68.0", Scope::User)]);
    for other in [
        atelier("unknown", "project"),
        atelier("0.68.0", "galaxy"),
        json!({"name": "no id"}),
    ] {
        assert_eq!(check(json!([old, other])), expected);
        assert_eq!(check(json!([other, old])), expected);
    }
}

#[test]
fn output_of_another_shape_is_unrecognized() {
    for output in ["", "No plugins installed.", "{}", "null", "[", "[] []"] {
        assert_eq!(check_output(output.as_bytes()), UNRECOGNIZED, "{output:?}");
    }
    assert_eq!(check_output(b"[\"\xff\"]"), UNRECOGNIZED);
    assert_eq!(check(json!(["atelier"])), UNRECOGNIZED);
    assert_eq!(check(json!([{"name": "no id"}])), UNRECOGNIZED);
    assert_eq!(check(json!([atelier("0.68.1", "galaxy")])), UNRECOGNIZED);
    assert_eq!(
        check(json!([{"id": "atelier@kys-claude-plugin", "version": "0.68.1"}])),
        UNRECOGNIZED
    );
}

#[test]
fn list_failures_keep_their_reason() {
    for error in [
        ListError::ClaudeNotFound,
        ListError::Failed(Some(3)),
        ListError::Failed(None),
        ListError::TimedOut(Duration::from_secs(5)),
        ListError::Io("permission denied".to_string()),
    ] {
        assert_eq!(
            OldPluginCheck::new(&MemPluginList(Err(error.clone()))).run(),
            OldPluginStatus::Unverified(UnverifiedReason::List(error))
        );
    }
}
