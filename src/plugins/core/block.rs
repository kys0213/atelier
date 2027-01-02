//! The block of rules in `CLAUDE.md`.

use crate::assets;
use crate::drift::core::types::{scan_markers, TEMPLATE_CLAUDE_MD_REL};

/// The text between what the user wrote, with both markers and without the line
/// break at its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block<'a> {
    before: &'a str,
    pub text: &'a str,
    after: &'a str,
}

pub fn template() -> &'static str {
    let template = assets::content(TEMPLATE_CLAUDE_MD_REL).expect("the rules are built in");
    template.trim_end_matches('\n')
}

/// `None` when there is no marker. An error tells why the file cannot be
/// changed without loss.
pub fn find(content: &str) -> Result<Option<Block<'_>>, &'static str> {
    let lines: Vec<&str> = content.lines().collect();
    let scan = scan_markers(&lines);
    let (begin, end) = match (scan.begin, scan.end) {
        (None, None) => return Ok(None),
        (Some(begin), Some(end)) => (begin, end),
        _ => return Err("규칙 블록의 시작과 끝 표시 가운데 하나가 없습니다"),
    };
    if scan.begin_count != 1 || scan.end_count != 1 {
        return Err("규칙 블록의 표시가 둘 이상입니다");
    }
    if begin > end {
        return Err("규칙 블록의 시작과 끝 표시가 뒤바뀌었습니다");
    }
    refuse_crlf(content)?;
    let lines = content.split_inclusive('\n');
    let length = |count: usize| lines.clone().take(count).map(str::len).sum::<usize>();
    let (start, stop) = (length(begin), length(end + 1));
    let text = content[start..stop].trim_end_matches('\n');
    Ok(Some(Block {
        before: &content[..start],
        text,
        after: &content[start + text.len()..],
    }))
}

fn refuse_crlf(content: &str) -> Result<(), &'static str> {
    match content.contains('\r') {
        true => Err("줄바꿈이 CRLF입니다. LF로 바꾸세요"),
        false => Ok(()),
    }
}

impl Block<'_> {
    pub fn replaced(&self, text: &str) -> String {
        format!("{}{text}{}", self.before, self.after)
    }

    /// Also without the blank line that `appended` put before it.
    pub fn removed(&self) -> String {
        let after = self.after.strip_prefix('\n').unwrap_or(self.after);
        let before = match self.before.strip_suffix("\n\n") {
            Some(before) if after.is_empty() => format!("{before}\n"),
            _ => self.before.to_string(),
        };
        before + after
    }
}

pub fn appended(content: &str, text: &str) -> Result<String, &'static str> {
    refuse_crlf(content)?;
    let gap = match content {
        "" => "",
        _ if content.ends_with("\n\n") => "",
        _ if content.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    Ok(format!("{content}{gap}{text}\n"))
}
