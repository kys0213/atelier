use super::hints::hint;
use super::job::JobChecks;
use super::output::{guarded, hide_panic_messages, Output};
use super::round::{conclude, tell_round_error, tell_saved};
use crate::check::core::engine::{BaselineMark, Exit, Runner, ScopeId, UnitFailure};
use crate::check::core::rules::CheckRule;
use crate::shared::clock::SystemClock;
use crate::shared::store::LOCK_WAIT;
use crate::shared::text::escape_unprintable;
use clap::{Parser, Subcommand};
use serde_json::Value;
use std::io;

#[derive(Parser)]
#[command(
    name = "check",
    version,
    about = "Find work without an AI agent (exit 0: work waits, 1: no change, 2 or more: failure)",
    after_help = "Limits:\n  A GitHub repo with more than 1000 open issues is not supported in 1.0. It fails with too_many_issues, and the other repos are still checked.\n\nRemoving a repo from the settings:\n  Finish its waiting items first: the next run or baseline drops its records. After you add it back, `baseline` marks every open issue as seen, so look at those yourself.",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Check and answer with the exit code
    Run {
        /// intake or health
        job: String,
    },
    /// Mark what is there now as seen, in units that have no baseline yet
    Baseline {
        /// intake or health
        job: String,
    },
    /// Show what `run` would find, without changing any record
    Preview {
        /// intake or health
        job: String,
    },
}

/// `argv` includes the leading program name.
pub fn run_from<I, T>(argv: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    hide_panic_messages();
    let exit = guarded(
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
        |output| match Cli::try_parse_from(argv) {
            Ok(cli) => execute(cli.command, output),
            Err(error) => {
                let text = error.render().to_string();
                if error.use_stderr() {
                    output.say(text.trim_end());
                    Exit::USAGE
                } else {
                    output.answer(&text);
                    Exit::OK
                }
            }
        },
    );
    exit.code().into()
}

fn execute(command: Commands, output: &mut Output) -> Exit {
    let (job, act): (_, fn(&Session, &mut Output) -> Exit) = match command {
        Commands::Run { job } => (job, run),
        Commands::Baseline { job } => (job, baseline),
        Commands::Preview { job } => (job, preview),
    };
    let loaded = JobChecks::load(&job, std::env::var_os("HOME"), std::env::var_os("PATH"));
    let checks = match loaded {
        Ok(checks) => checks,
        Err(lines) => {
            lines.iter().for_each(|line| output.say(line));
            return Exit::BAD_CONFIG;
        }
    };
    for warning in &checks.warnings {
        output.say(&format!("경고: {warning}"));
    }
    let rules: Vec<&dyn CheckRule> = checks.rules.iter().map(Box::as_ref).collect();
    let session = Session {
        checks: &checks,
        runner: Runner {
            ledger: &checks.ledger,
            lock_wait: LOCK_WAIT,
            rules: &rules,
            clock: &SystemClock,
        },
    };
    act(&session, output)
}

struct Session<'a> {
    checks: &'a JobChecks,
    runner: Runner<'a>,
}

/// A unit under the name it has in the settings.
struct Unit<'a> {
    rule: &'a dyn CheckRule,
    scope: ScopeId,
    label: String,
}

impl Session<'_> {
    fn units(&self) -> Vec<Unit<'_>> {
        let units = self.checks.rules.iter().flat_map(|rule| {
            rule.units().into_iter().map(|name| Unit {
                rule: rule.as_ref(),
                scope: ScopeId::new(rule.rule(), &name),
                label: format!("{} {name}", rule.rule().name()),
            })
        });
        units.collect()
    }

    fn tell_failure(&self, unit: &Unit, code: &str, output: &mut Output) {
        let hint = hint(code, self.checks.job, unit.scope.unit());
        output.say(&format!("실패: {} ({code}): {hint}", unit.label));
    }

    fn warn_of_failure(&self, unit: &Unit, code: &str, output: &mut Output) {
        let hint = hint(code, self.checks.job, unit.scope.unit());
        output.say(&format!(
            "경고: {}: 다음 `run`부터 실패합니다 ({code}): {hint}",
            unit.label
        ));
    }

    fn tell_failures(&self, failures: &[UnitFailure], output: &mut Output) {
        for unit in self.units() {
            if let Some(code) = code_of(failures, &unit) {
                self.tell_failure(&unit, code, output);
            }
        }
    }
}

fn code_of<'a>(failures: &'a [UnitFailure], unit: &Unit) -> Option<&'a str> {
    let failure = failures.iter().find(|failure| failure.scope == unit.scope);
    failure.map(|failure| failure.code.as_str())
}

fn run(session: &Session, output: &mut Output) -> Exit {
    let round = session.runner.run();
    let exit = conclude(&round, output);
    if let Ok(report) = &round.result {
        output.summarize(&format!(
            "새 건 {}, 대기 {}, 실패 {}",
            report.added,
            report.pending,
            report.failures.len()
        ));
        session.tell_failures(&report.failures, output);
    }
    exit
}

fn preview(session: &Session, output: &mut Output) -> Exit {
    let preview = match session.runner.preview() {
        Ok(preview) => preview,
        Err(error) => return tell_round_error(&error, output),
    };
    let failures = &preview.report.failures;
    let mut answer = String::new();
    for unit in session.units() {
        let pending = preview.pending_facts(&unit.scope);
        let failed = code_of(failures, &unit).map(|code| format!(", 실패 {code}"));
        answer += &format!(
            "{}: 대기 {}건{}\n",
            unit.label,
            pending.len(),
            failed.unwrap_or_default()
        );
        let urls = pending.iter().filter_map(|facts| facts.get("url"));
        for url in urls.filter_map(Value::as_str) {
            answer += &format!("  {}\n", escape_unprintable(url));
        }
    }
    output.answer(&answer);
    session.tell_failures(failures, output);
    Exit::of_round(&preview.report.verdict)
}

fn baseline(session: &Session, output: &mut Output) -> Exit {
    let round = session.runner.baseline();
    tell_saved(&round, output);
    if round.created.is_some() {
        output.say(
            "전에 쓰던 처리 기록이 없어진 것이면, 아직 처리하지 않은 이슈도 확인한 것으로 표시됐습니다. 열린 이슈를 직접 확인하세요",
        );
    }
    let marked = match round.result {
        Ok(marked) => marked,
        Err(error) => return tell_round_error(&error, output),
    };
    let mut exit = Exit::OK;
    for unit in session.units() {
        let Some(marked) = marked.iter().find(|marked| marked.scope == unit.scope) else {
            continue;
        };
        let (done, memo) = match &marked.result {
            Ok((BaselineMark::Marked, memo)) => ("지금 있는 것을 확인한 것으로 표시했습니다", memo),
            Ok((BaselineMark::AlreadyMarked, memo)) => ("이미 표시되어 있습니다", memo),
            Ok((BaselineMark::Removed, _)) => {
                output.say(&format!(
                    "실패: {}: 읽는 동안 설정에서 빠져서 표시하지 않았습니다",
                    unit.label
                ));
                exit = Exit::FAILED;
                continue;
            }
            Err(failure) => {
                session.tell_failure(&unit, &failure.code, output);
                exit = Exit::FAILED;
                continue;
            }
        };
        let seen = unit.rule.describe_baseline(memo.as_ref());
        let amount = marked.amount.iter().map(|amount| format!(", {amount}"));
        let amount: String = amount.collect();
        output.answer(&format!("{}: {done} ({seen}{amount})\n", unit.label));
        if let Some(obstacle) = &marked.obstacle {
            session.warn_of_failure(&unit, &obstacle.code, output);
        }
    }
    exit
}
