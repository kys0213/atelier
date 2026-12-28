use super::hints::{hint, hint_of_gh, hint_without};
use super::job::JobChecks;
use super::output::Output;
use crate::check::core::engine::{Program, Runner, ScopeId, UnitFailure};
use crate::check::core::rules::{CheckRule, JobFailure, Ongoing};
use crate::config::core::checks::show_check;
use crate::config::core::key::Job;
use crate::shared::clock::utc_minute;
use crate::shared::text::escape_unprintable;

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

    pub fn ongoing(&self) -> Vec<Ongoing> {
        let now = self.runner.clock.now();
        let rules = self.checks.rules.iter();
        rules.flat_map(|rule| rule.ongoing(now)).collect()
    }

    /// What goes on after a round, also when its items were taken.
    pub fn tell_ongoing(&self, output: &mut Output) {
        match self.runner.memos() {
            Ok(memos) => {
                for unit in self.units() {
                    if let Some(memo) = memos.get(&unit.scope) {
                        let failures = unit.rule.ongoing_of_job(unit.scope.unit(), memo);
                        for failure in &failures {
                            self.tell_job_failure(failure, output);
                        }
                    }
                }
            }
            Err(error) => output.say(&error.line()),
        }
        for Ongoing { job, unit, failing } in self.ongoing() {
            output.say(&format!(
                "이어지는 고장: {} {unit} ({}): {}부터 {}번 연속 실패했습니다. {}",
                failing.scope.rule().name(),
                escape_unprintable(&failing.code),
                utc_minute(failing.since),
                failing.consecutive,
                hint(&failing.code, job, &unit)
            ));
        }
    }

    /// What the user can do about a failure of a whole job.
    pub fn hint_of_job(&self, code: &str, job: Job) -> String {
        let mut lacking = self.checks.lacking.iter();
        match lacking.find(|(lacking, _)| *lacking == job) {
            Some((_, lack)) => hint_without(*lack, code, job),
            None => hint(code, job, ""),
        }
    }

    fn tell_job_failure(&self, failure: &JobFailure, output: &mut Output) {
        let JobFailure {
            job,
            check,
            code,
            since,
        } = failure;
        let code = code.name();
        let check = check.as_deref().map(show_check);
        let check = check.map(|check| format!(" {check}")).unwrap_or_default();
        output.say(&format!(
            "이어지는 고장: {}{check} ({code}): {}부터 이어지고 있습니다. {}",
            job.name(),
            utc_minute(*since),
            self.hint_of_job(code, *job)
        ));
    }

    pub fn tell_failure(&self, unit: &Unit, code: &str, gh: Option<&Program>, output: &mut Output) {
        let usual = || hint(code, self.checks.job, unit.scope.unit());
        let hint = gh.map_or_else(usual, hint_of_gh);
        output.say(&format!("실패: {} ({code}): {hint}", unit.label()));
    }

    pub fn tell_failures(&self, failures: &[UnitFailure], output: &mut Output) {
        for unit in self.units() {
            if let Some(failure) = failure_of(failures, &unit) {
                self.tell_failure(&unit, &failure.code, failure.program.as_ref(), output);
            }
        }
    }
}

pub fn failure_of<'a>(failures: &'a [UnitFailure], unit: &Unit) -> Option<&'a UnitFailure> {
    failures.iter().find(|failure| failure.scope == unit.scope)
}
