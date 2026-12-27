//! The scripts of the 0.68.1 plugin, run over a newer CLI.

mod install_fake_release;

use install_fake_release::{fake_atelier, write_executable};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const SCRIPTS: [(&str, &str); 2] = [
    (
        "scripts/ensure-binary.sh",
        "3638e18cec03ddab3c3442a79df5ae489ab041177351bcea9d68ecf3c48987d5",
    ),
    (
        "hooks/check-cli-version.sh",
        "cca51ad25027de676541df0cddda33e71e301eca1f87afadeb818bcd0bd79bed",
    ),
];

struct OldPlugin {
    tmp: tempfile::TempDir,
}

impl OldPlugin {
    fn with_installed(version: &str) -> Self {
        let tmp = tempfile::TempDir::new().unwrap();
        for dir in [
            "scripts",
            "hooks",
            ".claude-plugin",
            "bin",
            "home/.local/bin",
        ] {
            fs::create_dir_all(tmp.path().join(dir)).unwrap();
        }
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        for (script, _) in SCRIPTS {
            fs::copy(assets.join(script), tmp.path().join(script)).unwrap();
        }
        fs::write(
            tmp.path().join(".claude-plugin/plugin.json"),
            r#"{"name": "atelier", "version": "0.68.1"}"#,
        )
        .unwrap();
        let plugin = Self { tmp };
        write_executable(
            &plugin.path("bin/cargo"),
            "#!/bin/sh\n>\"${0%/*}/../built\"\nexit 1\n",
        );
        write_executable(
            &plugin.path("home/.local/bin/atelier"),
            &fake_atelier(version),
        );
        plugin
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.tmp.path().join(name)
    }

    fn run(&self, script: &str, install_dir_on_path: bool) -> Output {
        let mut path = format!("{}:/usr/bin:/bin", self.path("bin").display());
        if install_dir_on_path {
            path = format!("{}:{path}", self.path("home/.local/bin").display());
        }
        Command::new("bash")
            .arg(self.path(script))
            .env_clear()
            .env("HOME", self.path("home"))
            .env("PATH", path)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }
}

#[test]
fn the_scripts_are_the_ones_released_in_0_68_1() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    for (script, hash) in SCRIPTS {
        let actual = Sha256::digest(fs::read(assets.join(script)).unwrap());
        assert_eq!(
            format!("{actual:x}"),
            hash,
            "{script} changed: keep a copy of the released one for these tests"
        );
    }
}

#[test]
fn a_newer_cli_is_neither_overwritten_nor_reported_as_old() {
    for version in ["1.0.0", "1.0.0-rc.1"] {
        for install_dir_on_path in [true, false] {
            let plugin = OldPlugin::with_installed(version);
            let ensured = plugin.run("scripts/ensure-binary.sh", install_dir_on_path);
            assert!(ensured.status.success(), "{ensured:?}");
            assert!(String::from_utf8(ensured.stdout)
                .unwrap()
                .contains(&format!("up to date (v{version})")));

            let checked = plugin.run("hooks/check-cli-version.sh", install_dir_on_path);
            assert!(checked.status.success(), "{checked:?}");
            assert!(checked.stdout.is_empty(), "{checked:?}");

            assert!(!plugin.path("built").exists());
            assert_eq!(
                fs::read_to_string(plugin.path("home/.local/bin/atelier")).unwrap(),
                fake_atelier(version)
            );
        }
    }
}

#[test]
fn an_older_cli_would_be_rebuilt() {
    let plugin = OldPlugin::with_installed("0.68.0");
    let ensured = plugin.run("scripts/ensure-binary.sh", false);
    assert!(!ensured.status.success());
    assert!(plugin.path("built").exists());
}
