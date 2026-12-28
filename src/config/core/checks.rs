use crate::config::core::key::{Job, Key};
use crate::shared::text::{cut, quote};
use std::collections::BTreeSet;

const MAX_TOLD: usize = 20;
const MAX_NAME: usize = 100;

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

/// The names that can be written in `checks`.
const KNOWN: [(&str, &[Rule]); 4] = [
    ("new", &[Rule::NewIssue]),
    ("new.issue", &[Rule::NewIssue]),
    ("health", &[Rule::HealthCheck]),
    ("health.check", &[Rule::HealthCheck]),
];

/// Resolves a name written in `checks`; `None` when this binary has no such check.
pub fn rules_of(check: &str) -> Option<&'static [Rule]> {
    let known = KNOWN.iter().find(|(name, _)| *name == check);
    known.map(|(_, rules)| *rules)
}

/// Tells the names that this version knows.
pub(super) fn known_checks() -> String {
    format!(
        "이 버전이 아는 점검: {}",
        KNOWN.map(|(name, _)| name).join(", ")
    )
}

/// The names in `checks` of a job that this binary has no check for. They are
/// text of any kind and length.
#[derive(Debug, Clone, Default)]
pub struct SkippedChecks(Vec<String>);

impl SkippedChecks {
    pub fn new(checks: Vec<String>) -> Self {
        let mut seen = BTreeSet::new();
        let unknown = checks.into_iter().filter(|check| is_unknown(check));
        SkippedChecks(unknown.filter(|check| seen.insert(check.clone())).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn total(&self) -> usize {
        self.0.len()
    }

    /// The first ones, which are told by name.
    pub fn told(&self) -> &[String] {
        &self.0[..self.total().min(MAX_TOLD)]
    }

    pub fn are_all_told(&self) -> bool {
        self.total() <= MAX_TOLD
    }

    pub(super) fn warning(&self, job: Job) -> Option<String> {
        let names: Vec<_> = self.told().iter().map(|name| show_check(name)).collect();
        let more = match self.total() - names.len() {
            0 => String::new(),
            more => format!(" 외 {more}개"),
        };
        (!self.is_empty()).then(|| {
            format!(
                "모르는 점검이라 건너뜁니다: {}{more} ({}). {}",
                names.join(", "),
                Key::Checks(job).name(),
                advice_on_skipped(job)
            )
        })
    }
}

pub(super) fn is_unknown(check: &str) -> bool {
    rules_of(check).is_none()
}

/// The part of a longer name that is told.
pub fn cut_check(name: &str) -> Option<&str> {
    cut(name, MAX_NAME)
}

/// A name of any kind, quoted for a line.
pub fn show_check(name: &str) -> String {
    match cut_check(name) {
        Some(start) => format!("{}…", quote(start)),
        None => quote(name),
    }
}

/// Holds no name from the settings, for a user may run the command in it.
pub fn advice_on_skipped(job: Job) -> String {
    format!(
        "{}. 잘못 적은 이름이면 고치세요. 더 새로운 버전의 점검을 쓰려면 atelier를 업데이트하세요. 업데이트할 예정이면 설정에서 지우지 마세요. 쓰지 않으려면 `atelier config set {} <남길 점검>`으로 지우세요",
        known_checks(),
        Key::Checks(job).name()
    )
}
