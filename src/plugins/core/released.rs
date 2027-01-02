//! The rules that atelier has written for users so far.

use sha2::{Digest, Sha256};

/// A name and a digest on each line.
const RELEASED: &str = include_str!("released.txt");

/// The name of the block in `CLAUDE.md`.
pub const BLOCK: &str = "CLAUDE.md";

pub fn digest(content: &str) -> String {
    format!("{:x}", Sha256::digest(content))
}

pub fn is_released(name: &str, content: &str) -> bool {
    let digest = digest(content);
    RELEASED
        .lines()
        .filter_map(|line| line.split_once(' '))
        .any(|(own, released)| own == name && released == digest)
}

/// Who wrote a text that is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// What this binary writes.
    Current,
    /// What another version wrote.
    Old,
    User,
}

pub fn origin(name: &str, found: &str, current: &str, recorded: Option<&str>) -> Origin {
    if found == current {
        Origin::Current
    } else if recorded == Some(digest(found).as_str()) || is_released(name, found) {
        Origin::Old
    } else {
        Origin::User
    }
}
