use crate::assets;
use crate::drift::core::types::TEMPLATE_CLAUDE_MD_REL;

/// The first words of each part of the always-on rules that only Claude Code
/// can follow.
const CLAUDE_CODE_ONLY: [&str; 3] = [
    "  - **자율주행 모드**에서는 메인이 사용자에게 grill 하지 않는다.",
    "- **`orchestrator` — ",
    "### 편집 전 경로 규칙 로드",
];

/// Words that hold only in Claude Code, with what the other agents get instead.
const CLAUDE_CODE_WORDS: [(&str, &str); 5] = [
    ("결정은 메인이 정하고", "결정은 스스로 정하고"),
    ("스킬과 communicate 출력 스타일이", "스킬이"),
    (
        "Rules (CLAUDE.md·AGENTS.md·`.claude/rules/`)",
        "Rules (AGENTS.md 등 에이전트 지침 파일)",
    ),
    (
        " **자율주행 모드에서는 가정을 명시하고 진행하며**, 확인 불가한 값 중 틀리면 산출물이 무용해지는 것만 사용자에게 묻는다",
        "",
    ),
    (
        "프로젝트 규칙(CLAUDE.md·`.claude/rules/`)",
        "프로젝트 규칙(AGENTS.md 등 에이전트 지침 파일)",
    ),
];

/// The always-on rules every coding agent can follow.
pub fn shared_rules() -> String {
    let rules = assets::content(TEMPLATE_CLAUDE_MD_REL).expect("the rules are built in");
    let rules = CLAUDE_CODE_ONLY
        .iter()
        .fold(rules.to_string(), |rules, start| {
            without_part(&rules, start)
        });
    CLAUDE_CODE_WORDS
        .iter()
        .fold(rules, |rules, (words, instead)| {
            reworded(&rules, words, instead)
        })
}

fn reworded(rules: &str, words: &str, instead: &str) -> String {
    let (before, after) = rules
        .split_once(words)
        .unwrap_or_else(|| panic!("the rules do not say {words}"));
    [before, instead, after].concat()
}

fn without_part(rules: &str, start: &str) -> String {
    let lines: Vec<&str> = rules.split_inclusive('\n').collect();
    let begin = lines
        .iter()
        .position(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no part of the rules starts with {start}"));
    let length = lines[begin + 1..]
        .iter()
        .position(|line| ends_part(lines[begin], line))
        .map_or(lines.len() - begin, |more| more + 1);
    [&lines[..begin], &lines[begin + length..]]
        .concat()
        .concat()
}

/// A heading goes on until the next one of its level or above, a list item
/// until a blank line or the next item that is not inside it.
fn ends_part(first: &str, line: &str) -> bool {
    match heading_level(first) {
        Some(level) => heading_level(line).is_some_and(|next| next <= level),
        None => line.trim().is_empty() || indent(line) <= indent(first),
    }
}

fn heading_level(line: &str) -> Option<usize> {
    let level = line.bytes().take_while(|byte| *byte == b'#').count();
    (level > 0).then_some(level)
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}
