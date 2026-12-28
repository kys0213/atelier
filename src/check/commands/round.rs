use super::output::Output;
use crate::check::core::engine::{Exit, Round, RoundError};
use crate::shared::text::escape_unprintable;

/// Tells what happened to the ledger and gives the exit code of the round.
pub fn conclude(round: &Round, output: &mut Output) -> Exit {
    tell_saved(round, output);
    match &round.result {
        Ok(report) => Exit::of_round(&report.verdict),
        Err(error) => tell_round_error(error, output),
    }
}

/// Tells whether the round made a new ledger, whether it is on the disk, and
/// what work it no longer has.
pub fn tell_saved<T>(round: &Round<T>, output: &mut Output) {
    if let Some(path) = &round.created {
        output.say(&format!("새 처리 기록을 만들었습니다: {}", path.display()));
    }
    if let Some(error) = &round.unsynced {
        output.say(&format!(
            "경고: 저장했지만 디스크까지 내려갔는지 확인하지 못했습니다 ({error})"
        ));
    }
    for forgotten in &round.forgotten {
        output.say(&format!(
            "설정에서 빠져 처리 기록을 지웠습니다: {} {} (대기 {}건, 받아 간 뒤 완료하지 않은 건 {}건). 끝내지 않은 이슈는 직접 확인하세요",
            forgotten.scope.rule().name(),
            escape_unprintable(forgotten.scope.unit()),
            forgotten.pending,
            forgotten.claimed
        ));
    }
}

pub fn tell_round_error(error: &RoundError, output: &mut Output) -> Exit {
    output.say(&error.line());
    match error {
        RoundError::NoUnits => Exit::BAD_CONFIG,
        RoundError::Store(_) | RoundError::Malformed { .. } => Exit::LEDGER,
    }
}
