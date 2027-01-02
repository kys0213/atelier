use crate::plugins::core::apply::Done;
use crate::plugins::core::item::{names, Items};
use crate::plugins::core::layout::Layout;
use crate::plugins::core::plan::{FolderChange, Plan};
use crate::plugins::core::status::Line;
use crate::shared::text::escape_unprintable;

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

pub fn todo(todo: &[String]) -> String {
    listed("할 일", todo.iter().cloned())
}

pub fn done(done: &Done) -> String {
    let backups = done.backups.iter().map(|path| path.display().to_string());
    let kept = done.kept_folders.iter();
    let kept = kept.map(|path| format!("{} (고친 파일이 있습니다)", path.display()));
    listed("백업", backups) + &listed("남긴 폴더", kept)
}

pub fn status(lines: &[Line]) -> String {
    lines.iter().map(|line| format!("{line}\n")).collect()
}
