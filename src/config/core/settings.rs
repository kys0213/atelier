use crate::config::core::checks::{rules_of, Rule};
use crate::config::core::key::{Job, Key};
use serde_json::{Map, Value};

pub const SCHEMA: u64 = 1;

/// Validated settings. Entries this binary does not know are only warnings.
#[derive(Debug)]
pub struct Settings {
    stored: Vec<(Key, Vec<String>)>,
    warnings: Vec<String>,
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
    pub fn from_document(document: &Map<String, Value>) -> Result<Self, String> {
        let mut settings = Settings {
            stored: Vec::new(),
            warnings: Vec::new(),
        };
        for key in Key::ALL {
            if let Some(value) = lookup(document, key)? {
                let values = decode(key, value).map_err(|e| format!("{}: {e}", key.name()))?;
                settings.stored.push((key, values));
            }
        }
        settings.reject_overlap()?;
        warn_unknown_entries(document, &mut Vec::new(), &mut settings.warnings);
        settings.warn_unknown_checks();
        Ok(settings)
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

    fn values(&self, key: Key) -> Vec<String> {
        self.get(key)
            .map_or_else(Vec::new, |setting| setting.values().to_vec())
    }

    fn rules(&self, job: Job) -> Vec<Rule> {
        let checks = self.values(Key::Checks(job));
        let known = checks.iter().filter_map(|check| rules_of(check));
        known.flatten().copied().collect()
    }

    fn units(&self, rule: Rule) -> Vec<String> {
        match rule {
            Rule::NewIssue => self.values(Key::Repos),
            Rule::HealthCheck => Job::ALL.map(|job| job.name().to_string()).to_vec(),
        }
    }

    fn reject_overlap(&self) -> Result<(), String> {
        for (index, first) in Job::ALL.into_iter().enumerate() {
            for second in &Job::ALL[index + 1..] {
                let others = self.rules(*second);
                for rule in self.rules(first) {
                    let units = self.units(rule);
                    if others.contains(&rule) && !units.is_empty() {
                        return Err(format!(
                            "작업 {}와 {}가 같은 점검을 맡았습니다: {} ({}). 한 작업의 checks에서 빼세요",
                            first.name(),
                            second.name(),
                            rule.name(),
                            units.join(", ")
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn warn_unknown_checks(&mut self) {
        for (key, values) in &self.stored {
            if matches!(key, Key::Checks(_)) {
                for check in values.iter().filter(|check| rules_of(check).is_none()) {
                    self.warnings.push(format!(
                        "모르는 점검이라 건너뜁니다: {check:?} ({})",
                        key.name()
                    ));
                }
            }
        }
    }
}

/// Unlike reading a file, writing refuses check names this binary does not know.
pub fn assign(
    document: &mut Map<String, Value>,
    key: Key,
    values: &[String],
) -> Result<(), String> {
    let name = key.name();
    key.validate(values).map_err(|e| format!("{name}: {e}"))?;
    if matches!(key, Key::Checks(_)) {
        if let Some(unknown) = values.iter().find(|check| rules_of(check).is_none()) {
            return Err(format!("{name}: {unknown:?}: 모르는 점검입니다"));
        }
    }
    let value = match values {
        [single] if !key.is_list() => Value::from(single.as_str()),
        _ if key.is_list() => Value::from(values),
        _ => return Err(format!("{name}: 값을 하나만 적으세요")),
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

pub fn remove(document: &mut Map<String, Value>, key: Key) -> Result<(), String> {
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

fn not_an_object(path: &[&str]) -> String {
    format!("{}: JSON 객체가 아닙니다", path.join("."))
}

fn lookup(document: &Map<String, Value>, key: Key) -> Result<Option<&Value>, String> {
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

fn decode(key: Key, value: &Value) -> Result<Vec<String>, String> {
    let values = match value {
        Value::String(single) if !key.is_list() => Some(vec![single.clone()]),
        Value::Array(items) if key.is_list() => items
            .iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect(),
        _ => None,
    };
    let values = values.ok_or(if key.is_list() {
        "문자열 목록이 아닙니다"
    } else {
        "문자열이 아닙니다"
    })?;
    key.validate(&values)?;
    Ok(values)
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
