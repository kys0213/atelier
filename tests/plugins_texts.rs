//! The skills that are only in an installation of `atelier plugins` name what
//! the CLI has.

use atelier::assets::{content, ASSETS};
use atelier::plugins::core::item::Item;
use std::collections::BTreeSet;

#[test]
fn the_setup_skill_lists_every_item() {
    let skill = content("install/claude-code/skills/setup/SKILL.md").unwrap();
    let rows = skill.lines().filter(|line| line.starts_with("| `"));
    let listed: Vec<&str> = rows.filter_map(|row| row.split('`').nth(1)).collect();
    assert_eq!(listed, Item::ALL.map(Item::name));
}

#[test]
fn the_code_style_skill_lists_every_language_and_kind_of_app() {
    let skill = content("install/claude-code/skills/code-style/SKILL.md").unwrap();
    let rules = ASSETS.iter().filter_map(|asset| {
        let rest = asset.path.strip_prefix("rules/code-style/")?;
        rest.rsplit_once('/').map(|(group, _)| group)
    });
    let groups: BTreeSet<&str> = rules.collect();
    for group in groups {
        let name = group.rsplit('/').next().unwrap();
        assert!(skill.contains(&format!("`{name}")), "{group}");
    }
}
