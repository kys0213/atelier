//! Set `PLUGIN_TEST_CLAUDE` to the path of `claude` to let it judge the built-in
//! plugin too.

use atelier::assets::ASSETS;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");

fn files_below(dir: &Path, rel: &str, found: &mut BTreeMap<String, String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        let rel = format!("{rel}{name}");
        if entry.path().is_dir() {
            files_below(&entry.path(), &format!("{rel}/"), found);
        } else {
            found.insert(rel, std::fs::read_to_string(entry.path()).unwrap());
        }
    }
}

fn write_to(root: &Path) {
    for asset in ASSETS {
        let path = root.join(asset.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, asset.content).unwrap();
    }
}

#[test]
fn has_every_file_a_plugin_user_gets_as_it_is_in_the_repository() {
    let mut expected = BTreeMap::new();
    for part in [
        ".claude-plugin/plugin.json",
        "commands",
        "hooks",
        "install",
        "output-styles",
        "rules",
        "scripts",
        "skills",
        "templates",
    ] {
        let path = Path::new(SOURCE).join(part);
        if path.is_file() {
            expected.insert(part.to_string(), std::fs::read_to_string(path).unwrap());
        } else {
            files_below(&path, &format!("{part}/"), &mut expected);
        }
    }
    expected.retain(|path, _| !path.ends_with(".DS_Store"));

    let built_in: BTreeMap<String, String> = ASSETS
        .iter()
        .map(|asset| (asset.path.to_string(), asset.content.to_string()))
        .collect();

    let names = |files: &BTreeMap<String, String>| files.keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&built_in), names(&expected));
    assert!(built_in == expected, "a file differs from the repository");
}

#[test]
fn are_in_the_same_order_on_every_platform() {
    assert!(ASSETS.is_sorted_by(|a, b| a.path < b.path));
}

#[test]
fn claude_code_accepts_the_folder_made_from_the_binary() {
    let Some(claude) = std::env::var_os("PLUGIN_TEST_CLAUDE") else {
        eprintln!("skipped: PLUGIN_TEST_CLAUDE is not set");
        return;
    };
    let tmp = tempfile::TempDir::new().unwrap();
    let plugin = tmp.path().join("atelier");
    let home = tmp.path().join("home");
    std::fs::create_dir(&home).unwrap();
    write_to(&plugin);

    let output = Command::new(claude)
        .args(["plugin", "validate"])
        .arg(&plugin)
        .env("HOME", &home)
        .env_remove("CLAUDE_CONFIG_DIR")
        .env("DISABLE_AUTOUPDATER", "1")
        .current_dir(&home)
        .output()
        .unwrap();

    let told = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{told}{errors}");
}
