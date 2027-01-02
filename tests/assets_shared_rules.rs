use atelier::assets::content;
use atelier::assets::shared_rules::shared_rules;

const ANTIGRAVITY_RULE_LIMIT: usize = 24_000;

fn all_rules() -> &'static str {
    content("templates/claude-md/CLAUDE.md").unwrap()
}

fn headings(rules: &str) -> Vec<&str> {
    rules.lines().filter(|line| line.starts_with('#')).collect()
}

#[test]
fn fit_in_the_smallest_limit_of_the_agents() {
    let size = shared_rules().len();
    assert!(size <= ANTIGRAVITY_RULE_LIMIT, "{size} bytes");
}

#[test]
fn name_nothing_that_only_claude_code_has() {
    let shared = shared_rules();
    for word in [
        "orchestrator",
        "Claude Code",
        "sub-agent",
        "agent-team",
        "Read·Edit·Write",
        "`paths:`",
    ] {
        assert!(!shared.contains(word), "{word}");
    }
}

#[test]
fn keep_every_other_line_in_its_place() {
    let shared = shared_rules();
    let mut all = all_rules().lines();
    for line in shared.lines() {
        assert!(all.any(|known| known == line), "{line}");
    }

    let left_out = ["### 편집 전 경로 규칙 로드"];
    let mut expected = headings(all_rules());
    expected.retain(|heading| !left_out.contains(heading));
    assert_eq!(headings(&shared), expected);
}

#[test]
fn leave_out_only_the_parts_for_claude_code() {
    let shared = shared_rules();
    for kept in [
        "- **`grill` — ",
        "  - 심문 도중 검토할 설계가 ",
        "- **실행 가능한 산출물은 ",
        "### 외부 사실의 출처 등급",
    ] {
        assert!(shared.lines().any(|line| line.starts_with(kept)), "{kept}");
    }
    assert!(!shared.contains("\n\n\n"));
    assert!(shared.contains("승인 지점 1에 해당한다.\n\n## 사람에게 전달하는 글"));
}
