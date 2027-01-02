use super::change::{approve, halted, refused, Ending};
use super::migrate::reinstall_command;
use super::place::Tools;
use super::render;
use crate::plugins::core::apply::Applier;
use crate::plugins::core::claude::Listed;
use crate::plugins::core::plan::{Planner, Request, RESTORE, UNINSTALL};
use crate::plugins::core::settings::Settings;
use crate::plugins::core::state::State;
use crate::shared::dialog::{Mode, FAILED, OK};
use crate::shared::output::{Ask, Output};

pub fn run(
    tools: &Tools,
    mode: Mode,
    ask: &mut dyn Ask,
    output: &mut Output,
) -> Result<i32, Ending> {
    let refuse = |why: &[String], output: &mut Output| refused(why, UNINSTALL, output);
    let record = tools.record().map_err(|why| refuse(&[why], output))?;
    let written = record.as_ref().map(|record| record.written.clone());
    let state = State::read(tools.layout, &written.unwrap_or_default());
    let has_old_plugin = match Listed::by(tools.claude, None) {
        Listed::Plugins(plugins) => plugins.has_old(),
        Listed::NoClaude(_) => state.names_old_plugin(),
        Listed::Failed(why) => return Err(refuse(&[why], output)),
    };
    let planner = Planner {
        layout: tools.layout,
        state: &state,
        record: record.as_ref(),
        has_old_plugin,
    };
    let plan = planner
        .plan(&Request::Uninstall)
        .map_err(|why| refuse(&why, output))?;
    let is_installed = record.as_ref().is_some_and(|record| !record.is_removed);
    let has_changes = plan.changes_something() || is_installed;
    let moved = record.as_ref().and_then(|record| record.moved.clone());
    if moved.is_some() && has_old_plugin {
        output.line(&format!(
            "옮기기 전의 규칙까지 되돌리려면 이 명령 대신 실행하세요: {RESTORE}"
        ));
    }
    approve(tools, &plan, has_changes, mode, ask, output)?;

    let has_todo = !plan.todo.is_empty();
    if mode != Mode::Unasked {
        let applier = Applier {
            layout: tools.layout,
            disk: tools.disk,
        };
        match applier.uninstall(plan, record) {
            Ok(done) => output.print(&render::done(&done)),
            Err(why) => return Ok(halted(&why, UNINSTALL, output)),
        }
        if has_changes {
            output.line("\n지웠습니다. 열려 있는 Claude Code 세션은 다시 시작하세요");
        }
    }
    if let (Some(moved), true) = (&moved, has_old_plugin) {
        output.print(&render::rules_before(moved));
    }
    if let Some(moved) = moved.filter(|_| !has_old_plugin) {
        output.line(&format!(
            "옛 플러그인을 다시 쓰려면 아래 명령을 실행하세요. 플러그인만 설치되고 규칙과 guard는 돌아오지 않습니다\n  {}",
            reinstall_command(moved.agent_teams)
        ));
    }
    let has_hooks = tell_hooks(tools, output);
    Ok(if has_todo || has_hooks { FAILED } else { OK })
}

/// Whether a hook that starts the CLI is left. Without the CLI, a guard blocks
/// every edit and command.
fn tell_hooks(tools: &Tools, output: &mut Output) -> bool {
    let path = tools.layout.settings();
    let hooks = match Settings::read(&path) {
        Ok(settings) => settings.hooks_calling_cli(),
        Err(why) => vec![why],
    };
    if hooks.is_empty() {
        output.line(
            "개인 설정에는 atelier를 부르는 hook이 없습니다. 저장소에 등록한 guard가 없으면 CLI를 지워도 됩니다",
        );
        return false;
    }
    let todo = hooks.iter().map(|hook| {
        format!(
            "{} 에 atelier를 부르는 hook이 남아 있습니다. CLI를 지우기 전에 지우세요: {hook}",
            path.display()
        )
    });
    output.print(&render::todo(&todo.collect::<Vec<_>>()));
    true
}
