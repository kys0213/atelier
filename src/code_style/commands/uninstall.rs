use crate::code_style::commands::{
    apply, finds_a_shipped_rule, join, outside_project, CodeStyleDeps, Fix, Workspace,
};
use crate::code_style::core::types::{
    ApplyReport, CodeStylePaths, Group, Selection, INSTALL_ROOT_REL,
};
use crate::shared::access::Change;
use crate::shared::text::{escape_unprintable, is_unprintable, shell_quote};
use std::collections::BTreeSet;
use std::path::Path;

/// Backs up and removes the selected languages' and apps' copies. Removing
/// the last language removes base, every app and the install record too. What
/// a symbolic link leads to is never removed.
pub fn run(
    deps: &CodeStyleDeps,
    paths: &CodeStylePaths,
    selection: &Selection,
) -> Result<ApplyReport, String> {
    if selection.is_empty() {
        return Err("at least one --lang or --app is required".to_string());
    }
    let ws = Workspace::load(deps, paths)?;
    let installed_langs = ws.installed_langs();
    let installed_apps = ws.installed_apps();
    for lang in &selection.langs {
        if !installed_langs.contains(lang) {
            let hint = if installed_apps.contains(lang) {
                format!(". {lang} is an app, so use --app {lang}")
            } else {
                String::new()
            };
            return Err(format!(
                "language not installed: {lang} (installed: {}){hint}",
                join(&installed_langs)
            ));
        }
    }
    for app in &selection.apps {
        if !installed_apps.contains(app) {
            return Err(format!(
                "app not installed: {app} (installed: {})",
                join(&installed_apps)
            ));
        }
    }

    require_rules_in_project(deps, paths, install_of_the_rest(&ws, selection))?;

    let leaves_no_language = installed_langs
        .iter()
        .all(|lang| selection.langs.contains(lang))
        && (!selection.langs.is_empty()
            || installed_apps
                .iter()
                .all(|app| selection.apps.contains(app)))
        && is_sure_of_a_language(&ws, selection)?;
    let removed: BTreeSet<Group> = if leaves_no_language {
        ws.installed.iter().cloned().chain([Group::Base]).collect()
    } else {
        let langs = selection.langs.iter().cloned().map(Group::Lang);
        let apps = selection.apps.iter().cloned().map(Group::App);
        langs.chain(apps).collect()
    };

    let mut record = ws.base_record()?;
    for group in &removed {
        record.remove(group);
    }
    let removals = ws.removals(&removed)?;
    for removal in &removals {
        let makes_backup = !matches!(removal.fix, Fix::Unlink { .. });
        if let Some((folder, _)) = removal.copy.rsplit_once('/').filter(|_| makes_backup) {
            require_allowed(deps, folder, Change::AddFiles)?;
        }
        require_allowed(deps, &removal.copy, Change::Remove)?;
    }
    match (&ws.record, leaves_no_language) {
        (Some(_), false) => require_allowed(deps, &paths.record_path(), Change::Write)?,
        (Some(_), true) => require_allowed(deps, &paths.record_path(), Change::Remove)?,
        (None, false) => require_allowed(deps, &paths.install_root(), Change::AddFiles)?,
        (None, true) => {}
    }
    if leaves_no_language {
        return apply(&ws, removals, None);
    }
    let outside = ws.record_to_change_outside(&record)?;
    let real = outside.and_then(|record| record.outside);
    if let Some((folder, _)) = real.as_deref().and_then(|real| real.rsplit_once('/')) {
        require_allowed(deps, folder, Change::AddFiles)?;
    }
    apply(&ws, removals, Some(&record))
}

/// A folder counts as a language also when it has none of the rules the plugin
/// ships. Taking out only such folders leaves the rest.
fn is_sure_of_a_language(ws: &Workspace, selection: &Selection) -> Result<bool, String> {
    if selection.langs.is_empty() {
        return Ok(true);
    }
    for name in &selection.langs {
        let is_on_record = ws.record.is_some() && !ws.apps.contains(name);
        let lang = Group::Lang(name.clone());
        if is_on_record || finds_a_shipped_rule(ws.deps, ws.paths, &lang)? == Some(true) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn require_allowed(deps: &CodeStyleDeps, path: &str, change: Change) -> Result<(), String> {
    let Err(error) = deps.fs.check_change(path, change) else {
        return Ok(());
    };
    let (problem, advice) = match change {
        Change::Write | Change::AddFiles => ("write to", "Make it writable"),
        Change::Remove => (
            "remove",
            "Allow your user to remove it and to write to its folder",
        ),
    };
    let link = match deps.fs.link_target(path) {
        Some(target) => format!(" (a symbolic link to {})", escape_unprintable(&target)),
        None => String::new(),
    };
    Err(format!(
        "cannot {problem} {}{link}, so nothing was changed: {error}. {advice}, then re-run.",
        escape_unprintable(path)
    ))
}

/// The command that installs what is left of the install without `selection`.
/// `None` when the plugin has no language for it.
fn install_of_the_rest(ws: &Workspace, selection: &Selection) -> Option<String> {
    let rest = |installed: BTreeSet<String>, shipped: &BTreeSet<String>, named: &[String]| {
        let stays = |name: &String| shipped.contains(name) && !named.contains(name);
        installed.into_iter().filter(stays).collect::<Vec<_>>()
    };
    let langs = rest(ws.installed_langs(), &ws.langs, &selection.langs);
    let apps = rest(ws.installed_apps(), &ws.apps, &selection.apps);
    if langs.is_empty() {
        return None;
    }
    let langs = langs.iter().map(|lang| format!(" --lang {lang}"));
    let apps = apps.iter().map(|app| format!(" --app {app}"));
    Some(format!("install{}", langs.chain(apps).collect::<String>()))
}

fn require_rules_in_project(
    deps: &CodeStyleDeps,
    paths: &CodeStylePaths,
    install_of_the_rest: Option<String>,
) -> Result<(), String> {
    let Some(rules) = outside_project(deps, paths, &paths.install_root())? else {
        return Ok(());
    };

    let mut folder = paths.project_dir.clone();
    let mut link = folder.clone();
    let mut was_inside = true;
    for part in INSTALL_ROOT_REL.split('/') {
        folder = format!("{folder}/{part}");
        let is_inside = outside_project(deps, paths, &folder)?.is_none();
        if was_inside && !is_inside {
            link = folder.clone();
        }
        was_inside = is_inside;
    }
    let shown = |path: &Path| escape_unprintable(&path.to_string_lossy());
    let elsewhere = match project_of(&rules).and_then(Path::to_str) {
        Some(other) if !other.contains(is_unprintable) => {
            format!(
                ", or run uninstall with --project-dir {}",
                shell_quote(other)
            )
        }
        _ => String::new(),
    };
    let keep = match install_of_the_rest {
        Some(install) => {
            format!(
                "To leave out only what you named, remove that link and run {install} here, \
                 which brings back any rule you left out. "
            )
        }
        None => String::new(),
    };
    Err(format!(
        "the rules are outside the project, so nothing was changed: \
         {link} is a symbolic link, and the rules are really in {rules}. \
         To detach only this project, remove that link yourself; \
         whatever else it leads to is detached too. \
         {keep}To remove the rules for everyone who uses them, \
         delete what is in {rules} yourself{elsewhere}.",
        link = escape_unprintable(&link),
        rules = shown(&rules),
    ))
}

fn project_of(rules: &Path) -> Option<&Path> {
    if !rules.ends_with(INSTALL_ROOT_REL) {
        return None;
    }
    rules.ancestors().nth(INSTALL_ROOT_REL.split('/').count())
}
