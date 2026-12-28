use crate::ade::commands::render::{copy, make_again, orca_error, stopped, turn_on, unready};
use crate::ade::commands::render_uninstall::changed;
use crate::ade::core::facts::Files;
use crate::ade::core::texts::texts;
use crate::check::core::engine::Exit;
use crate::config::core::key::Job;
use crate::shared::clock::{local_time, Clock};
use crate::shared::text::escape_unprintable;
use crate::sources::orca::Orca;
use crate::status::core::registration::{
    Checked, Copied, Failing, JobStatus, Missing, Note, Registration, Runs, Skipping, State,
    Unstarted,
};

pub const TITLE: &str = "Orca 자동화";
const INSTALL: &str = "atelier ade plugin install --orca";

pub struct Place<'a> {
    pub files: &'a Files,
    pub orca: &'a dyn Orca,
    pub clock: &'a dyn Clock,
    /// The set variables that make `orca` answer for another computer.
    pub elsewhere: Vec<&'static str>,
}

pub fn section(place: &Place) -> String {
    let read = Registration::read(place.files, place.orca, place.clock);
    let mut lines = Vec::new();
    if !place.elsewhere.is_empty() {
        lines.push(format!(
            "알림: {} 값을 무시하고 이 컴퓨터의 상태를 보여 줍니다",
            place.elsewhere.join(", ")
        ));
    }
    let failures = [read.settings.as_ref().err(), read.record.as_ref().err()];
    for failure in failures.into_iter().flatten().chain(&read.orca) {
        lines.extend(unready(failure, place.files));
    }
    let warnings = read.settings.iter().flat_map(|known| known.warnings());
    lines.extend(warnings.map(|warning| format!("경고: {warning}")));

    let now = place.clock.now();
    let told: Vec<_> = read.jobs.iter().map(|found| job(found, now)).collect();
    for found in &told {
        lines.push(found.line.clone());
        let details = found.notices.iter().chain(&found.todos);
        lines.extend(details.map(|line| format!("  {line}")));
    }
    let has_runs = |found: &JobStatus| !matches!(found.runs, Some(Err(_)));
    let has_started = |found: &JobStatus| found.unstarted().is_none();
    let is_read = read.settings.is_ok()
        && read.record.is_ok()
        && read.orca.is_none()
        && read.jobs.iter().all(has_runs);
    if read.jobs.is_empty() {
        lines.push(format!("등록하지 않았습니다. 등록하려면: {INSTALL}"));
    } else if is_read
        && read.jobs.iter().all(has_started)
        && told.iter().all(|found| found.todos.is_empty())
    {
        lines.push("할 일 없음".to_string());
    }
    let lines: String = lines.iter().map(|line| format!("  {line}\n")).collect();
    format!("{TITLE}\n{lines}")
}

#[derive(Default)]
struct Told {
    line: String,
    notices: Vec<String>,
    todos: Vec<String>,
}

impl Told {
    fn notice(&mut self, line: impl std::fmt::Display) {
        self.notices.push(format!("알림: {line}"));
    }

    fn todo(&mut self, line: impl std::fmt::Display) {
        self.todos.push(format!("할 일: {line}"));
    }
}

fn job(found: &JobStatus, now: u64) -> Told {
    let mut told = Told::default();
    let state = match &found.state {
        State::Unknown => "켜짐을 확인하지 못함",
        State::NotRegistered => "등록되지 않음",
        State::Gone(_) => "목록에 없음",
        State::Stopped(_) => "정하지 못함",
        State::Found { enabled: true, .. } => "켜짐",
        State::Found { enabled: false, .. } => "꺼짐",
    };
    let checked = checked(found, now, &mut told);
    told.line = format!("{}: {state} · {checked}", texts(found.job).name);
    match &found.runs {
        Some(Ok(Runs {
            started,
            failed,
            skipped,
            ..
        })) => {
            let failed = match failed {
                0 => String::new(),
                failed => format!(", 시작 실패 {failed}회"),
            };
            told.notices.push(format!(
                "Orca의 최근 기록: 에이전트 실행 {started}회{failed}, 건너뜀 {skipped}회 (Orca가 건너뛴 기록을 일부만 보관해서 건너뛴 수는 정확하지 않습니다)"
            ));
        }
        Some(Err(error)) => told.notice(format!(
            "Orca의 실행 기록을 읽지 못했습니다: {}",
            orca_error(error)
        )),
        None => {}
    }
    match found.unstarted() {
        Some(Unstarted::Round) => told.todo(
            "Orca가 최근 회차를 시작하지 못했습니다. Orca에서 봇이 멈춰 있는지, 실행 기록의 이유가 무엇인지 보세요. 고치면 다음 회차 뒤에 이 할 일이 사라집니다",
        ),
        Some(Unstarted::Agent) => told.notice(
            "Orca가 최근 회차에서 에이전트를 시작하지 못했습니다. Orca의 실행 기록에서 이유를 보세요. 다음 회차가 시작에 성공하면 이 알림이 사라집니다",
        ),
        None => {}
    }
    for check in &found.failing.checks {
        told.todo(format!(
            "{} 확인이 {}부터 실패합니다: {} (code {}). 이유를 보세요: {}",
            check.rule.name(),
            local_time(check.since, now),
            escape_unprintable(&check.unit),
            escape_unprintable(&check.code),
            preview(found.job)
        ));
    }
    match found.skipping {
        Skipping::Nothing => {}
        Skipping::Some => told.todo(
            "이 버전이 모르는 점검을 건너뜁니다. 점검의 이름과 할 일은 위의 경고에 있습니다",
        ),
        Skipping::All => told.todo(
            "이 버전이 아는 점검이 없어 확인이 멈춰 있습니다. 점검의 이름과 할 일은 위의 경고에 있습니다",
        ),
    }
    if let Some(unclaimed) = &found.unclaimed {
        let next = if unclaimed.cannot_start {
            "설정 때문에 확인이 시작하지 못하니 함께 나온 설정의 할 일부터 하세요"
        } else {
            "Orca에서 이 자동화가 켜져 있는지, 봇이 `atelier` 명령을 실행할 권한이 있는지 실행 기록으로 확인하세요"
        };
        told.todo(format!(
            "처리할 건을 {}부터 아무도 가져가지 않습니다. {next}",
            local_time(unclaimed.since, now)
        ));
    }
    if found.is_quiet {
        told.todo(format!(
            "켜져 있지만 24시간 넘게 끝난 확인이 없습니다. Orca에서 이 자동화의 실행 기록을 보세요. 확인만 해 보려면: {}",
            preview(found.job)
        ));
    }
    for Copied { id, name, enabled } in &found.copies {
        let line = copy(id, name, *enabled);
        if *enabled {
            told.todo(line);
        } else {
            told.notice(line);
        }
    }
    match &found.state {
        State::Unknown => {}
        State::NotRegistered => told.todo(format!("등록하세요: {INSTALL}")),
        State::Gone(id) => told.notice(format!(
            "등록한 자동화가 Orca의 목록에 없습니다 (ID {}). {}",
            escape_unprintable(id),
            make_again()
        )),
        State::Stopped(stop) => told.todo(stopped(stop)),
        State::Found { id, notes, .. } => {
            for note in notes {
                tell(note, id, &mut told);
            }
        }
    }
    for missing in &found.missing {
        match missing {
            Missing::Checks => told.todo(format!(
                "점검 목록이 비어 있어 확인이 멈춰 있습니다. 기본 점검으로 되돌리려면: atelier config set jobs.{}.checks --unset",
                found.job.name()
            )),
            Missing::Repos => told.todo(format!(
                "새 이슈를 볼 저장소가 없습니다. 더하세요: {INSTALL} --repo <owner/repo>"
            )),
            Missing::Baseline => told.todo(format!(
                "기준이 없는 저장소가 있습니다. 지금 있는 이슈를 확인한 것으로 표시하세요: atelier check baseline {}",
                found.job.name()
            )),
            Missing::Account => told.notice(
                "주인의 GitHub 계정이 비어 있어 모든 새 이슈를 주인에게 묻습니다. 정하려면: atelier config set account <이름>",
            ),
        }
    }
    told
}

fn preview(job: Job) -> String {
    format!("atelier check preview {}", job.name())
}

fn tell(note: &Note, id: &str, told: &mut Told) {
    match note {
        Note::TurnedOff => told.notice(format!("Orca에서 끈 자동화입니다. {}", turn_on(id))),
        Note::LeftOff => told.notice(format!(
            "켜다가 멈췄거나 Orca에서 끈 자동화입니다. {}",
            turn_on(id)
        )),
        Note::Changed(fields) => told.notice(format!(
            "{}. `install`은 고친 값을 바꾸지 않습니다. 새로 만들려면 `atelier ade plugin uninstall --orca`를 실행하고 Orca에서 지운 뒤 `{INSTALL}`를 실행하세요",
            changed(fields)
        )),
        Note::OldText => told.todo(format!(
            "프롬프트나 사전 확인이 옛 글입니다. 새 글로 바꾸세요: {INSTALL}"
        )),
        Note::Unfinished => told.todo(format!("등록을 마치지 못했습니다. 이어서 하세요: {INSTALL}")),
        Note::TurnOn => told.todo(format!(
            "켜는 일을 마치지 못했습니다. 내용을 확인하세요. {}",
            turn_on(id)
        )),
    }
}

fn checked(found: &JobStatus, now: u64, told: &mut Told) -> String {
    let last = match &found.checked {
        Checked::Never => return "확인한 적 없음".to_string(),
        Checked::Unreadable(line) => {
            let line = escape_unprintable(line);
            told.todo(format!("처리 기록을 읽을 수 없습니다. {line}"));
            return "마지막 확인을 알 수 없음".to_string();
        }
        Checked::Ended(last) => last,
    };
    let result = match last.exit {
        0 => "처리할 건이 있음".to_string(),
        1 => "변화 없음".to_string(),
        code if Exit::BAD_CONFIG.code() == code => {
            "아는 점검에는 변화 없음, 모르는 점검은 건너뜀".to_string()
        }
        code => {
            let Failing { checks, passing } = &found.failing;
            if Exit::FAILED.code() == code && checks.is_empty() && *passing > 0 {
                told.notice(
                    "마지막 확인이 실패했습니다. 잠깐의 실패일 수 있어 다음 확인을 기다립니다",
                );
            } else if checks.is_empty() && found.state.is_watched() {
                told.todo(format!(
                    "마지막 확인이 실패했습니다. 이유를 보세요: {}",
                    preview(found.job)
                ));
            }
            format!("실패 (종료 코드 {code})")
        }
    };
    format!("{} 확인 · {result}", local_time(last.at, now))
}
