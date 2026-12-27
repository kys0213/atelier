use atelier::status::core::semver::{InvalidVersion, Version};

fn version(text: &str) -> Version {
    text.parse()
        .unwrap_or_else(|_| panic!("`{text}` should be a valid version"))
}

#[test]
fn every_pair_in_the_shared_table_is_ordered() {
    let table = include_str!("fixtures/semver-order.tsv");
    assert!(!table.is_empty());
    for line in table.lines() {
        let (lower, higher) = line.split_once('\t').expect("two columns");
        assert!(version(lower) < version(higher), "{lower} < {higher}");
        assert!(version(higher) > version(lower), "{higher} > {lower}");
    }
}

#[test]
fn build_metadata_does_not_affect_equality() {
    assert_eq!(version("0.68.1+build.007"), version("0.68.1"));
    assert_eq!(version("1.0.0-rc.1+a"), version("1.0.0-rc.1+b-c"));
}

#[test]
fn malformed_versions_are_rejected() {
    for text in [
        "",
        "unknown",
        "1",
        "1.0",
        "1.0.0.0",
        "1..0",
        "v1.0.0",
        " 1.0.0",
        "1.0.0\n",
        "01.0.0",
        "1.00.0",
        "1.0.0-01",
        "1.0.0-rc.01",
        "1.0.0-",
        "1.0.0-rc..1",
        "1.0.0-rc_1",
        "1.0.0+",
        "1.0.0+a..b",
        "1.0.0+a+b",
        "-1.0.0",
        "1.0.0-é",
        "١.0.0",
    ] {
        assert_eq!(text.parse::<Version>(), Err(InvalidVersion), "{text:?}");
    }
}

#[test]
fn a_zero_led_identifier_with_a_letter_or_hyphen_is_valid() {
    version("1.0.0-01a");
    version("1.0.0-0-1");
    version("1.0.0-0");
}
