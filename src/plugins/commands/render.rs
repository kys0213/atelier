use crate::plugins::core::apply::Done;
use crate::plugins::core::claude::{Effect, InFolder, OldNamed};
use crate::plugins::core::item::{names, Items};
use crate::plugins::core::layout::Layout;
use crate::plugins::core::plan::{FolderChange, Plan};
use crate::plugins::core::record::Moved;
use crate::plugins::core::status::Line;
use crate::shared::text::{escape_unprintable, is_unprintable, shell_quote};
use crate::status::core::old_plugin::PLUGIN_ID;

fn listed(title: &str, lines: impl IntoIterator<Item = String>) -> String {
    let lines = lines.into_iter().map(|line| escape_unprintable(&line));
    let lines: String = lines.map(|line| format!("  {line}\n")).collect();
    match lines.is_empty() {
        true => String::new(),
        false => format!("{title}\n{lines}"),
    }
}

pub fn chosen(items: &Items) -> String {
    match items.is_empty() {
        true => "스킬".to_string(),
        false => format!("스킬, {}", names(items)),
    }
}

/// What will change, and what stays.
pub fn plan(layout: &Layout, plan: &Plan) -> String {
    let link = layout.link();
    let folder = match &plan.folder {
        FolderChange::Use(files) => Some(format!(
            "{}: 스킬을 놓습니다 ({})",
            link.display(),
            layout.folder(&files.folder_name()).display()
        )),
        FolderChange::Unlink => Some(format!("{}: 스킬을 지웁니다", link.display())),
        FolderChange::Keep(_) | FolderChange::Leave => None,
    };
    let edits = plan.edits.iter().filter(|edit| edit.is_change());
    let edits = edits.map(|edit| format!("{}: {}", edit.path.display(), edit.told.join(", ")));
    let mut text = listed("바꿀 것", folder.into_iter().chain(edits));
    text += &listed("그대로 두는 것", plan.left.iter().cloned());
    text += &todo(&plan.todo);
    text
}

/// What was right before the old plugin is replaced.
pub fn checked(checked: &[String]) -> String {
    listed("확인한 것", checked.iter().cloned())
}

pub fn todo(todo: &[String]) -> String {
    listed("할 일", todo.iter().cloned())
}

pub fn done(done: &Done) -> String {
    let backups = done.backups.iter().map(|path| path.display().to_string());
    let kept = done.kept_folders.iter();
    let kept = kept.map(|path| format!("{} (고친 파일이 있습니다)", path.display()));
    listed("백업", backups) + &listed("남긴 폴더", kept)
}

/// Where the rules are that the old plugin had.
pub fn rules_before(moved: &Moved) -> String {
    let backups = moved.backups.values().flatten();
    let backups = backups.map(|path| path.display().to_string());
    listed("옮기기 전의 규칙", backups)
}

/// How to remove the old plugin from repositories.
pub fn old_in_folders(plugins: &[InFolder]) -> String {
    let commands = plugins.iter().map(|plugin| {
        let command = format!(
            "claude plugin uninstall {PLUGIN_ID} --scope {}",
            plugin.scope
        );
        match &plugin.folder {
            Some(folder) if !folder.contains(is_unprintable) => {
                format!("(cd {} && {command})", shell_quote(folder))
            }
            _ => format!("{command} (설치한 저장소에서 실행하세요)"),
        }
    });
    listed(
        "저장소에 설치된 옛 플러그인. 켜 둔 저장소에서는 이 스킬이 로드되지 않습니다. 지우려면:",
        commands,
    )
}

pub fn old_named(named: &OldNamed) -> String {
    let lines = named.files.iter().map(|path| {
        format!(
            "{}: `enabledPlugins`에서 {PLUGIN_ID} 줄을 지우세요",
            path.display()
        )
    });
    listed(effect(named.effect), lines)
}

/// What the settings of this repository do.
pub fn effect(effect: Effect) -> &'static str {
    match effect {
        Effect::OldRuns => "이 저장소의 설정이 옛 플러그인을 켜서, 여기서는 이 스킬 대신 옛 플러그인이 동작합니다",
        Effect::NothingLoads => "이 저장소의 설정이 옛 플러그인을 꺼서, 여기서는 이 스킬도 로드되지 않습니다",
        Effect::NotInstalled => "이 저장소의 설정에 남은 옛 플러그인은 설치되어 있지 않습니다. 이 스킬도 로드되지 않을 수 있습니다",
    }
}

pub fn status(lines: &[Line]) -> String {
    lines.iter().map(|line| format!("{line}\n")).collect()
}
