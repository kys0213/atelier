use super::job::JobChecks;
use super::output::Output;
use super::round::{tell_round_error, tell_saved};
use super::session::{Session, Unit};
use crate::check::core::engine::{AckResult, Acked, Due, Exit, ScopeId};
use crate::check::core::rules::Ongoing;
use crate::config::core::checks::{cut_check, SkippedChecks};
use crate::shared::text::{escape_json, escape_unprintable};
use serde::Serialize;
use serde_json::{Map, Value};

const SCHEMA: u64 = 1;

#[derive(Serialize)]
struct DueDocument<'a> {
    schema: u64,
    job: &'a str,
    generated_at: u64,
    items: Vec<Item<'a>>,
    in_progress: usize,
    lease_expired: usize,
    pending_remaining: usize,
    errors: Vec<UnitError<'a>>,
    skipped_checks: Skipped<'a>,
}

#[derive(Serialize)]
struct Skipped<'a> {
    total: usize,
    names: Vec<&'a str>,
    is_truncated: bool,
}

impl<'a> Skipped<'a> {
    fn new(checks: &'a SkippedChecks) -> Self {
        let told = checks.told();
        Skipped {
            total: checks.total(),
            names: told.iter().map(|it| cut_check(it).unwrap_or(it)).collect(),
            is_truncated: !checks.are_all_told() || told.iter().any(|it| cut_check(it).is_some()),
        }
    }
}

/// Text that other people wrote is only in `untrusted`.
#[derive(Serialize)]
struct Item<'a> {
    key: &'a str,
    rule: &'a str,
    unit: &'a str,
    attempt: u32,
    observed_at: u64,
    lease_expires_at: u64,
    facts: &'a Map<String, Value>,
    untrusted: &'a Map<String, Value>,
    truncated: &'a [String],
}

#[derive(Serialize)]
struct UnitError<'a> {
    rule: &'a str,
    unit: &'a str,
    code: &'a str,
    class: &'a str,
    since: u64,
    consecutive: u64,
}

pub fn due(session: &Session, output: &mut Output) -> Exit {
    let ongoing = session.ongoing();
    let round = session.runner.claim();
    tell_saved(&round, output);
    match &round.result {
        Ok(due) => {
            output.answer(&render(session.checks, due, &ongoing, &session.units()));
            Exit::OK
        }
        Err(error) => tell_round_error(error, output),
    }
}

fn render(checks: &JobChecks, due: &Due, ongoing: &[Ongoing], units: &[Unit]) -> String {
    let items = due.items.iter().map(|item| Item {
        key: &item.key,
        rule: item.scope.rule().name(),
        unit: name(&item.scope, units),
        attempt: item.attempt,
        observed_at: item.observed_at,
        lease_expires_at: item.lease_expires_at,
        facts: &item.facts,
        untrusted: &item.untrusted,
        truncated: &item.truncated,
    });
    let own = due.failing.iter();
    let own = own.map(|failing| (name(&failing.scope, units), failing));
    let watched = ongoing.iter().map(|it| (it.unit.as_str(), &it.failing));
    let errors = own.chain(watched).map(|(unit, failing)| UnitError {
        rule: failing.scope.rule().name(),
        unit,
        code: &failing.code,
        class: failing.class.name(),
        since: failing.since,
        consecutive: failing.consecutive,
    });
    let document = DueDocument {
        schema: SCHEMA,
        job: checks.job.name(),
        generated_at: due.at,
        items: items.collect(),
        in_progress: due.in_progress,
        lease_expired: due.lease_expired,
        pending_remaining: due.pending_remaining,
        errors: errors.collect(),
        skipped_checks: Skipped::new(&checks.skipped_checks),
    };
    let json = serde_json::to_string_pretty(&document).expect("every key is a string");
    escape_json(&json) + "\n"
}

/// The name in the settings, or the recorded one of a unit that left them.
fn name<'a>(scope: &'a ScopeId, units: &'a [Unit]) -> &'a str {
    let unit = units.iter().find(|unit| unit.scope == *scope);
    unit.map_or(scope.unit(), |unit| &unit.name)
}

pub fn ack(
    session: &Session,
    keys: &[String],
    result: Option<AckResult>,
    output: &mut Output,
) -> Exit {
    let round = session.runner.ack(keys, result);
    tell_saved(&round, output);
    let acked = match &round.result {
        Ok(acked) => acked,
        Err(error) => return tell_round_error(error, output),
    };
    let mut answer = String::new();
    for (key, acked) in keys.iter().zip(acked) {
        let done = match acked {
            Acked::Done(result) => {
                let result = result.as_ref().map_or("미기재", AckResult::name);
                format!("완료 ({})", escape_unprintable(result))
            }
            Acked::UnknownKey => "모르는 key".to_string(),
        };
        answer += &format!("{}: {done}\n", escape_unprintable(key));
    }
    output.answer(&answer);
    if acked.contains(&Acked::UnknownKey) {
        Exit::FAILED
    } else {
        Exit::OK
    }
}
