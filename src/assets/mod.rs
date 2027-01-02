//! What coding agents read, built into the binary so that it always has the
//! version of the CLI.

pub mod shared_rules;
pub mod source;

pub struct Asset {
    /// Relative to the plugin root, with `/` between folders.
    pub path: &'static str,
    pub content: &'static str,
}

/// Sorted by path.
pub const ASSETS: &[Asset] = include!(concat!(env!("OUT_DIR"), "/assets.rs"));

pub fn content(path: &str) -> Option<&'static str> {
    ASSETS
        .iter()
        .find(|asset| asset.path == path)
        .map(|asset| asset.content)
}
