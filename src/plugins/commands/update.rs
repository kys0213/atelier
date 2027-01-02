use super::change::{approve, halted, refused, Ending};
use super::install::ended;
use super::place::Tools;
use super::render;
use crate::plugins::core::apply::Applier;
use crate::plugins::core::claude::{check_loads, Listed};
use crate::plugins::core::plan::{FolderChange, Planner, Request, INSTALL};
use crate::plugins::core::state::{Link, State};
use crate::shared::dialog::{Mode, FAILED, OK};
use crate::shared::output::{Ask, Output};

const COMMAND: &str = "atelier plugins update";

pub fn run(
    tools: &Tools,
    mode: Mode,
    ask: &mut dyn Ask,
    output: &mut Output,
) -> Result<i32, Ending> {
    let refuse = |why: &[String], output: &mut Output| refused(why, COMMAND, output);
    let record = tools.record().map_err(|why| refuse(&[why], output))?;
    let Some(record) = record.filter(|record| !record.is_removed) else {
        return Ok(unrecorded(tools, output));
    };
    if record.is_moving() {
        let why = "옛 플러그인에서 옮기는 일이 끝나지 않았습니다".to_string();
        return Err(refused(&[why], INSTALL, output));
    }
    let state = State::read(tools.layout, &record.written);
    let (has_old_plugin, has_claude) = match Listed::by(tools.claude, None) {
        Listed::Plugins(plugins) => (plugins.has_old(), true),
        Listed::NoClaude(_) => (state.names_old_plugin(), false),
        Listed::Failed(why) => return Err(refuse(&[why], output)),
    };
    let planner = Planner {
        layout: tools.layout,
        state: &state,
        record: Some(&record),
        has_old_plugin,
    };
    let plan = planner
        .plan(&Request::Update)
        .map_err(|why| refuse(&why, output))?;
    if let (FolderChange::Use(files), true) = (&plan.folder, has_claude) {
        check_loads(tools.claude, files).map_err(|why| refuse(&[why], output))?;
    }

    output.line(&format!(
        "Claude Code에 놓은 것: {}",
        render::chosen(&plan.items)
    ));
    let has_changes = plan.changes_something();
    approve(tools, &plan, has_changes, mode, ask, output)?;
    if mode == Mode::Unasked {
        return Ok(ended(tools, &plan.todo, output));
    }
    let applier = Applier {
        layout: tools.layout,
        disk: tools.disk,
    };
    let todo = plan.todo.clone();
    match applier.install(plan, record) {
        Ok(done) => output.print(&render::done(&done)),
        Err(why) => return Ok(halted(&why, COMMAND, output)),
    }
    if has_changes {
        output.line("\n갱신했습니다. 열려 있는 Claude Code 세션은 다시 시작해야 새 내용을 씁니다");
    }
    Ok(ended(tools, &todo, output))
}

/// What is there is then unknown, so it cannot be brought up to date.
fn unrecorded(tools: &Tools, output: &mut Output) -> i32 {
    let state = State::read(tools.layout, &Default::default());
    match state.link {
        Link::Own(_) | Link::Broken => {
            output.line(&format!(
                "스킬은 있지만 설치 기록이 없어 무엇을 골랐는지 알 수 없습니다. 다시 놓으려면: {INSTALL}"
            ));
            FAILED
        }
        Link::None | Link::Other | Link::Unreadable(_) => {
            output.line(&format!(
                "`plugins`로 설치한 것이 없어 바꿀 것이 없습니다. 설치하려면: {INSTALL}"
            ));
            OK
        }
    }
}
