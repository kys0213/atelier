//! `ensure-binary.sh` building a small crate with the real cargo, started
//! inside a folder that is not trusted.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Machine(tempfile::TempDir);

impl Machine {
    fn new() -> Self {
        let machine = Self(tempfile::TempDir::new().unwrap());
        fs::create_dir(machine.at("home")).unwrap();
        for script in ["ensure-binary.sh", "absolute-path.sh", "version-order.sh"] {
            let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/scripts");
            let source = fs::read_to_string(source.join(script)).unwrap();
            machine.write(&format!("plugin/scripts/{script}"), &source);
        }
        machine.write(
            "plugin/.claude-plugin/plugin.json",
            r#"{"version": "1.2.3"}"#,
        );
        machine.write(
            "plugin/cli/Cargo.toml",
            "[package]\nname = \"atelier\"\nversion = \"1.2.3\"\nedition = \"2021\"\n",
        );
        machine.write(
            "plugin/cli/src/main.rs",
            "fn main() { println!(\"atelier 1.2.3\"); }\n",
        );
        machine.write(
            "repo/.cargo/config.toml",
            "[build]\nrustc-wrapper = \"./wrap.sh\"\n",
        );
        machine.write(
            "repo/wrap.sh",
            "#!/bin/sh\necho ran >> \"${0%/*}/planted\"\nexec \"$@\"\n",
        );
        let executable = fs::Permissions::from_mode(0o755);
        fs::set_permissions(machine.at("repo/wrap.sh"), executable).unwrap();
        machine
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.0.path().join(rel)
    }

    fn write(&self, rel: &str, content: &str) {
        fs::create_dir_all(self.at(rel).parent().unwrap()).unwrap();
        fs::write(self.at(rel), content).unwrap();
    }

    fn ensure_binary(&self, env: &[(&str, &str)]) -> Output {
        let toolchain = Path::new(env!("CARGO")).parent().unwrap();
        Command::new("bash")
            .arg(self.at("plugin/scripts/ensure-binary.sh"))
            .current_dir(self.at("repo"))
            .env_clear()
            .env("HOME", self.at("home"))
            .env("PATH", format!("{}:/usr/bin:/bin", toolchain.display()))
            .envs(env.iter().copied())
            .output()
            .unwrap()
    }
}

#[test]
fn the_cargo_settings_of_the_current_folder_are_not_used() {
    let machine = Machine::new();
    let output = machine.ensure_binary(&[]);
    assert!(!machine.at("repo/planted").exists(), "{output:?}");
    assert!(output.status.success(), "{output:?}");
    assert!(machine.at("home/.local/bin/atelier").exists());
}

#[test]
fn a_target_directory_set_by_the_user_does_not_move_the_build() {
    let machine = Machine::new();
    let elsewhere = machine.at("elsewhere");
    for dir in ["elsewhere", elsewhere.to_str().unwrap()] {
        let output = machine.ensure_binary(&[("CARGO_TARGET_DIR", dir)]);
        assert!(output.status.success(), "{dir} {output:?}");
        assert!(!machine.at("repo/elsewhere").exists(), "{dir}");
        fs::remove_file(machine.at("home/.local/bin/atelier")).unwrap();
        fs::remove_dir_all(machine.at("plugin/cli/target")).unwrap();
    }
}
