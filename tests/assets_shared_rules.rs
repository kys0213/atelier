use atelier::assets::content;
use atelier::assets::shared_rules::shared_rules;

const ANTIGRAVITY_RULE_LIMIT: usize = 24_000;

const REWORDED: [&str; 5] = [
    "- 승인 지점에 걸리지 않는 결정은 스스로 정하고, 정한 내용과 근거를 plan·커밋·종료 보고에 남긴다.",
    "이 절은 `communicate` 스킬이 로드되지 않은 세션을 위한 **최소 요약**이다. 기준선의 단일 출처는 `communicate` 스킬이고, **어긋나면 스킬이 이 절보다 우선한다.** 대화 잔재의 유형, 용어의 분류, 청중별 우선순위, 놓이는 자리의 성질에 따른 적응은 스킬에만 있다.",
    "|  | Spec (`spec/` 계층: DESIGN.md, concerns/, flows/) | Rules (AGENTS.md 등 에이전트 지침 파일) | Plan (`plan.md`, `plans/` 등 계획 기록) |",
    "- 확인할 방법이 없으면 추정으로 진행하지 않고 사용자에게 묻는다.",
    "- **우선순위**: 프로젝트 규칙(AGENTS.md 등 에이전트 지침 파일)이 기존 코드 패턴보다 우선한다. 기존 패턴은 규칙이 말하지 않는 영역에서만 따른다",
];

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
        "Claude",
        "CLAUDE",
        ".claude",
        "sub-agent",
        "agent-team",
        "Read·Edit·Write",
        "`paths:`",
        "출력 스타일",
        "자율주행",
        " 메인이 ",
        "협의체",
    ] {
        assert!(!shared.contains(word), "{word}");
    }
}

#[test]
fn keep_every_other_line_in_its_place() {
    let shared = shared_rules();
    let mut all = all_rules().lines();
    for line in shared.lines().filter(|line| !REWORDED.contains(line)) {
        assert!(all.any(|known| known == line), "{line}");
    }

    let left_out = ["### 편집 전 경로 규칙 로드"];
    let mut expected = headings(all_rules());
    expected.retain(|heading| !left_out.contains(heading));
    assert_eq!(headings(&shared), expected);
}

#[test]
fn say_it_without_the_words_of_claude_code() {
    let shared = shared_rules();
    for line in REWORDED {
        assert!(shared.lines().any(|known| known == line), "{line}");
        assert!(!all_rules().lines().any(|known| known == line), "{line}");
    }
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
