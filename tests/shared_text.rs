use atelier::shared::text::{cut, escape_json, escape_unprintable, is_unprintable};
use regex::Regex;

#[test]
fn text_of_others_cannot_move_the_cursor_or_reorder_the_line() {
    let text = "a\u{1b}[2J\r\nb\u{202e}c\u{2066}한글";
    assert_eq!(
        escape_unprintable(text),
        "a\\u{1b}[2J\\u{d}\\u{a}b\\u{202e}c\\u{2066}한글"
    );
    assert!(text.contains(is_unprintable));
    assert!(!escape_unprintable(text).contains(is_unprintable));
}

#[test]
fn json_text_shows_no_hidden_character_and_keeps_its_meaning() {
    let hidden = Regex::new(
        r"[\p{Cc}\p{Default_Ignorable_Code_Point}\p{Bidi_Control}\p{Zl}\p{Zp}\x{FFF9}-\x{FFFB}]",
    )
    .unwrap();
    for c in '\0'..=char::MAX {
        let text = format!("a{c}\\");
        let json = escape_json(&serde_json::to_string(&text).unwrap());
        assert_eq!(json.contains(c), !hidden.is_match(&text), "{c:?}");
        assert!(!hidden.is_match(&json), "{c:?}");
        assert_eq!(serde_json::from_str::<String>(&json).unwrap(), text);
    }
}

#[test]
fn text_is_cut_by_characters() {
    assert_eq!(cut("가나다", 3), None);
    assert_eq!(cut("가나다", 2), Some("가나"));
    assert_eq!(cut("👩\u{200d}👧", 2), Some("👩\u{200d}"));
    assert_eq!(cut("", 0), None);
}
