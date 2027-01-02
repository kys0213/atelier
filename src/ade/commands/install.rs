use super::render;
use crate::ade::core::bots::Bots;
use crate::ade::core::facts::Facts;
use crate::ade::core::install::{Approved, Choices, Installer, Plan};
use crate::ade::core::report::JobReport;
use crate::config::core::key::Key;
pub use crate::shared::dialog::Mode;
use crate::shared::dialog::{
    again, code_of, confirm, only_shown, stopped, unconfirmed, Answer, Declined, FAILED, OK,
    UNCHANGED, USAGE,
};
use crate::shared::output::{Ask, Output};
use crate::shared::text::{is_unprintable, shell_quote};
use crate::sources::orca::Bot;
use std::path::PathBuf;

pub struct Options {
    pub mode: Mode,
    pub bot: Option<String>,
    pub repos: Vec<String>,
}

impl Options {
    /// The command to run again. It asks, whatever this one did.
    pub fn command_line(&self) -> String {
        let mut line = "atelier ade plugin install --orca".to_string();
        if let Some(bot) = &self.bot {
            if bot.contains(is_unprintable) {
                return "(보이지 않는 글자가 있는 인자는 보여 주지 않습니다. 같은 인자로 실행하세요)".to_string();
            }
            line += &format!(" --bot {}", shell_quote(bot));
        }
        for repo in &self.repos {
            line += &format!(" --repo {repo}");
        }
        line
    }
}

pub struct Call<'a> {
    pub installer: Installer<'a>,
    pub options: Options,
    /// Where `gh` and `orca` were found.
    pub gh: Option<PathBuf>,
    pub orca: Option<PathBuf>,
}

pub fn run(call: &Call, ask: &mut dyn Ask, output: &mut Output) -> i32 {
    let ended = install(call, ask, output);
    code_of(ended, output)
}

fn install(call: &Call, ask: &mut dyn Ask, output: &mut Output) -> Result<i32, Declined> {
    let (options, installer) = (&call.options, &call.installer);
    let facts = match Facts::read(installer.outside, installer.files) {
        Ok(facts) => facts,
        Err(unready) => {
            let lines = render::unready(&unready, installer.files);
            return Ok(stopped(&lines, &options.command_line(), output));
        }
    };
    if let Ok(settings) = facts.config.settings() {
        for warning in settings.warnings() {
            output.say(&format!("경고: {warning}"));
        }
    }
    let bots = Bots(&facts.bots);
    let requested = match &options.bot {
        None => None,
        Some(given) => match bots.find(given) {
            Ok(bot) => Some(bot),
            Err(error) => {
                output.say(&render::bot_not_found(given, error));
                output.say(&render::bot_names(&bots.usable()));
                return Ok(USAGE);
            }
        },
    };

    output.print(&render::header(&facts));
    let undecided = match facts.undecided(requested) {
        Ok(jobs) => !jobs.is_empty(),
        Err(problems) => {
            let lines = render::problems(&problems, installer.files);
            return Ok(stopped(&lines, &options.command_line(), output));
        }
    };
    let mut answered = None;
    if undecided && !matches!(options.mode, Mode::Show | Mode::Unasked) {
        let usable = bots.usable();
        if usable.is_empty() {
            let lines = [render::no_bots(&facts.bots)];
            return Ok(stopped(&lines, &options.command_line(), output));
        }
        if options.mode == Mode::Apply {
            output
                .say("오류: 자동화를 맡을 봇을 정할 수 없습니다. `--bot <이름이나 ID>`로 고르세요");
            output.say(&render::bot_names(&usable));
            output.say(UNCHANGED);
            return Ok(USAGE);
        }
        answered = Some(ask_bot(&usable, ask, output)?);
    }
    let mut repos = options.repos.clone();
    if options.mode == Mode::Ask && repos.is_empty() && facts.needs_repos().unwrap_or(false) {
        repos.extend(ask_repo(ask, output)?);
    }

    let choices = Choices {
        requested,
        answered,
        repos,
        gh: call.gh.clone(),
        orca: call.orca.clone(),
    };
    let plan = match Plan::make(&facts, choices) {
        Ok(plan) => plan,
        Err(error) => {
            let lines = render::unplannable(&error, installer.files);
            return Ok(stopped(&lines, &options.command_line(), output));
        }
    };
    output.print(&render::plan(&plan, installer.files));

    let is_unsettled = options.mode == Mode::Unasked && undecided;
    let answer = match options.mode {
        Mode::Show => {
            output.print(&render::standing(&plan.standing()));
            return Ok(only_shown(output));
        }
        _ if !plan.has_changes() && !is_unsettled => {
            let jobs = plan.standing();
            let has_todos = !jobs.iter().all(JobReport::is_finished);
            output.line(if has_todos {
                ""
            } else {
                "\n바꿀 것이 없습니다"
            });
            output.print(&render::reports(&jobs));
            return Ok(finish(&jobs, call, output));
        }
        Mode::Unasked => {
            output.print(&render::standing(&plan.standing()));
            return Ok(unconfirmed(output));
        }
        Mode::Apply => Answer::Yes,
        Mode::Ask => confirm(ask, output),
    };
    let repos = plan.settings().values(Key::Repos);
    let Some(approved) = Approved::by(answer, plan) else {
        return Err(Declined);
    };
    let applied = match installer.apply(approved) {
        Ok(applied) => applied,
        Err(halted) => {
            let lines = render::halted(&halted);
            return Ok(stopped(&lines, &options.command_line(), output));
        }
    };
    if let Some(error) = &applied.unsynced {
        output.say(&format!(
            "경고: 설정을 저장했지만 디스크까지 내려갔는지 확인하지 못했습니다 ({error})"
        ));
    }
    output.line(&format!("\n{}", render::repos(&repos)));
    output.print(&render::reports(&applied.jobs));
    Ok(finish(&applied.jobs, call, output))
}

fn finish(jobs: &[JobReport], call: &Call, output: &mut Output) -> i32 {
    if jobs.iter().all(JobReport::is_finished) {
        return OK;
    }
    if jobs.iter().any(JobReport::is_to_repeat) {
        output.line(&again(&call.options.command_line()));
    }
    let is_read = !output.lost && call.options.mode != Mode::Unasked;
    if is_read {
        if let Err(error) = call.installer.told(jobs) {
            output.line(&render::untold(&error));
        }
    }
    FAILED
}

fn ask_bot<'a>(
    bots: &[&'a Bot],
    ask: &mut dyn Ask,
    output: &mut Output,
) -> Result<&'a Bot, Declined> {
    output.line("\n자동화를 맡을 봇을 고르세요");
    for (index, bot) in bots.iter().enumerate() {
        output.line(&format!("  {}) {}", index + 1, render::bot_to_choose(bot)));
    }
    loop {
        output.print("번호: ");
        let answer = ask.answer().ok_or(Declined)?;
        let number = answer.parse::<usize>().ok();
        let chosen = number.and_then(|number| bots.get(number.checked_sub(1)?));
        match chosen {
            Some(bot) => return Ok(bot),
            None => output.line(&format!("1부터 {}까지의 번호를 적으세요", bots.len())),
        }
    }
}

fn ask_repo(ask: &mut dyn Ask, output: &mut Output) -> Result<Option<String>, Declined> {
    output.line("\n새 이슈를 볼 저장소를 적으세요 (예: owner/repo). 비워 두면 나중에 정합니다");
    loop {
        output.print("저장소: ");
        let answer = ask.answer().ok_or(Declined)?;
        if answer.is_empty() {
            return Ok(None);
        }
        match Key::Repos.validate(std::slice::from_ref(&answer)) {
            Ok(()) => return Ok(Some(answer)),
            Err(reason) => output.line(&reason),
        }
    }
}
