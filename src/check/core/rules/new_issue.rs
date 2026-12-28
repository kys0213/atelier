use super::{item_key, Age, CheckRule, ScanContext, Seen};
use crate::check::core::engine::{Code, Failure, Found, Ledger, Scan, ScopeId};
use crate::config::core::checks::Rule;
use crate::shared::text::cut;
use crate::sources::gh::{Gh, Issue, NEWEST};
use serde_json::{json, Map, Value};

const MAX_TITLE: usize = 200;
const MAX_AUTHOR: usize = 100;
const MAX_LABELS: usize = 20;
const MAX_LABEL: usize = 50;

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
        let floor = floor(memo).ok_or_else(|| Failure::new(Code::BaselineRequired))?;
        let issues = self.gh.open_issues(unit, floor, context.deadline)?;
        Ok(Scan {
            found: issues.into_iter().map(|i| self.found(unit, i)).collect(),
            memo: None,
            tells_skipped_checks: false,
        })
    }

    fn baseline(
        &self,
        unit: &str,
        recorded: &[Map<String, Value>],
        context: &ScanContext,
    ) -> Result<Seen, Failure> {
        let newest = self.gh.newest_issues(unit, context.deadline)?;
        let latest = newest.first().map_or(0, |issue| issue.number);
        let below_recorded = recorded.iter().filter_map(number).min();
        let below_recorded = below_recorded.map(|number| number.saturating_sub(1));
        let floor = below_recorded.map_or(latest, |below| latest.min(below));
        Ok(Seen {
            memo: Some(json!({"floor": floor.to_string()})),
            amount: Some(amount_open(&newest, floor)),
        })
    }

    fn describe_baseline(&self, memo: Option<&Value>) -> Option<String> {
        floor(memo).map(|floor| format!("기준 번호 {floor}"))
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
        let mut shortened = Shortened::default();
        let title = shortened.text("title", issue.title, MAX_TITLE);
        let author = shortened.text("author", issue.author, MAX_AUTHOR);
        let labels = shortened.labels(issue.labels);
        Found {
            key: item_key(Rule::NewIssue, unit, &[&identity]),
            facts: Map::from_iter([
                ("url".to_string(), issue.url.into()),
                ("author_is_owner".to_string(), by_owner.into()),
                ("created_at".to_string(), issue.created_at.into()),
            ]),
            untrusted: Map::from_iter([
                ("title".to_string(), title.into()),
                ("author".to_string(), author.into()),
                ("labels".to_string(), labels.into()),
            ]),
            truncated: shortened.fields,
        }
    }
}

/// Cuts text and remembers the names of the fields that lost something.
#[derive(Default)]
struct Shortened {
    fields: Vec<String>,
}

impl Shortened {
    fn text(&mut self, field: &str, text: String, limit: usize) -> String {
        match cut(&text, limit) {
            Some(start) => {
                self.mark(field);
                start.to_string()
            }
            None => text,
        }
    }

    fn labels(&mut self, labels: Vec<String>) -> Vec<String> {
        if labels.len() > MAX_LABELS {
            self.mark("labels");
        }
        let kept = labels.into_iter().take(MAX_LABELS);
        kept.map(|label| self.text("labels", label, MAX_LABEL))
            .collect()
    }

    fn mark(&mut self, field: &str) {
        if !self.fields.iter().any(|marked| marked == field) {
            self.fields.push(field.to_string());
        }
    }
}

pub fn age(facts: &Map<String, Value>) -> Age {
    let created_at = facts.get("created_at").and_then(Value::as_u64);
    (
        created_at.unwrap_or(u64::MAX),
        number(facts).unwrap_or(u64::MAX),
    )
}

fn number(facts: &Map<String, Value>) -> Option<u64> {
    let (_, number) = facts.get("url")?.as_str()?.rsplit_once('/')?;
    number.parse().ok()
}

/// Whether a scan of the repo has a number to start from.
pub fn has_baseline(ledger: &Ledger, repo: &str) -> bool {
    let memo = ledger.marked(&ScopeId::new(Rule::NewIssue, repo));
    memo.is_some_and(|memo| floor(memo).is_some())
}

/// Older issues than the ones in `newest` can be open too.
fn amount_open(newest: &[Issue], floor: u64) -> String {
    let marked = newest.iter().filter(|issue| issue.number <= floor);
    let open = marked.filter(|issue| issue.open).count();
    let among = if newest.len() == NEWEST {
        "최근 1,000건 가운데 "
    } else {
        ""
    };
    format!("{among}열린 이슈 {open}건")
}

fn floor(memo: Option<&Value>) -> Option<u64> {
    memo?.get("floor")?.as_str()?.parse().ok()
}
