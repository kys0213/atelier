use clap::ValueEnum;
use std::collections::BTreeSet;

/// What the user can choose beyond the skills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum Item {
    Style,
    Rules,
    Guard,
    PushCheck,
    AgentTeams,
    ModelCheck,
}

pub type Items = BTreeSet<Item>;

impl Item {
    pub const ALL: [Item; 6] = [
        Item::Style,
        Item::Rules,
        Item::Guard,
        Item::PushCheck,
        Item::AgentTeams,
        Item::ModelCheck,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Item::Style => "style",
            Item::Rules => "rules",
            Item::Guard => "guard",
            Item::PushCheck => "push-check",
            Item::AgentTeams => "agent-teams",
            Item::ModelCheck => "model-check",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Item::ALL.into_iter().find(|item| item.name() == name)
    }

    pub fn about(self) -> &'static str {
        match self {
            Item::Style => "모든 답변에 atelier의 말투를 적용합니다",
            Item::Rules => "CLAUDE.md와 rules/atelier/에 작업 규칙을 놓습니다",
            Item::Guard => "보호 브랜치에서 편집과 커밋을 막습니다",
            Item::PushCheck => "push하지 않은 커밋이 열린 PR에 있으면 끝내기 전에 알립니다",
            Item::AgentTeams => "Claude Code의 agent team(실험 기능)을 켭니다",
            Item::ModelCheck => "모델을 정하지 않은 하위 에이전트를 막습니다",
        }
    }
}

pub fn names(items: &Items) -> String {
    let names: Vec<&str> = items.iter().map(|item| item.name()).collect();
    names.join(", ")
}
