use super::guide::guide;
use super::handout::{ack, due};
use super::hints::hint;
use super::job::{parse_job, JobChecks};
use super::output::{guarded, Output};
use super::round::{conclude, tell_round_error, tell_saved, tell_verdict, unfinished};
use super::session::{failure_of, Session};
use super::wake::RunCall;
use crate::check::core::engine::{AckResult, BaselineMark, Exit, MarkedUnit, Runner};
use crate::check::core::rules::CheckRule;
use crate::config::core::checks::show_check;
use crate::config::core::key::Job;
use crate::shared::clock::SystemClock;
use crate::shared::panic::hide_panic_messages;
use crate::shared::store::LOCK_WAIT;
use crate::shared::text::escape_unprintable;
use clap::{Parser, Subcommand, ValueEnum};
use serde_json::{Map, Value};
use std::io;

#[derive(Parser)]
#[command(
    name = "check",
    version,
    about = "Find work without an AI agent (exit 0: work waits, 1: no change, 2 or more: failure)",
    after_help = "Limits:\n  A GitHub repo with more than 1000 open issues is not supported in 1.0. It fails with too_many_issues, and the other repos are still checked.\n\nUnknown checks:\n  When the settings name a check that this version does not know, `run` skips it and ends with 3 where it would end with 1.\n\nRemoving a repo from the settings:\n  Finish its waiting items first: the next run or baseline drops its records. After you add it back, `baseline` marks every open issue as seen, so look at those yourself.",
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
        /// On failure, exit 0 to wake the agent, at most once in 50 minutes
        /// for the same job and exit code. A later version may change the 50
        /// minutes
        #[arg(long)]
        wake_on_failure: bool,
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
    /// Hand out waiting work once, as JSON
    Due {
        /// intake or health
        job: String,
    },
    /// Record handed out work as done
    Ack {
        /// intake or health
        job: String,
        /// Keys from `due`
        #[arg(required = true)]
        keys: Vec<String>,
        /// What was done about them
        #[arg(long, value_enum)]
        result: Option<GivenResult>,
    },
    /// Print the steps for the agent that handles the work
    Guide {
        /// intake or health
        job: String,
    },
}

impl Commands {
    fn run_call(&self) -> Option<RunCall> {
        match self {
            Commands::Run {
                job,
                wake_on_failure,
            } => Some(RunCall {
                job: job.clone(),
                wake_on_failure: *wake_on_failure,
            }),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum GivenResult {
    /// Something was done
    Acted,
    /// Looked at, nothing to do
    Checked,
}

impl From<GivenResult> for AckResult {
    fn from(given: GivenResult) -> Self {
        match given {
            GivenResult::Acted => AckResult::Acted,
            GivenResult::Checked => AckResult::Checked,
        }
    }
}

/// `argv` includes the leading program name.
pub fn run_from<I, T>(argv: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    hide_panic_messages();
    let mut call = None;
    let exit = guarded(
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
        |output| match Cli::try_parse_from(argv) {
            Ok(cli) => {
                call = cli.command.run_call();
                execute(cli.command, output)
            }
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
    let settled = call.map(|call| {
        guarded(
            &mut io::stdout().lock(),
            &mut io::stderr().lock(),
            |output| call.settle(exit, std::env::var_os("HOME"), &SystemClock, output),
        )
    });
    settled.unwrap_or(exit).code().into()
}

fn execute(command: Commands, output: &mut Output) -> Exit {
    type Act = Box<dyn FnOnce(&Session, &mut Output) -> Exit>;
    let (job, act): (_, Act) = match command {
        Commands::Run { job, .. } => (job, Box::new(run)),
        Commands::Baseline { job } => (job, Box::new(baseline)),
        Commands::Preview { job } => (job, Box::new(preview)),
        Commands::Due { job } => (job, Box::new(due)),
        Commands::Ack { job, keys, result } => (
            job,
            Box::new(move |session, output| {
                ack(session, &keys, result.map(AckResult::from), output)
            }),
        ),
        Commands::Guide { job } => {
            return match parse_job(&job) {
                Ok(job) => guide(job, output),
                Err(line) => {
                    output.say(&line);
                    Exit::BAD_CONFIG
                }
            }
        }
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
            skips_checks: !checks.skipped_checks.is_empty(),
        },
    };
    act(&session, output)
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
        session.tell_ongoing(output);
    }
    exit
}

fn preview(session: &Session, output: &mut Output) -> Exit {
    let preview = match session.runner.preview() {
        Ok(preview) => preview,
        Err(error) => return tell_round_error(&error, output),
    };
    for forgotten in &preview.forgotten {
        output.say(&format!(
            "다음 `run`이나 `baseline`이 처리 기록을 지웁니다: {}. 저장소를 설정에 다시 넣으면 지우지 않습니다",
            unfinished(forgotten)
        ));
    }
    let failures = &preview.report.failures;
    let mut answer = String::new();
    for unit in session.units() {
        let pending = preview.pending_facts(&unit.scope);
        let failed = failure_of(failures, &unit);
        let failed = failed.map(|failure| format!(", 실패 {}", failure.code));
        answer += &format!(
            "{}: 대기 {}건{}\n",
            unit.label(),
            pending.len(),
            failed.unwrap_or_default()
        );
        for line in pending
            .into_iter()
            .filter_map(|facts| describe(session, facts))
        {
            answer += &format!("  {}\n", escape_unprintable(&line));
        }
    }
    output.answer(&answer);
    session.tell_failures(failures, output);
    tell_verdict(&preview.report.verdict, output)
}

/// An item in a line, without text that other people wrote.
fn describe(session: &Session, facts: &Map<String, Value>) -> Option<String> {
    let text = |name| facts.get(name).and_then(Value::as_str);
    if let Some(url) = text("url") {
        return Some(url.to_string());
    }
    let (job, code) = (Job::parse(text("job")?)?, text("code")?);
    let unit = text("failed_unit");
    let failed = match (text("rule"), unit, text("check")) {
        (Some(rule), Some(unit), _) => format!("{rule} {unit}"),
        (None, _, Some(check)) => format!("{} {}", job.name(), show_check(check)),
        _ => job.name().to_string(),
    };
    let hint = match (text("rule"), unit) {
        (Some(_), Some(unit)) => hint(code, job, unit),
        _ => session.hint_of_job(code, job),
    };
    Some(format!("{failed} ({code}): {hint}"))
}

fn baseline(session: &Session, output: &mut Output) -> Exit {
    let round = session.runner.baseline();
    tell_saved(&round, output);
    let marked = match round.result {
        Ok(marked) => marked,
        Err(error) => return tell_round_error(&error, output),
    };
    if marked.is_empty() {
        output.answer(&format!(
            "{}에는 기준이 필요한 점검이 없습니다\n",
            session.checks.job.name()
        ));
        return Exit::OK;
    }
    let remade = |unit: &MarkedUnit| matches!(unit.result, Ok((BaselineMark::Remade, _)));
    if round.created.is_some() || marked.iter().any(remade) {
        output.say(
            "아직 처리하지 않은 이슈도 확인한 것으로 표시됐을 수 있습니다. 전에 쓰던 처리 기록이 없어졌거나 기준을 다시 만들었으면 열린 이슈를 직접 확인하세요",
        );
    }
    let mut exit = Exit::OK;
    for unit in session.units() {
        let Some(marked) = marked.iter().find(|marked| marked.scope == unit.scope) else {
            continue;
        };
        let (done, memo) = match &marked.result {
            Ok((BaselineMark::Marked, memo)) => ("지금 있는 것을 확인한 것으로 표시했습니다", memo),
            Ok((BaselineMark::Remade, memo)) => ("읽을 수 없는 기준을 다시 만들었습니다", memo),
            Ok((BaselineMark::AlreadyMarked, memo)) => ("이미 표시되어 있습니다", memo),
            Ok((BaselineMark::Removed, _)) => {
                output.say(&format!(
                    "실패: {}: 읽는 동안 설정에서 빠져서 표시하지 않았습니다",
                    unit.label()
                ));
                exit = Exit::FAILED;
                continue;
            }
            Err(failure) => {
                let gh = failure.program.as_ref();
                session.tell_failure(&unit, failure.code.name(), gh, output);
                exit = Exit::FAILED;
                continue;
            }
        };
        let seen = unit.rule.describe_baseline(memo.as_ref());
        let amount = marked.amount.clone();
        let seen: Vec<_> = seen.into_iter().chain(amount).collect();
        let seen = if seen.is_empty() {
            String::new()
        } else {
            format!(" ({})", seen.join(", "))
        };
        output.answer(&format!("{}: {done}{seen}\n", unit.label()));
    }
    output.say(&format!(
        "다음 `run`의 결과는 `atelier check preview {}`로 미리 볼 수 있습니다",
        session.checks.job.name()
    ));
    exit
}
