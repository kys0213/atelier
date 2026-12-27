use atelier::shared::text::{escape_unprintable, is_unprintable};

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
