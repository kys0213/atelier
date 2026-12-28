use super::render::{because, edit_command, listed, orca_error, running, turn_on, UNLISTED};
use crate::ade::core::facts::Files;
use crate::ade::core::plan::{Kept, UninstallStep, Why};
use crate::ade::core::record::Field;
use crate::ade::core::texts::texts;
use crate::ade::core::uninstall::{Broken, Left, Outcome, UninstallPlan};
use crate::shared::text::escape_unprintable;
use crate::sources::orca::Runtime;

/// What an uninstall leaves on this computer.
pub const REST: &str = "\
설정과 처리 기록은 그대로 두었습니다. CLI까지 지우려면 아래 두 곳을 지우세요. guard를 등록했으면 그 등록을 먼저 지우세요
  ~/.local/bin/atelier
  ~/.atelier
";

pub fn plan(runtime: &Runtime, plan: &UninstallPlan) -> String {
    let mut out = format!("{}\n\n계획\n", running(runtime));
    for (job, planned) in plan.jobs() {
        let name = texts(*job).name;
        for step in &planned.steps {
            out += &format!("  자동화 {}\n", planned_step(name, step));
        }
        if planned.steps.is_empty() {
            out += &if planned.forgets {
                format!("  자동화 {name}: 목록에 없음. 설치 기록만 지움. {UNLISTED}\n")
            } else {
                format!("  자동화 {name}: 없음\n")
            };
        }
    }
    if plan.removes() {
        out += "  자동화를 지우면 Orca의 실행 기록도 함께 지워집니다\n";
    }
    out
}

fn planned_step(name: &str, step: &UninstallStep) -> String {
    match step {
        UninstallStep::Remove { id } => format!("{}: 지움", with_id(name, id)),
        UninstallStep::TurnOff(kept) => {
            let what = with_id(&kept.name, &kept.id);
            format!("{what}: 끄기만 함. {}", reason(&kept.why))
        }
        UninstallStep::LeaveOff(kept) => {
            let what = with_id(&kept.name, &kept.id);
            format!("{what}: 이미 꺼져 있어 그대로 둠. {}", reason(&kept.why))
        }
        UninstallStep::LeaveSameName(ids) => format!("{name}: {}", same_name(ids)),
        UninstallStep::Stop(stop) => format!("{name}: {}", several(&stop.clone().into_ids())),
    }
}

pub fn broken(broken: &Broken, files: &Files) -> String {
    let line = broken.0.clone().unwrap_or_else(|| {
        let path = files.record.path().display();
        format!("{path}: 형식이 틀렸습니다")
    });
    format!(
        "할 일: 설치 기록을 쓸 수 없어 자동화를 지우지 않고 끄기만 합니다. {line}\n  Orca에서 자동화를 직접 정리한 뒤 이 파일을 지우세요"
    )
}

pub fn report(jobs: &[Left]) -> String {
    jobs.iter().map(left).collect()
}

fn left(left: &Left) -> String {
    let name = texts(left.job).name;
    let outcomes = left.outcomes.iter();
    let mut out: String = outcomes.map(|found| outcome(name, found)).collect();
    if left.outcomes.is_empty() {
        out += &if left.forgotten {
            format!("{name}: 자동화가 목록에 없어 설치 기록만 지웠습니다. {UNLISTED}\n")
        } else {
            format!("{name}: 등록된 자동화가 없습니다\n")
        };
    }
    if let Some(line) = &left.unrecorded {
        out += &format!("실패: {name}: 설치 기록을 쓰지 못했습니다: {line}\n");
    }
    out
}

fn outcome(name: &str, outcome: &Outcome) -> String {
    match outcome {
        Outcome::Removed { id } => format!("지운 자동화: {}\n", with_id(name, id)),
        Outcome::TurnedOff(kept) => format!(
            "끄기만 한 자동화: {}\n{}",
            with_id(&kept.name, &kept.id),
            told(kept)
        ),
        Outcome::LeftOff(kept) => format!(
            "그대로 둔 자동화: {}. 이미 꺼져 있습니다\n{}",
            with_id(&kept.name, &kept.id),
            told(kept)
        ),
        Outcome::LeftSameName(ids) => format!("그대로 둔 자동화: {name}. {}\n", same_name(ids)),
        Outcome::Several(ids) => format!("할 일: {name}: {}\n", several(ids)),
        Outcome::ChangedMeanwhile { id } => format!(
            "실패: {}: 일하는 사이에 Orca에서 바뀌었습니다. 바뀐 것을 잃지 않으려고 그대로 두었습니다\n",
            with_id(name, id)
        ),
        Outcome::NotReread { id, error } => format!(
            "실패: {}: 자동화를 다시 읽지 못해 그대로 두었습니다: {}\n",
            with_id(name, id),
            orca_error(error)
        ),
        Outcome::NotRemoved { id, error } => format!(
            "실패: {}: 지웠는지 확인하지 못했거나 지우지 못했습니다{}\n  Orca에서 직접 지우거나 끄세요\n",
            with_id(name, id),
            because(error.as_ref())
        ),
        Outcome::NotTurnedOff { id, error } => format!(
            "실패: {}: 껐는지 확인하지 못했거나 끄지 못했습니다{}\n  Orca에서 직접 끄세요{}\n",
            with_id(name, id),
            because(error.as_ref()),
            edit_command(id, "--disabled")
        ),
    }
}

fn told(kept: &Kept) -> String {
    format!(
        "  알림: {}. 다시 install하려면 이 자동화를 Orca에서 먼저 지우세요\n  {}\n",
        reason(&kept.why),
        turn_on(&kept.id)
    )
}

fn reason(why: &Why) -> String {
    match why {
        Why::Unrecorded => "설치 기록으로 고쳤는지 알 수 없어 지우지 않습니다".to_string(),
        Why::Changed(fields) => changed(fields),
    }
}

pub fn changed(fields: &[Field]) -> String {
    let names: Vec<_> = fields.iter().map(|field| label(*field)).collect();
    format!("직접 고친 값: {}", names.join(", "))
}

fn label(field: Field) -> &'static str {
    match field {
        Field::Name => "이름",
        Field::Prompt => "프롬프트",
        Field::Precheck => "사전 확인",
        Field::Schedule => "주기",
        Field::Bot => "봇",
        Field::Model => "모델",
        Field::Others => "그 밖의 설정",
    }
}

fn same_name(ids: &[String]) -> String {
    format!(
        "이름은 같지만 atelier의 표시가 없어 건드리지 않습니다 (ID {})",
        listed(ids)
    )
}

fn several(ids: &[String]) -> String {
    format!(
        "같은 표시의 자동화가 둘 이상이라 건드리지 않습니다. Orca에서 직접 지우세요 (ID {})",
        listed(ids)
    )
}

fn with_id(name: &str, id: &str) -> String {
    let (name, id) = (escape_unprintable(name), escape_unprintable(id));
    format!("{name} (ID {id})")
}
