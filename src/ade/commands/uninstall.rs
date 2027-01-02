use super::render;
use super::render_uninstall;
use crate::ade::core::install::Approved;
use crate::ade::core::uninstall::{Left, UninstallPlan, Uninstaller};
use crate::shared::dialog::{
    again, code_of, confirm, only_shown, stopped, unconfirmed, Answer, Declined, Mode, FAILED, OK,
};
use crate::shared::output::{Ask, Output};

pub const COMMAND: &str = "atelier ade plugin uninstall --orca";

pub struct Call<'a> {
    pub uninstaller: Uninstaller<'a>,
    pub mode: Mode,
}

pub fn run(call: &Call, ask: &mut dyn Ask, output: &mut Output) -> i32 {
    let ended = uninstall(call, ask, output);
    code_of(ended, output)
}

fn uninstall(call: &Call, ask: &mut dyn Ask, output: &mut Output) -> Result<i32, Declined> {
    let (uninstaller, files) = (&call.uninstaller, call.uninstaller.files);
    let registered = match uninstaller.read() {
        Ok(registered) => registered,
        Err(unready) => return Ok(stopped(&render::unready(&unready, files), COMMAND, output)),
    };
    let plan = UninstallPlan::make(&registered);
    output.print(&render_uninstall::plan(&registered.runtime, &plan));
    let broken = registered.broken.as_ref();
    if let Some(broken) = broken {
        output.line(&render_uninstall::broken(broken, files));
    }

    let answer = match call.mode {
        Mode::Show => return Ok(only_shown(output)),
        _ if !plan.has_changes() => {
            if !plan.needs_user() {
                output.line("\n바꿀 것이 없습니다");
            }
            Answer::Yes
        }
        Mode::Unasked => return Ok(unconfirmed(output)),
        Mode::Apply => Answer::Yes,
        Mode::Ask => confirm(ask, output),
    };
    let approved = Approved::by(answer, plan).ok_or(Declined)?;
    let left = match uninstaller.apply(approved) {
        Ok(left) => left,
        Err(halted) => return Ok(stopped(&render::halted(&halted), COMMAND, output)),
    };
    output.line("");
    output.print(&render_uninstall::report(&left));
    if broken.is_some() || !left.iter().all(Left::is_finished) {
        output.line(&again(COMMAND));
        return Ok(FAILED);
    }
    output.print(render_uninstall::REST);
    Ok(OK)
}
