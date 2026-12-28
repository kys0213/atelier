//! Shows and shortens text from outside this program.

use regex::{Captures, Regex};
use std::sync::LazyLock;

/// Characters that a reader cannot see or that reorder what is around them,
/// apart from those below U+0020.
static HIDDEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\x7F-\x{9F}\p{Default_Ignorable_Code_Point}\p{Zl}\p{Zp}\x{FFF9}-\x{FFFB}]")
        .expect("valid pattern")
});

/// Control characters, plus the line separators and bidirectional marks that
/// make a terminal show text in another order.
pub fn is_unprintable(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Writes unprintable characters as `\u{…}`.
pub fn escape_unprintable(text: &str) -> String {
    text.chars()
        .map(|c| {
            if is_unprintable(c) {
                c.escape_unicode().to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// Writes hidden characters in a JSON document as `\uXXXX`, which means the
/// same. They can only be inside its strings.
pub fn escape_json(document: &str) -> String {
    let escape = |found: &Captures| {
        let mut units = [0; 2];
        let hidden = found[0]
            .chars()
            .flat_map(|c| c.encode_utf16(&mut units).to_vec());
        hidden
            .map(|unit| format!("\\u{unit:04x}"))
            .collect::<String>()
    };
    HIDDEN.replace_all(document, escape).into_owned()
}

/// A JSON string without hidden characters.
pub fn quote(text: &str) -> String {
    escape_json(&serde_json::Value::from(text).to_string())
}

/// The first `limit` characters of a longer text.
pub fn cut(text: &str, limit: usize) -> Option<&str> {
    text.char_indices().nth(limit).map(|(end, _)| &text[..end])
}

pub fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}
