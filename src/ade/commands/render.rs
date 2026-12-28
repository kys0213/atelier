use crate::ade::core::bots::NotFound;
use crate::ade::core::facts::{Facts, Files, Unready};
use crate::ade::core::install::{Halted, JobPlan, Plan, Unplannable};
use crate::ade::core::outside::{End, INSTALLED};
use crate::ade::core::plan::{Install, Stop, TextStep};
use crate::ade::core::report::{Blocked, Event, JobReport, Kind};
use crate::ade::core::texts::{texts, Texts};
use crate::check::commands::hints::hint_of_gh;
use crate::check::core::engine::Program;
use crate::config::commands::cli::error_lines;
use crate::config::commands::ConfigError;
use crate::config::core::key::Key;
use crate::config::core::settings::Problem;
use crate::shared::store::StoreError;
use crate::shared::text::{escape_unprintable, is_unprintable, shell_quote};
use crate::sources::gh::GhError;
use crate::sources::orca::{Bot, OrcaError, Refusal, Runtime, APP_PATH, PRECHECK_TIMEOUT_SECONDS};

/// Orca lists only the automations of the profile in use.
pub const UNLISTED: &str = "Orca에서 지웠거나 Orca의 profile을 바꾼 것일 수 있습니다. profile을 바꿨으면 등록한 profile에서 실행하세요";

pub fn bot(bot: &Bot) -> String {
    let paused = if bot.paused { " (멈춤)" } else { "" };
    format!("{}{paused}", escape_unprintable(&bot.name))
}

/// Names can be the same.
pub fn bot_to_choose(found: &Bot) -> String {
    format!("{} (ID {})", bot(found), escape_unprintable(&found.id))
}

pub fn bot_names(bots: &[&Bot]) -> String {
    let names: Vec<_> = bots.iter().map(|found| bot_to_choose(found)).collect();
    if names.is_empty() {
        "고를 수 있는 봇이 없습니다".to_string()
    } else {
        format!("고를 수 있는 봇: {}", names.join(", "))
    }
}

pub fn bot_not_found(given: &str, error: NotFound) -> String {
    let reason = match error {
        NotFound::Unknown => "Orca에 이 이름이나 ID의 봇이 없습니다",
        NotFound::Ambiguous => "같은 이름의 봇이 둘 이상입니다. 이름 대신 ID를 적으세요",
        NotFound::Elsewhere => "다른 컴퓨터의 봇입니다. 자동화는 이 컴퓨터의 봇만 맡을 수 있습니다",
        NotFound::Unusable => "이 봇의 ID는 Orca의 명령에 넘길 수 없습니다",
    };
    format!("오류: --bot {given:?}: {reason}")
}

pub fn no_bots(bots: &[Bot]) -> String {
    let why = if bots.is_empty() {
        "Orca에 봇이 없습니다"
    } else {
        "이 컴퓨터의 Orca에 자동화를 맡길 수 있는 봇이 없습니다"
    };
    format!("할 일: {why}. Orca 앱에서 봇을 만드세요")
}

pub fn unready(unready: &Unready, files: &Files) -> Vec<String> {
    match unready {
        Unready::NotInstalled => vec![format!(
            "할 일: ~/{INSTALLED}가 없습니다. 자동화가 이 파일을 실행하니 먼저 설치하세요: curl -fsSL https://github.com/kys0213/atelier/releases/latest/download/install.sh | sh"
        )],
        Unready::OrcaOff => vec!["할 일: Orca가 실행 중이 아닙니다. Orca 앱을 켜세요".to_string()],
        Unready::Orca(OrcaError::NotFound) => vec![
            "할 일: `orca`를 찾을 수 없거나 실행할 수 없습니다. Orca를 설치하세요. 설치했으면 `atelier config set paths.orca <절대 경로>`로 정하세요"
                .to_string(),
            format!("찾아본 곳: 설정의 paths.orca. 정하지 않았으면 PATH와 {APP_PATH}"),
        ],
        Unready::Orca(error) => vec![format!("실패: Orca를 읽지 못했습니다: {}", orca_error(error))],
        Unready::Config(error) => vec![config_error(error)],
        Unready::Settings(found) => problems(found, files),
        Unready::Record(Some(line)) => vec![
            format!("실패: 설치 기록을 쓸 수 없습니다. {line}"),
        ],
        Unready::Record(None) => vec![format!(
            "실패: 설치 기록의 형식이 틀렸습니다: {}",
            files.record.path().display()
        )],
    }
}

fn config_error(error: &StoreError) -> String {
    format!("실패: 설정을 쓸 수 없습니다. {}", error.line())
}

pub fn problems(problems: &[Problem], files: &Files) -> Vec<String> {
    let error = ConfigError::Invalid(problems.to_vec());
    let mut lines = vec!["실패: 설정에 고칠 것이 있습니다".to_string()];
    lines.extend(error_lines(&error, files.config.path()));
    lines
}

pub fn unplannable(error: &Unplannable, files: &Files) -> Vec<String> {
    match error {
        Unplannable::Settings(found) => problems(found, files),
        Unplannable::Refused(refusal) => {
            let added = refusal.added.iter();
            added
                .map(|problem| format!("실패: 설정을 바꿀 수 없습니다: {problem}"))
                .collect()
        }
    }
}

pub fn halted(halted: &Halted) -> Vec<String> {
    vec![match halted {
        Halted::Orca(error) => format!(
            "실패: Orca의 자동화를 다시 읽지 못했습니다: {}",
            orca_error(error)
        ),
        Halted::Changed => {
            "실패: 계획을 보여 준 뒤 Orca의 자동화가 바뀌었습니다. 바뀐 것을 덮어쓰지 않으려고 멈췄습니다"
                .to_string()
        }
        Halted::Config(error) => config_error(error),
    }]
}

pub fn running(runtime: &Runtime) -> String {
    match &runtime.app_version {
        Some(version) => format!("Orca {} 실행 중", escape_unprintable(version)),
        None => "Orca 실행 중".to_string(),
    }
}

pub fn header(facts: &Facts) -> String {
    let github = match &facts.login {
        Ok(login) => format!("GitHub 로그인됨 ({login})"),
        Err(error) => format!("GitHub 계정을 확인하지 못함: {}", gh_error(error)),
    };
    format!("{} · {github}\n", running(&facts.runtime))
}

pub fn plan(plan: &Plan, files: &Files) -> String {
    let mut out = String::from("\n계획\n");
    let config = files.config.path().display();
    if plan.changes().is_empty() {
        out += &format!("  설정 {config}: 그대로\n");
    } else {
        out += &format!("  설정 {config}\n");
        for (key, values) in plan.changes() {
            let value = match key {
                Key::Bot(job) => {
                    let mut jobs = plan.jobs().iter();
                    let chosen = jobs.find(|found| found.job == *job);
                    let name = chosen.and_then(|found| found.bot).map(bot);
                    format!("{} ({})", values.join(" "), name.unwrap_or_default())
                }
                _ => values.join(" "),
            };
            out += &format!("    {} = {}\n", key.name(), escape_unprintable(&value));
        }
    }
    for job in plan.jobs() {
        out += &job_plan(job);
    }
    if plan.jobs().iter().any(JobPlan::has_changes) {
        out += "  변화가 없으면 에이전트를 실행하지 않습니다. 실행된 에이전트는 봇의 권한과 모델로 일합니다\n";
    }
    for line in notes(plan) {
        out += &format!("알림: {line}\n");
    }
    out
}

fn notes(plan: &Plan) -> Vec<String> {
    let facts = plan.facts();
    let mut notes = Vec::new();
    let account = plan.settings().values(Key::Account).into_iter().next();
    match (&account, &facts.login) {
        (None, _) => notes.push(
            "주인의 GitHub 계정(account)을 비워 둡니다. 정할 때까지 모든 새 이슈를 주인에게 \"진행할까요?\"로 묻습니다"
                .to_string(),
        ),
        (Some(account), Ok(login)) if !account.eq_ignore_ascii_case(login) => notes.push(format!(
            "설정의 account({})와 `gh`의 계정({login})이 다릅니다. 설정은 그대로 둡니다",
            escape_unprintable(account)
        )),
        _ => {}
    }
    let others = facts.others();
    if !others.is_empty() {
        let names: Vec<_> = others.iter().map(|name| escape_unprintable(name)).collect();
        notes.push(format!(
            "atelier가 만들지 않은 켜진 자동화가 있습니다. 같은 일을 하는지 확인하세요: {}",
            names.join(", ")
        ));
    }
    notes
}

fn job_plan(plan: &JobPlan) -> String {
    let texts = texts(plan.job);
    let mut out = format!("  자동화 {}: {}\n", texts.name, job_steps(plan).join(", "));
    if plan.undecided {
        out += "    봇: 정하지 않았습니다. `--bot <이름이나 ID>`로 고르세요\n";
    } else if let Some(chosen) = plan.bot {
        out += &format!("    봇: {}\n", bot(chosen));
    }
    match &plan.install {
        Install::Create => {
            out += &format!(
                "    주기: {} (하루 최대 {}회 실행)\n",
                texts.schedule, texts.runs_per_day
            );
            out += &precheck(texts);
            out += &prompt(texts);
        }
        Install::Continue(found) => {
            if found.precheck == TextStep::Replace {
                out += &precheck(texts);
            }
            if found.prompt == TextStep::Replace {
                out += &prompt(texts);
            }
        }
        Install::Gone(_) | Install::Stop(_) => {}
    }
    out
}

fn precheck(texts: &Texts) -> String {
    format!("    사전 확인: {}\n", texts.precheck)
}

fn prompt(texts: &Texts) -> String {
    let lines = texts.prompt.lines();
    let lines: String = lines.map(|line| format!("      {line}\n")).collect();
    format!("    프롬프트:\n{lines}")
}

fn job_steps(plan: &JobPlan) -> Vec<&'static str> {
    let mut steps = Vec::new();
    match &plan.install {
        Install::Create => steps.push("꺼진 채로 만듦"),
        Install::Continue(found) => {
            if found.adopted {
                steps.push("전에 만들다 멈춘 것을 이어받음");
            }
            let texts = [found.prompt, found.precheck];
            if texts.contains(&TextStep::Replace) {
                steps.push("새 글로 바꿈");
            }
            if texts.contains(&TextStep::Record) {
                steps.push("기록만 고침");
            }
            if texts.contains(&TextStep::Unknown) {
                steps.push("새 글로 바꾸다 멈춘 글이 예상과 달라 끔");
            }
        }
        Install::Gone(_) | Install::Stop(_) => {}
    }
    if plan.marks_issues() {
        steps.push("지금 있는 이슈를 확인한 것으로 표시");
    }
    if plan.arms() {
        steps.push("시험한 뒤에 켬");
    }
    if plan.tries() {
        steps.push("켜진 채로 시험");
    }
    if plan.blocked.is_some() {
        steps.push("켜지 않고 둠");
    }
    if steps.is_empty() {
        steps.push("그대로");
    }
    steps
}

pub fn repos(repos: &[String]) -> String {
    if repos.is_empty() {
        "새 이슈를 볼 저장소: 없음".to_string()
    } else {
        format!(
            "새 이슈를 볼 저장소 (--repo는 이 목록에 더합니다): {}",
            repos.join(", ")
        )
    }
}

pub fn untold(error: &StoreError) -> String {
    format!("실패: 설치 기록을 쓰지 못했습니다: {error}")
}

/// What the plan leaves to the user.
pub fn standing(jobs: &[JobReport]) -> String {
    let told = jobs.iter().filter(|report| !report.events.is_empty());
    told.map(report).collect()
}

pub fn reports(jobs: &[JobReport]) -> String {
    jobs.iter().map(report).collect()
}

fn report(report: &JobReport) -> String {
    let state = match report.enabled {
        Some(true) => "켜짐",
        Some(false) => "꺼짐",
        None => "등록되지 않았거나 확인하지 못함",
    };
    let mut out = format!("{}: {state}\n", texts(report.job).name);
    let mut events: Vec<_> = report.events.iter().collect();
    events.sort_by_key(|event| event.kind());
    for found in events {
        let label = match found.kind() {
            Kind::Done => "",
            Kind::Notice => "알림: ",
            Kind::Todo => "할 일: ",
            Kind::Failure => "실패: ",
        };
        out += &format!("  {label}{}\n", event(found, report));
    }
    out
}

pub fn copy(id: &str, name: &str, enabled: bool) -> String {
    let next = if enabled {
        "켜져 있어서 같은 일을 할 수 있습니다. Orca에서 끄거나 지우세요"
    } else {
        "꺼져 있습니다. 쓰지 않으면 Orca에서 지우세요"
    };
    format!(
        "같은 표시의 다른 자동화가 있습니다: {} (ID {}). `install`은 바꾸지 않습니다. {next}",
        escape_unprintable(name),
        escape_unprintable(id)
    )
}

fn event(event: &Event, report: &JobReport) -> String {
    let job = report.job.name();
    match event {
        Event::Created => "만들었습니다".to_string(),
        Event::TextReplaced => "새 글로 바꿨습니다".to_string(),
        Event::Baselined => "지금 있는 이슈를 확인한 것으로 표시했습니다".to_string(),
        Event::TurnedOn => "자동화와 비슷한 환경에서 시험하고 켰습니다".to_string(),
        Event::CheckSaid(action, said) => format!(
            "`atelier check {} {job}`가 알렸습니다{}",
            action.name(),
            indented(said)
        ),
        Event::Tidied => "Orca가 줄바꿈이나 끝의 공백을 바꿔 저장했습니다. 뜻은 같습니다".to_string(),
        Event::TextEdited => "직접 고쳤거나, 고쳤는지 알 수 없는 프롬프트나 사전 확인은 새 글로 바꾸지 않았습니다".to_string(),
        Event::Tried => "켜진 자동화를 비슷한 환경에서 시험했습니다".to_string(),
        Event::LeftCut(id) => format!(
            "켜다가 멈췄거나 Orca에서 끈 것이라 켜지 않았습니다. {}",
            turn_on(id)
        ),
        Event::LeftTold => "켜다가 멈췄거나 Orca에서 끈 것이라 켜지 않았습니다".to_string(),
        Event::LeftOff => "Orca에서 끈 것이라 켜지 않았습니다".to_string(),
        Event::Gone(id) => format!(
            "등록한 자동화가 Orca의 목록에 없어 다시 만들지 않았습니다 (ID {}). {}",
            escape_unprintable(id),
            make_again()
        ),
        Event::Stopped(stop) => stopped(stop),
        Event::Blocked(Blocked::NoRepos) => {
            "새 이슈를 볼 저장소가 없어서 켜지 않았습니다. `--repo <owner/repo>`를 붙이세요".to_string()
        }
        Event::Blocked(Blocked::GitHub(error)) => format!(
            "GitHub 계정을 확인하지 못해서 켜지 않았습니다. {}",
            gh_error(error)
        ),
        Event::HeldForText => {
            "프롬프트나 사전 확인을 직접 고쳤거나, 고쳤는지 알 수 없는 자동화라 켜지 않았습니다. 내용을 확인하고 Orca에서 직접 켜세요"
                .to_string()
        }
        Event::TextUnexplained(id) => format!(
            "새 글로 바꾼 프롬프트나 사전 확인이 옛 글도 새 글도 아닙니다. Orca가 다르게 저장했거나 직접 고쳤을 수 있어 글은 그대로 두고 꺼 두었습니다. 내용을 확인하세요. {}",
            turn_on(id)
        ),
        Event::LeftUntried => {
            "시험을 마치지 못한 자동화를 켜 둔 채로 두었습니다. 위의 이유를 해결하거나 Orca에서 끄세요"
                .to_string()
        }
        Event::OtherBot { held: true } => {
            "자동화의 봇이 고른 봇과 달라서 켜지 않았습니다. Orca에서 봇을 바꾸세요".to_string()
        }
        Event::OtherBot { held: false } => {
            "등록된 봇이 --bot과 다릅니다. 봇은 바꾸지 않았으니 Orca에서 바꾸세요".to_string()
        }
        Event::BotPaused(bot) => format!(
            "봇이 멈춰 있어 자동화가 돌지 않습니다. Orca에서 이 봇을 다시 시작하세요: {} (ID {})",
            escape_unprintable(&bot.name),
            escape_unprintable(&bot.id)
        ),
        Event::Copy { id, name, enabled } => copy(id, name, *enabled),
        Event::CreateRefused { reason, bot } => {
            let next = if bot.contains(is_unprintable) {
                format!(
                    "봇의 ID에 보이지 않는 글자가 있어 대신 실행할 명령을 만들 수 없습니다. 다른 봇을 고르세요: {}",
                    escape_unprintable(bot)
                )
            } else {
                format!(
                    "봇의 대화에 아래 명령을 붙여 넣어 만드세요\n{}",
                    create_command(texts(report.job), bot)
                )
            };
            let reason = refusal(reason.as_ref());
            format!("Orca가 자동화를 만들지 않았습니다{reason}. {next}")
        }
        Event::NotCreated(error) => format!(
            "만든 자동화가 Orca의 목록에 없습니다{}",
            because(error.as_ref())
        ),
        Event::CreateUnknown(error) => format!(
            "만들어졌는지 확인하지 못했습니다: {}",
            orca_error(error)
        ),
        Event::MarkLost(ids) => format!(
            "Orca가 프롬프트의 마지막 줄 {}을 저장하지 않았습니다. Orca에서 이 자동화를 지우세요: {}",
            texts(report.job).mark,
            listed(ids)
        ),
        Event::SeveralCreated(ids) => format!(
            "같은 표시의 자동화가 둘 이상입니다. Orca에서 하나만 남기세요: {}",
            listed(ids)
        ),
        Event::StoredDifferently(id) => format!(
            "Orca가 새 자동화의 프롬프트나 사전 확인을 다르게 저장해서 켜지 않았습니다. 다시 실행하면 새 글로 바꿉니다. 지금 글을 쓰려면 내용을 확인하세요. {}",
            turn_on(id)
        ),
        Event::CreatedOn => "Orca가 새 자동화를 켜진 채로 만들었습니다. 시험하지 않은 것이라 껐습니다".to_string(),
        Event::TextNotReplaced(error) => {
            format!("새 글로 바꾸지 못했습니다{}", because(error.as_ref()))
        }
        Event::TextUnknown(error) => format!(
            "새 글로 바뀌었는지 확인하지 못했습니다: {}",
            orca_error(error)
        ),
        Event::ChangedMeanwhile => {
            "일하는 사이에 Orca에서 자동화의 글, 봇, 켜짐 가운데 하나가 바뀌었습니다. 바뀐 것을 덮어쓰지 않으려고 멈췄습니다"
                .to_string()
        }
        Event::NotReread(error) => format!(
            "바꾸기 전에 자동화를 다시 읽지 못해 그대로 두었습니다: {}",
            orca_error(error)
        ),
        Event::Vanished(id) => format!(
            "일하는 사이에 자동화가 Orca에서 없어졌습니다 (ID {})",
            escape_unprintable(id)
        ),
        Event::BaselineFailed(end) => format!(
            "지금 있는 이슈를 확인한 것으로 표시하지 못했습니다 (`atelier check baseline {job}`){}",
            ended(end)
        ),
        Event::TrialFailed(end) => format!(
            "시험이 실패했습니다 (`atelier check run {job}`){}",
            ended(end)
        ),
        Event::NotTurnedOn(error) => format!("켜지 못했습니다{}", because(error.as_ref())),
        Event::StartUnanswered { id, error } => format!(
            "켜지 못했거나 아직 켜지는 중입니다{}. Orca에서 켜졌는지 확인하세요. {}",
            because(error.as_ref()),
            turn_on(id)
        ),
        Event::TurnOnUnknown(error) => {
            format!("켜졌는지 확인하지 못했습니다: {}", orca_error(error))
        }
        Event::NotTurnedOff(id) => {
            let command = edit_command(id, "--disabled");
            format!(
                "자동화가 꺼졌는지 확인하지 못했습니다 (ID {}). Orca에서 직접 끄세요{command}",
                escape_unprintable(id)
            )
        }
        Event::Unrecorded(line) => format!("설치 기록을 쓰지 못했습니다: {line}"),
    }
}

/// For a registered automation that Orca does not list.
pub fn make_again() -> String {
    format!(
        "{UNLISTED}. 정말 지웠을 때만 `atelier ade plugin uninstall --orca` 뒤에 `atelier ade plugin install --orca`로 다시 만드세요"
    )
}

pub fn turn_on(id: &str) -> String {
    format!(
        "켜려면 Orca에서 직접 켜세요{}",
        edit_command(id, "--enabled")
    )
}

/// Nothing to paste when escaping would make it another ID.
pub fn edit_command(id: &str, flag: &str) -> String {
    if id.contains(is_unprintable) {
        return String::new();
    }
    let id = shell_quote(id);
    format!(". 명령으로는: orca automations edit {id} {flag}")
}

pub fn stopped(stop: &Stop) -> String {
    match stop {
        Stop::NotOurs(id) => format!(
            "atelier의 표시가 있지만 직접 고쳤거나 기록이 없는 자동화가 있어 만들지 않았습니다. 새로 만들려면 Orca에서 먼저 지우세요: {}",
            escape_unprintable(id)
        ),
        Stop::Several(ids) => format!(
            "같은 표시의 자동화가 둘 이상이라 멈췄습니다. Orca에서 하나만 남기거나 모두 지우세요: {}",
            listed(ids)
        ),
        Stop::SameName(ids) => format!(
            "같은 이름의 자동화가 있어 만들지 않았습니다. Orca에서 지우거나 이름을 바꾸세요: {}",
            listed(ids)
        ),
        Stop::BrokenRecord => "설치 기록을 읽을 수 없습니다".to_string(),
        Stop::NewerRecord => "더 새로운 atelier가 쓴 설치 기록입니다".to_string(),
    }
}

pub(super) fn listed(ids: &[String]) -> String {
    let ids: Vec<_> = ids.iter().map(|id| escape_unprintable(id)).collect();
    ids.join(", ")
}

fn create_command(texts: &Texts, bot: &str) -> String {
    let quoted = [
        ("--name", texts.name),
        ("--trigger", texts.schedule),
        ("--prompt", texts.prompt),
        ("--bot", bot),
        ("--runs-in", "new"),
        ("--precheck", texts.precheck),
    ]
    .map(|(flag, value)| format!("{flag} {}", shell_quote(value)));
    format!(
        "orca automations create {} --precheck-timeout {PRECHECK_TIMEOUT_SECONDS} --disabled",
        quoted.join(" ")
    )
}

fn ended(end: &End) -> String {
    let (code, stderr) = match end {
        End::Exited { code, stderr, .. } => (code, stderr),
        End::TimedOut => return format!(": {PRECHECK_TIMEOUT_SECONDS}초 안에 끝나지 않았습니다"),
        End::Lost(reason) => return format!(": {}", escape_unprintable(reason)),
    };
    let code = code.map_or("신호로 끝남".to_string(), |code| {
        format!("종료 코드 {code}")
    });
    format!(": {code}{}", indented(stderr))
}

fn indented(said: &str) -> String {
    let lines = said.lines().filter(|line| !line.trim().is_empty());
    lines
        .map(|line| format!("\n    {}", escape_unprintable(line)))
        .collect()
}

pub(super) fn because(error: Option<&OrcaError>) -> String {
    error.map_or(String::new(), |error| format!(": {}", orca_error(error)))
}

fn refusal(reason: Option<&Refusal>) -> String {
    reason.map_or(String::new(), |reason| {
        let reason = format!("{}: {}", reason.code, reason.message);
        format!(" ({})", escape_unprintable(&reason))
    })
}

pub fn orca_error(error: &OrcaError) -> String {
    match error {
        OrcaError::PathUnusable => "PATH에 `/usr/bin` 같은 절대 경로를 넣으세요".to_string(),
        OrcaError::NotFound => "`orca`를 찾을 수 없거나 실행할 수 없습니다".to_string(),
        OrcaError::TimedOut => "`orca`가 제한 시간 안에 끝나지 않았습니다".to_string(),
        OrcaError::OutputTooLarge => "`orca`의 출력이 너무 큽니다".to_string(),
        OrcaError::Refused(reason) => format!("Orca가 거절했습니다{}", refusal(reason.as_ref())),
        OrcaError::Failed(Some(code)) => format!("`orca`가 종료 코드 {code}로 끝났습니다"),
        OrcaError::Failed(None) => "`orca`가 신호로 끝났습니다".to_string(),
        OrcaError::UnexpectedFormat => {
            "`orca`의 답이 예상과 다릅니다. atelier를 업데이트하세요".to_string()
        }
        OrcaError::Io(kind) => format!("`orca`를 실행하지 못했습니다 ({kind})"),
    }
}

fn gh_error(error: &GhError) -> String {
    let text = match error {
        GhError::Auth => "`gh auth login`으로 로그인하세요",
        GhError::NotFound => return hint_of_gh(&Program::Missing),
        GhError::CannotRun(path) => return hint_of_gh(&Program::CannotRun(path.clone())),
        GhError::PathUnusable => "PATH에 `/usr/bin` 같은 절대 경로를 넣으세요",
        GhError::Network | GhError::TimedOut | GhError::ServerError | GhError::RateLimited => {
            "GitHub의 답을 받지 못했습니다. 잠시 뒤에 다시 실행하세요"
        }
        _ => "`gh api user`를 직접 실행해 원인을 확인하세요",
    };
    text.to_string()
}
