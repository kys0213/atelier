use super::hints::hint;
use super::job::JobChecks;
use super::output::Output;
use crate::check::core::engine::{Runner, ScopeId, UnitFailure};
use crate::check::core::rules::CheckRule;

pub struct Session<'a> {
    pub checks: &'a JobChecks,
    pub runner: Runner<'a>,
}

/// A unit under the name it has in the settings.
pub struct Unit<'a> {
    pub rule: &'a dyn CheckRule,
    pub scope: ScopeId,
    pub name: String,
}

impl Unit<'_> {
    pub fn label(&self) -> String {
        format!("{} {}", self.scope.rule().name(), self.name)
    }
}

impl Session<'_> {
    pub fn units(&self) -> Vec<Unit<'_>> {
        let units = self.checks.rules.iter().flat_map(|rule| {
            rule.units().into_iter().map(|name| Unit {
                rule: rule.as_ref(),
                scope: ScopeId::new(rule.rule(), &name),
                name,
            })
        });
        units.collect()
    }

    pub fn tell_failure(&self, unit: &Unit, code: &str, output: &mut Output) {
        let hint = hint(code, self.checks.job, unit.scope.unit());
        output.say(&format!("실패: {} ({code}): {hint}", unit.label()));
    }

    pub fn warn_of_failure(&self, unit: &Unit, code: &str, output: &mut Output) {
        let hint = hint(code, self.checks.job, unit.scope.unit());
        output.say(&format!(
            "경고: {}: 다음 `run`부터 실패합니다 ({code}): {hint}",
            unit.label()
        ));
    }

    pub fn tell_failures(&self, failures: &[UnitFailure], output: &mut Output) {
        for unit in self.units() {
            if let Some(code) = code_of(failures, &unit) {
                self.tell_failure(&unit, code, output);
            }
        }
    }
}

pub fn code_of<'a>(failures: &'a [UnitFailure], unit: &Unit) -> Option<&'a str> {
    let failure = failures.iter().find(|failure| failure.scope == unit.scope);
    failure.map(|failure| failure.code.as_str())
}
