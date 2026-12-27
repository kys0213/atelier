use super::output::Output;
use crate::check::core::engine::{Exit, Round};

/// Tells what happened to the ledger and gives the exit code of the round.
pub fn conclude(round: &Round, output: &mut Output) -> Exit {
    if let Some(path) = &round.created {
        output.say(&format!("새 처리 기록을 만들었습니다: {}", path.display()));
    }
    if let Some(error) = &round.unsynced {
        output.say(&format!(
            "경고: 저장했지만 디스크까지 내려갔는지 확인하지 못했습니다 ({error})"
        ));
    }
    match &round.result {
        Ok(report) => Exit::of_round(&report.verdict),
        Err(error) => {
            output.say(&error.line());
            Exit::LEDGER
        }
    }
}
