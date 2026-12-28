use assert_cmd::Command;

#[test]
fn the_first_line_of_the_version_is_the_name_and_the_version() {
    let output = Command::cargo_bin("atelier")
        .unwrap()
        .env_clear()
        .arg("--version")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().lines().next(),
        Some(concat!("atelier ", env!("CARGO_PKG_VERSION")))
    );
}
