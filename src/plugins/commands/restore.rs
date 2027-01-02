//! Going back to the old plugin.

use super::change::{approve, halted, refused, Ending};
use super::migrate::{install_old, lost_option, reinstall_command};
use super::place::Tools;
use super::render;
use crate::git::core::guard_registration::UserGuards;
use crate::plugins::core::apply::Applier;
use crate::plugins::core::claude::{
    old_marketplace, old_removal_command, Listed, OldPlugin, Own, OLD_REPOSITORY,
};
use crate::plugins::core::plan::{Plan, Planner, RESTORE};
use crate::plugins::core::record::{Moved, Record};
use crate::plugins::core::settings::Settings;
use crate::plugins::core::state::State;
use crate::shared::dialog::{Mode, FAILED, OK, UNCHANGED};
use crate::shared::output::{Ask, Output};
use crate::status::core::old_plugin::PLUGIN_ID;

pub fn run(
    tools: &Tools,
    mode: Mode,
    ask: &mut dyn Ask,
    output: &mut Output,
) -> Result<i32, Ending> {
    let refuse = |why: &[String], output: &mut Output| refused(why, RESTORE, output);
    let record = tools.record().map_err(|why| refuse(&[why], output))?;
    let Some((record, moved)) = record.and_then(|record| {
        let moved = record.moved.clone()?;
        Some((record, moved))
    }) else {
        output.line(&format!(
            "옛 플러그인에서 옮겨 온 설치가 아니라서 되돌릴 기록이 없습니다. 옛 플러그인을 설치하려면: {}",
            reinstall_command(true)
        ));
        output.line(UNCHANGED);
        return Ok(FAILED);
    };
    let old = match Listed::by(tools.claude, None) {
        Listed::Plugins(plugins) => plugins.old,
        Listed::NoClaude(why) | Listed::Failed(why) => return Err(refuse(&[why], output)),
    };
    let plan = planned(tools, &record, &moved).map_err(|why| refuse(&why, output))?;
    let is_on = old.as_ref().is_some_and(|old| old.is_on);
    if !is_on {
        output.line(&format!(
            "옛 플러그인을 다시 설치합니다: {PLUGIN_ID}. 지금 마켓플레이스에 있는 버전이 설치됩니다"
        ));
    }
    approve(tools, &plan, true, mode, ask, output)?;

    let had_old = old.is_some();
    let old = match old.filter(|old| old.is_on) {
        Some(old) => old,
        None => match install(tools, &moved) {
            Ok(old) => old,
            Err(why) => return Ok(halted(&keep_skills(tools, had_old, &why), RESTORE, output)),
        },
    };
    // Claude Code wrote the settings again.
    let plan = match planned(tools, &record, &moved) {
        Ok(plan) => plan,
        Err(why) => return Ok(halted(&why.join(", "), RESTORE, output)),
    };
    let mut todo = plan.todo.clone();
    let applier = Applier {
        layout: tools.layout,
        disk: tools.disk,
    };
    match applier.uninstall(plan, Some(record)) {
        Ok(done) => output.print(&render::done(&done)),
        Err(why) => return Ok(halted(&why, RESTORE, output)),
    }
    let lost = lost_option(tools, moved.agent_teams);
    let is_whole = lost.is_none();
    todo.extend(lost);
    output.print(&render::todo(&todo));
    tell(tools, &moved, &old, is_whole, output);
    Ok(if todo.is_empty() { OK } else { FAILED })
}

fn planned(tools: &Tools, record: &Record, moved: &Moved) -> Result<Plan, Vec<String>> {
    let planner = Planner {
        layout: tools.layout,
        state: &State::read(tools.layout, &record.written),
        record: Some(record),
        has_old_plugin: false,
    };
    planner.restore(moved)
}

fn install(tools: &Tools, moved: &Moved) -> Result<OldPlugin, String> {
    let plugin: &[&str] = match old_marketplace(tools.claude) {
        Ok(_) => &[PLUGIN_ID],
        Err(_) => &["atelier", "--marketplace", OLD_REPOSITORY],
    };
    install_old(tools.claude, plugin, moved.agent_teams)
}

/// Claude Code loads no skills in place of an old plugin that it finds and does
/// not load. Tells how it ended.
fn keep_skills(tools: &Tools, had_old: bool, why: &str) -> String {
    let Listed::Plugins(plugins) = Listed::by(tools.claude, None) else {
        return format!("옛 플러그인이 켜졌는지 확인하지 못해 새 스킬을 지우지 않았습니다: {why}");
    };
    if plugins.old.is_none() || plugins.own == Some(Own::On) {
        return format!("옛 플러그인이 켜지지 않아 새 스킬을 그대로 둡니다: {why}");
    }
    let is_gone = !had_old && {
        // The list tells whether it worked.
        let _ = tools.claude.uninstall(PLUGIN_ID);
        let listed = Listed::by(tools.claude, None);
        matches!(listed, Listed::Plugins(plugins) if plugins.old.is_none())
    };
    match is_gone {
        true => format!("옛 플러그인이 켜지지 않아 다시 지우고 새 스킬을 그대로 둡니다: {why}"),
        false => format!(
            "옛 플러그인이 켜지지 않고, 그 때문에 새 스킬도 로드되지 않습니다: {why}. 새 스킬을 쓰려면 옛 플러그인을 지우세요: {}",
            old_removal_command()
        ),
    }
}

fn tell(tools: &Tools, moved: &Moved, old: &OldPlugin, is_whole: bool, output: &mut Output) {
    let done = match is_whole {
        true => "으로 되돌렸습니다",
        false => "을 다시 설치했습니다. 할 일이 남았습니다",
    };
    output.line(&format!(
        "\n옛 플러그인 {PLUGIN_ID} {} {done}. 열려 있는 Claude Code 세션은 다시 시작하세요",
        old.version
    ));
    if moved.version != old.version {
        output.line(&format!("옮기기 전에 쓰던 버전은 {} 입니다", moved.version));
    }
    let settings = Settings::read(&tools.layout.settings());
    let has_guard = settings.is_ok_and(|it| it.guards(&[]) != UserGuards::default());
    output.line(match has_guard {
        true => "CLI를 지우지 마세요. 옛 플러그인과 guard가 ~/.local/bin/atelier를 실행합니다",
        false => "CLI를 지우지 마세요. 옛 플러그인이 ~/.local/bin/atelier를 실행합니다\n개인 설정에 guard가 없습니다. 등록하려면: atelier git setup guard --project-dir . --scope user",
    });
}
