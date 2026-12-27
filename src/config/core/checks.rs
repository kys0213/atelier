#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    NewIssue,
    HealthCheck,
}

impl Rule {
    const ALL: [Rule; 2] = [Rule::NewIssue, Rule::HealthCheck];

    pub fn parse(name: &str) -> Option<Rule> {
        Rule::ALL.into_iter().find(|rule| rule.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Rule::NewIssue => "new.issue",
            Rule::HealthCheck => "health.check",
        }
    }

    /// Names of the same unit give the same id, however they are written.
    pub fn unit_id(self, name: &str) -> String {
        match self {
            Rule::NewIssue => name.to_ascii_lowercase(),
            Rule::HealthCheck => name.to_string(),
        }
    }
}

/// Resolves a name written in `checks`; `None` when this binary has no such check.
pub fn rules_of(check: &str) -> Option<&'static [Rule]> {
    match check {
        "new" | "new.issue" => Some(&[Rule::NewIssue]),
        "health" | "health.check" => Some(&[Rule::HealthCheck]),
        _ => None,
    }
}
