use super::change::{approve, halted, refused, Ending};
use super::place::Tools;
use super::render;
use super::status;
use crate::plugins::core::apply::Applier;
use crate::plugins::core::claude::{check_loads, Listed};
use crate::plugins::core::item::{names, Item, Items};
use crate::plugins::core::plan::{FolderChange, Plan, Planner, Request, INSTALL};
use crate::plugins::core::record::Record;
use crate::plugins::core::state::State;
use crate::shared::dialog::{Declined, Mode, FAILED};
use crate::shared::output::{Ask, Output};

pub struct Options {
    pub mode: Mode,
    pub with: Items,
    pub without: Items,
}

impl Options {
    fn command_line(&self) -> String {
        let mut command = INSTALL.to_string();
        for (flag, items) in [("--with", &self.with), ("--without", &self.without)] {
            if !items.is_empty() {
                command += &format!(" {flag} {}", names(items).replace(' ', ""));
            }
        }
        command
    }
}

pub fn run(
    tools: &Tools,
    options: &Options,
    ask: &mut dyn Ask,
    output: &mut Output,
) -> Result<i32, Ending> {
    let command = options.command_line();
    let refuse = |why: &[String], output: &mut Output| refused(why, &command, output);
    let record = tools.record().map_err(|why| refuse(&[why], output))?;
    let written = record.as_ref().map(|record| record.written.clone());
    let state = State::read(tools.layout, &written.unwrap_or_default());
    let wrong = unready(tools, &state);
    if !wrong.is_empty() {
        return Err(refuse(&wrong, output));
    }

    let installed = record.as_ref().filter(|record| !record.is_removed);
    let is_first = installed.is_none();
    let before = match installed {
        Some(record) => record.items(),
        None => state.unchanged(),
    };
    let asks = is_first
        && options.mode == Mode::Ask
        && options.with.is_empty()
        && options.without.is_empty();
    let added = match asks {
        true => asked(&before, ask, output)?,
        false => options.with.clone(),
    };
    let wanted: Items = before.union(&added).copied().collect();
    let items: Items = wanted.difference(&options.without).copied().collect();
    let request = Request::Install {
        dropped: options.without.clone(),
        items,
    };
    let planner = Planner {
        layout: tools.layout,
        state: &state,
        record: record.as_ref(),
        has_old_plugin: false,
    };
    let plan = planner.plan(&request).map_err(|why| refuse(&why, output))?;
    if let FolderChange::Use(files) = &plan.folder {
        check_loads(tools.claude, files).map_err(|why| refuse(&[why], output))?;
    }

    output.line(&format!(
        "Claude Code에 놓는 것: {}",
        render::chosen(&plan.items)
    ));
    if is_first && !before.is_empty() {
        output.line(&format!("이미 쓰고 있어 이어받는 것: {}", names(&before)));
    }
    let is_recorded = !is_first && record.as_ref().map(Record::items) == Some(plan.items.clone());
    let has_changes = plan.changes_something() || !is_recorded;
    approve(tools, &plan, has_changes, options.mode, ask, output)?;
    if options.mode == Mode::Unasked {
        return Ok(ended(tools, &plan, output));
    }
    let record = record
        .unwrap_or_else(|| Record::new(tools.layout.config_dir().to_string_lossy().into_owned()));
    let applier = Applier {
        layout: tools.layout,
        disk: tools.disk,
    };
    let todo = plan.clone();
    match applier.install(plan, record) {
        Ok(done) => output.print(&render::done(&done)),
        Err(why) => return Ok(halted(&why, &command, output)),
    }
    if has_changes {
        output.line("\n적용했습니다. 열려 있는 Claude Code 세션은 다시 시작하세요");
    }
    Ok(ended(tools, &todo, output))
}

/// Shows how it stands. Something may be left for the user.
pub fn ended(tools: &Tools, plan: &Plan, output: &mut Output) -> i32 {
    output.line("");
    let code = status::run(tools, output);
    match plan.todo.is_empty() {
        true => code,
        false => FAILED.max(code),
    }
}

/// Why nothing can be installed here.
fn unready(tools: &Tools, state: &State) -> Vec<String> {
    let mut wrong = Vec::new();
    match Listed::by(tools.claude, None) {
        Listed::Plugins(plugins) if !plugins.from_marketplaces.is_empty() => {
            wrong.push(format!(
                "플러그인 {} 이 설치되어 있습니다. Claude Code는 이름이 같은 둘 가운데 그 플러그인만 로드합니다. 지금은 그 플러그인을 계속 쓰세요. 옮기는 방법은 준비하고 있습니다",
                plugins.from_marketplaces.join(", "),
            ));
        }
        Listed::Plugins(_) => {}
        Listed::NoClaude(why) | Listed::Failed(why) => wrong.push(why),
    }
    if let Err(why) = tools.cli.check() {
        wrong.push(format!(
            "~/.local/bin/atelier를 실행할 수 없습니다: {why}. hook은 이 파일만 실행합니다. 여기에 설치하거나 링크를 두세요"
        ));
    }
    let settings = state.settings.as_ref();
    if settings.is_ok_and(|settings| settings.has_skills_folder_plugin_off()) {
        wrong.push(format!(
            "{} 의 `enabledPlugins`에서 `atelier@skills-dir`가 false입니다. 그 줄을 지우세요",
            tools.layout.settings().display()
        ));
    }
    wrong
}

fn asked(known: &Items, ask: &mut dyn Ask, output: &mut Output) -> Result<Items, Declined> {
    output.line("스킬은 항상 놓습니다. 더 놓을 것을 고르세요. 나중에 `--with`와 `--without`으로 바꿀 수 있습니다\n");
    let mut items = Items::new();
    for item in Item::ALL.into_iter().filter(|item| !known.contains(item)) {
        output.print(&format!(
            "{}: {}. 놓을까요? [y/N] ",
            item.name(),
            item.about()
        ));
        let answer = ask.answer().ok_or(Declined)?.to_lowercase();
        if ["y", "yes"].contains(&answer.as_str()) {
            items.insert(item);
        }
    }
    output.line("");
    Ok(items)
}
