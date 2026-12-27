use super::{item_key, CheckRule, ScanContext};
use crate::check::core::engine::{Class, Failure, Found, Scan};
use crate::config::core::checks::Rule;
use crate::sources::gh::{Gh, Issue};
use serde_json::{json, Map, Value};

/// Open issues numbered above the one that was the latest at the baseline.
pub struct NewIssue {
    pub gh: Gh,
    pub repos: Vec<String>,
    /// The GitHub login of the owner of this computer.
    pub account: Option<String>,
}

impl CheckRule for NewIssue {
    fn rule(&self) -> Rule {
        Rule::NewIssue
    }

    fn units(&self) -> Vec<String> {
        self.repos.clone()
    }

    fn needs_baseline(&self) -> bool {
        true
    }

    fn scan(
        &self,
        unit: &str,
        memo: Option<&Value>,
        context: &ScanContext,
    ) -> Result<Scan, Failure> {
        let floor = floor(memo).ok_or_else(|| Failure {
            code: "unknown".to_string(),
            class: Class::Fix,
        })?;
        let issues = self.gh.open_issues(unit, floor, context.deadline)?;
        Ok(Scan {
            found: issues.into_iter().map(|i| self.found(unit, i)).collect(),
            memo: None,
        })
    }

    fn baseline(&self, unit: &str, context: &ScanContext) -> Result<Option<Value>, Failure> {
        let latest = self.gh.latest_issue(unit, context.deadline)?;
        Ok(Some(json!({"floor": latest.to_string()})))
    }

    fn describe_baseline(&self, memo: Option<&Value>) -> String {
        match floor(memo) {
            Some(floor) => format!("기준 번호 {floor}"),
            None => "기준 번호를 읽을 수 없음".to_string(),
        }
    }
}

impl NewIssue {
    /// The key does not follow the spelling of the repo in the URL.
    fn found(&self, unit: &str, issue: Issue) -> Found {
        let identity = format!("https://github.com/{unit}/issues/{}", issue.number);
        let by_owner = self
            .account
            .as_ref()
            .map(|account| account.eq_ignore_ascii_case(&issue.author));
        Found {
            key: item_key(Rule::NewIssue, unit, &identity),
            facts: Map::from_iter([
                ("url".to_string(), issue.url.into()),
                ("author_is_owner".to_string(), by_owner.into()),
                ("created_at".to_string(), issue.created_at.into()),
            ]),
            untrusted: Map::from_iter([
                ("title".to_string(), issue.title.into()),
                ("author".to_string(), issue.author.into()),
                ("labels".to_string(), issue.labels.into()),
            ]),
            truncated: Vec::new(),
        }
    }
}

fn floor(memo: Option<&Value>) -> Option<u64> {
    memo?.get("floor")?.as_str()?.parse().ok()
}
