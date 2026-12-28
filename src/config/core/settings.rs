use crate::config::core::checks::{is_unknown, known_checks, rules_of, Rule, SkippedChecks};
use crate::config::core::key::{Job, Key};
use serde_json::{Map, Value};
use std::fmt;

pub const SCHEMA: u64 = 1;

/// Validated settings. Entries this binary does not know are only warnings.
#[derive(Debug)]
pub struct Settings {
    stored: Vec<(Key, Vec<String>)>,
    warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    NotAnObject {
        path: String,
    },
    BadValue {
        key: Key,
        reason: String,
    },
    Overlap {
        jobs: [Job; 2],
        rule: Rule,
        unit: String,
    },
}

impl Problem {
    /// The same kind of mistake in the same place, whatever its wording.
    fn is_same(&self, other: &Problem) -> bool {
        match (self, other) {
            (Problem::BadValue { key, .. }, Problem::BadValue { key: other, .. }) => key == other,
            (
                Problem::Overlap { jobs, rule, unit },
                Problem::Overlap {
                    jobs: other_jobs,
                    rule: other_rule,
                    unit: other,
                },
            ) => {
                (jobs, rule) == (other_jobs, other_rule)
                    && rule.unit_id(unit) == rule.unit_id(other)
            }
            _ => self == other,
        }
    }

    fn overlapping(&self) -> Option<([Job; 2], Rule)> {
        match self {
            Problem::Overlap { jobs, rule, .. } => Some((*jobs, *rule)),
            Problem::NotAnObject { .. } | Problem::BadValue { .. } => None,
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::NotAnObject { path } => write!(f, "{path}: JSON 객체가 아닙니다"),
            Problem::BadValue { key, reason } => write!(f, "{}: {reason}", key.name()),
            Problem::Overlap { jobs, rule, unit } => write!(
                f,
                "작업 {}와 {}가 같은 점검을 맡았습니다: {} ({unit}). 한 작업의 checks에서 빼세요",
                jobs[0].name(),
                jobs[1].name(),
                rule.name()
            ),
        }
    }
}

/// What a saved change left behind.
#[derive(Debug)]
pub struct Change {
    /// Mistakes that were there before the change.
    pub remaining: Vec<Problem>,
    /// Check names this version does not know that the change removed.
    pub forgotten: Vec<String>,
}

/// Why a change was not saved.
#[derive(Debug)]
pub struct Refusal {
    pub added: Vec<Problem>,
    /// Overlaps from before the change that `added` only extends to more units.
    pub fix_first: Vec<([Job; 2], Rule)>,
}

impl Refusal {
    fn new(before: &[Problem], added: Vec<Problem>) -> Self {
        let old: Vec<_> = before.iter().filter_map(Problem::overlapping).collect();
        let mut fix_first = Vec::new();
        for overlap in added.iter().filter_map(Problem::overlapping) {
            if old.contains(&overlap) && !fix_first.contains(&overlap) {
                fix_first.push(overlap);
            }
        }
        Refusal { added, fix_first }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Setting {
    Stored(Vec<String>),
    Default(Vec<String>),
}

impl Setting {
    pub fn values(&self) -> &[String] {
        match self {
            Setting::Stored(values) | Setting::Default(values) => values,
        }
    }
}

impl Settings {
    pub fn from_document(document: &Map<String, Value>) -> Result<Self, Vec<Problem>> {
        let (settings, problems) = Settings::inspect(document);
        if problems.is_empty() {
            Ok(settings)
        } else {
            Err(problems)
        }
    }

    /// A malformed key counts as empty, not as its default.
    fn inspect(document: &Map<String, Value>) -> (Self, Vec<Problem>) {
        let mut settings = Settings {
            stored: Vec::new(),
            warnings: Vec::new(),
        };
        let mut problems: Vec<Problem> = Vec::new();
        for key in Key::ALL {
            let decoded = lookup(document, key)
                .and_then(|value| value.map(|value| decode(key, value)).transpose());
            match decoded {
                Ok(None) => {}
                Ok(Some(values)) => settings.stored.push((key, values)),
                Err(problem) => {
                    settings.stored.push((key, Vec::new()));
                    if !problems.contains(&problem) {
                        problems.push(problem);
                    }
                }
            }
        }
        problems.extend(settings.overlaps());
        warn_unknown_entries(document, &mut Vec::new(), &mut settings.warnings);
        settings.warn_unknown_checks();
        (settings, problems)
    }

    pub fn get(&self, key: Key) -> Option<Setting> {
        let stored = self.stored.iter().find(|(k, _)| *k == key);
        stored
            .map(|(_, values)| Setting::Stored(values.clone()))
            .or_else(|| key.default_values().map(Setting::Default))
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Empty when there is no value.
    pub fn values(&self, key: Key) -> Vec<String> {
        self.get(key)
            .map_or_else(Vec::new, |setting| setting.values().to_vec())
    }

    /// The known rules of a job.
    pub fn rules(&self, job: Job) -> Vec<Rule> {
        let checks = self.values(Key::Checks(job));
        let mut rules = Vec::new();
        for rule in checks.iter().filter_map(|check| rules_of(check)).flatten() {
            if !rules.contains(rule) {
                rules.push(*rule);
            }
        }
        rules
    }

    pub fn skipped_checks(&self, job: Job) -> SkippedChecks {
        SkippedChecks::new(self.values(Key::Checks(job)))
    }

    /// `None` when this version knows every check of the job.
    fn skip_warning(&self, job: Job) -> Option<String> {
        self.skipped_checks(job).warning(job)
    }

    /// The names of what a rule checks.
    pub fn units(&self, rule: Rule) -> Vec<String> {
        match rule {
            Rule::NewIssue => self.values(Key::Repos),
            Rule::HealthCheck => Job::ALL.map(|job| job.name().to_string()).to_vec(),
        }
    }

    fn overlaps(&self) -> Vec<Problem> {
        let mut overlaps = Vec::new();
        for (index, first) in Job::ALL.into_iter().enumerate() {
            for second in Job::ALL.into_iter().skip(index + 1) {
                let others = self.rules(second);
                for rule in self.rules(first) {
                    if others.contains(&rule) {
                        let units = self.units(rule).into_iter();
                        overlaps.extend(units.map(|unit| Problem::Overlap {
                            jobs: [first, second],
                            rule,
                            unit,
                        }));
                    }
                }
            }
        }
        overlaps
    }

    fn warn_unknown_checks(&mut self) {
        let warnings = Job::ALL.map(|job| self.skip_warning(job));
        self.warnings.extend(warnings.into_iter().flatten());
    }
}

/// Empty `values` removes the key. A change that adds a mistake is refused
/// with the mistakes it adds; `document` is then half changed.
pub fn change(
    document: &mut Map<String, Value>,
    key: Key,
    values: &[String],
) -> Result<Change, Refusal> {
    let (_, before) = Settings::inspect(document);
    let forgotten = unknown_checks(document, key);
    if values.is_empty() {
        remove(document, key)
    } else {
        assign(document, key, values)
    }
    .map_err(|problem| Refusal::new(&before, vec![problem]))?;

    let (_, after) = Settings::inspect(document);
    let (remaining, added): (Vec<_>, Vec<_>) = after
        .into_iter()
        .partition(|problem| before.iter().any(|old| old.is_same(problem)));
    if added.is_empty() {
        Ok(Change {
            remaining,
            forgotten,
        })
    } else {
        Err(Refusal::new(&before, added))
    }
}

fn unknown_checks(document: &Map<String, Value>, key: Key) -> Vec<String> {
    match (key, lookup(document, key)) {
        (Key::Checks(_), Ok(Some(Value::Array(checks)))) => checks
            .iter()
            .filter_map(Value::as_str)
            .filter(|check| is_unknown(check))
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// Unlike reading a file, writing refuses check names this binary does not know.
fn assign(document: &mut Map<String, Value>, key: Key, values: &[String]) -> Result<(), Problem> {
    let bad_value = |reason| Problem::BadValue { key, reason };
    key.validate(values).map_err(bad_value)?;
    if matches!(key, Key::Checks(_)) {
        if let Some(unknown) = values.iter().find(|check| is_unknown(check)) {
            return Err(bad_value(format!(
                "{unknown:?}: 모르는 점검입니다. {}",
                known_checks()
            )));
        }
    }
    let value = match values {
        _ if key.is_list() => Value::from(values),
        [single] => Value::from(single.as_str()),
        _ => return Err(bad_value("값을 하나만 적으세요".to_string())),
    };
    let path = key.path();
    let mut parent = document;
    for (depth, segment) in path[..path.len() - 1].iter().enumerate() {
        parent = parent
            .entry(*segment)
            .or_insert_with(|| Map::new().into())
            .as_object_mut()
            .ok_or_else(|| not_an_object(&path[..=depth]))?;
    }
    parent.insert(path[path.len() - 1].to_string(), value);
    Ok(())
}

fn remove(document: &mut Map<String, Value>, key: Key) -> Result<(), Problem> {
    let path = key.path();
    let mut parent = document;
    for (depth, segment) in path[..path.len() - 1].iter().enumerate() {
        parent = match parent.get_mut(*segment) {
            None => return Ok(()),
            Some(Value::Object(child)) => child,
            Some(_) => return Err(not_an_object(&path[..=depth])),
        };
    }
    parent.shift_remove(path[path.len() - 1]);
    Ok(())
}

fn not_an_object(path: &[&str]) -> Problem {
    Problem::NotAnObject {
        path: path.join("."),
    }
}

fn lookup(document: &Map<String, Value>, key: Key) -> Result<Option<&Value>, Problem> {
    let path = key.path();
    let mut parent = document;
    for (depth, segment) in path[..path.len() - 1].iter().enumerate() {
        parent = match parent.get(*segment) {
            None => return Ok(None),
            Some(Value::Object(child)) => child,
            Some(_) => return Err(not_an_object(&path[..=depth])),
        };
    }
    Ok(parent.get(path[path.len() - 1]))
}

fn decode(key: Key, value: &Value) -> Result<Vec<String>, Problem> {
    let values = match value {
        Value::String(single) if !key.is_list() => Some(vec![single.clone()]),
        Value::Array(items) if key.is_list() => items
            .iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect(),
        _ => None,
    };
    let expected = if key.is_list() {
        "문자열 목록이 아닙니다"
    } else {
        "문자열이 아닙니다"
    };
    values
        .ok_or_else(|| expected.to_string())
        .and_then(|values| key.validate(&values).map(|()| values))
        .map_err(|reason| Problem::BadValue { key, reason })
}

fn warn_unknown_entries<'a>(
    object: &'a Map<String, Value>,
    parents: &mut Vec<&'a str>,
    warnings: &mut Vec<String>,
) {
    for (name, value) in object {
        parents.push(name);
        let path = parents.as_slice();
        if path != ["schema"] && !Key::ALL.iter().any(|key| key.path() == path) {
            match value {
                Value::Object(child) if Key::ALL.iter().any(|key| key.path().starts_with(path)) => {
                    warn_unknown_entries(child, parents, warnings)
                }
                _ => warnings.push(format!("모르는 항목이라 건너뜁니다: {:?}", path.join("."))),
            }
        }
        parents.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_value_is_the_same_mistake_in_other_words() {
        let bad = |key, reason: &str| Problem::BadValue {
            key,
            reason: reason.to_string(),
        };
        let account = bad(Key::Account, "one");
        assert!(account.is_same(&bad(Key::Account, "two")));
        assert!(!account.is_same(&bad(Key::Repos, "one")));
    }
}
