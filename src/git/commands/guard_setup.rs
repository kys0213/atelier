//! `setup guard` command — installs the guard hooks and rewrites the ones an
//! earlier version registered.

use crate::git::commands::hook::{settings_path, HookCommand};
use crate::git::commands::user_folders::{is_same_file, UserFolders};
use crate::git::core::git::{GitService, OriginHeadWarmer};
use crate::git::core::github::RepoDefaultBranch;
use crate::git::core::guard_command::GuardCommand;
use crate::git::core::guard_registration::{
    command_of, guards_to_tell, invalid_timeouts_in, rewrite,
};
use crate::git::core::installed_cli::InstalledCli;
use crate::git::core::repo_layout::repository_above;
use crate::git::types::{
    CmdResult, DetectedBranch, GuardSetupOutput, HookScope, InvalidTimeout, OtherSettings,
};
use std::collections::BTreeMap;
use std::path::Path;

pub struct GuardSetupDeps<'a> {
    pub warmer: &'a dyn OriginHeadWarmer,
    pub git: &'a dyn GitService,
    pub gh: &'a dyn RepoDefaultBranch,
    pub installed: &'a dyn InstalledCli,
    pub hook: &'a HookCommand<'a>,
}

pub struct GuardSetupInput {
    /// The repository the guards protect.
    pub project_dir: String,
    pub scope: HookScope,
    /// Rewrite the registrations that are there, arguments included as they are,
    /// and add none.
    pub existing_only: bool,
    pub dry_run: bool,
    pub user: UserFolders,
}

pub fn run(deps: &GuardSetupDeps, input: &GuardSetupInput) -> CmdResult<GuardSetupOutput> {
    match set_up(deps, input) {
        Ok(output) => CmdResult::Ok(output),
        Err(e) => CmdResult::Err(e),
    }
}

fn set_up(deps: &GuardSetupDeps, input: &GuardSetupInput) -> Result<GuardSetupOutput, String> {
    if let Err(why) = deps.installed.check() {
        return Err(format!(
            "~/.local/bin/atelier 를 실행할 수 없어서 guard 를 등록하지 않았습니다: {why}\n\
             등록한 guard 는 이 파일만 실행하고, 실행하지 못하면 편집과 Bash 를 막습니다.\n\
             - 설치: https://github.com/kys0213/atelier 의 설치 절을 따르세요.\n\
             - 다른 곳에 설치했으면 링크를 두세요: mkdir -p ~/.local/bin && ln -s <설치한 파일의 절대 경로> ~/.local/bin/atelier"
        ));
    }

    let settings_path = match input.scope {
        HookScope::User => input.user.settings()?,
        HookScope::Project => settings_path(&input.project_dir),
    };
    if input.scope == HookScope::Project && !input.existing_only {
        refuse_below_the_top(Path::new(&input.project_dir))?;
    }

    let origin_head_warmed = (!input.existing_only).then(|| deps.warmer.warm_origin_head());
    let adds_with_branch = !input.existing_only && input.scope.pins_default_branch();
    let for_new = adds_with_branch.then(|| detect_branch(deps)).flatten();

    let mut invalid_timeouts = Vec::new();
    let outcome = deps.hook.edit(&settings_path, input.dry_run, |settings| {
        let outcome = rewrite(settings, input.scope, input.existing_only, for_new.as_ref())?;
        invalid_timeouts = invalid_timeouts_in(&settings_path, settings);
        Ok(outcome)
    })?;
    let elsewhere = elsewhere(deps.hook, input, &settings_path, &mut invalid_timeouts);

    let current = match &for_new {
        None if !adds_with_branch && !outcome.fixed_branches.is_empty() => detect_branch(deps),
        detected => detected.clone(),
    };
    let mut warnings = invalid_timeout_warnings(&invalid_timeouts);
    warnings.extend(fixed_branch_warnings(
        &outcome.fixed_branches,
        current.as_ref(),
        input.scope,
        &settings_path,
    ));

    let removed = outcome
        .changes
        .iter()
        .filter_map(|change| command_of(change.before.as_ref()?))
        .filter(|command| !outcome.commands.iter().any(|kept| kept == command))
        .map(str::to_string)
        .collect();
    Ok(GuardSetupOutput {
        scope: input.scope,
        elsewhere,
        settings_path,
        default_branch: for_new.map(|branch| branch.as_str().to_string()),
        origin_head_warmed,
        commands: outcome.commands,
        removed,
        changes: outcome.changes,
        left_as_is: outcome.left_as_is,
        invalid_timeouts,
        dry_run: input.dry_run,
        warnings,
    })
}

/// Claude Code reads the project settings of the folder it is opened in, and not
/// those of the folders above.
fn refuse_below_the_top(project_dir: &Path) -> Result<(), String> {
    let Some(top) = repository_above(project_dir) else {
        return Ok(());
    };
    Err(format!(
        "{} 는 저장소의 최상위 폴더가 아니라서 guard 를 등록하지 않았습니다.\n\
         저장소의 최상위: {}\n\
         Claude Code 는 프로젝트 설정을 연 폴더의 .claude/settings.json 에서 읽습니다.\n\
         - 최상위 폴더에서 Claude Code 를 열면: --project-dir 에 최상위를 넘겨 다시 실행하세요.\n\
         - 하위 폴더에서 Claude Code 를 열면: --scope user 로 개인 설정에 등록하세요.\n\
         - 이 폴더에 이미 있는 등록을 고치려면: --existing-only 를 더해 다시 실행하세요.",
        project_dir.display(),
        top.display()
    ))
}

fn detect_branch(deps: &GuardSetupDeps) -> Option<DetectedBranch> {
    deps.gh.default_branch().or_else(|| {
        deps.git
            .detect_default_branch()
            .ok()
            .flatten()
            .as_deref()
            .and_then(DetectedBranch::new)
    })
}

/// One for each branch that guards protect as the default while they leave the
/// default of a repository without protection: of this one, or of any other that
/// the settings of the user apply to.
fn fixed_branch_warnings(
    fixed_branches: &[(String, GuardCommand)],
    current: Option<&DetectedBranch>,
    scope: HookScope,
    settings_path: &str,
) -> Vec<String> {
    let mut missed: BTreeMap<&str, Option<&str>> = BTreeMap::new();
    for (fixed, command) in fixed_branches {
        let here = current
            .map(DetectedBranch::as_str)
            .filter(|current| !command.protects_beside(fixed, current));
        if here.is_some() || scope == HookScope::User {
            let missed_here = missed.entry(fixed).or_default();
            *missed_here = missed_here.or(here);
        }
    }
    missed
        .into_iter()
        .map(|(fixed, here)| {
            let effect = match here {
                Some(current) => format!("이 저장소에서 감지한 기본 브랜치는 `{current}` 이고, 이 등록은 `{current}` 를 보호하지 않습니다."),
                None => "기본 브랜치의 이름이 다른 저장소에서는 그 기본 브랜치를 보호하지 않습니다.".to_string(),
            };
            let advice = match (scope, here) {
                (HookScope::Project, Some(current)) => format!(
                    "감지한 이름이 맞으면 편집기로 이 파일의 hooks.PreToolUse 에서 `--default-branch` 의 값을 `{current}` 로 바꾸세요."
                ),
                _ => "개인 설정은 여러 저장소에 쓰입니다. 편집기로 이 파일의 hooks.PreToolUse 에서 `--default-branch` 와 그 값을 지우면 저장소마다 기본 브랜치를 찾습니다.".to_string(),
            };
            format!(
                "{settings_path} 의 guard 등록은 기본 브랜치를 `{}` 로 정해 두었습니다. {effect} 등록의 값은 바꾸지 않았습니다. {advice}",
                fixed.escape_debug()
            )
        })
        .collect()
}

/// The other files Claude Code reads for this user and project, with their
/// guards that are not in the current form. Then the usual file of the user,
/// with all its guards, when `CLAUDE_CONFIG_DIR` leads away from it. Adds the
/// invalid timeouts in those Claude Code reads.
fn elsewhere(
    hook: &HookCommand,
    input: &GuardSetupInput,
    written: &str,
    invalid_timeouts: &mut Vec<InvalidTimeout>,
) -> Vec<OtherSettings> {
    let project = |name| format!("{}/.claude/{name}", input.project_dir);
    let files = [
        (input.user.settings(), true),
        (Ok(project("settings.json")), true),
        (Ok(project("settings.local.json")), true),
        (input.user.usual_settings(), false),
    ];
    let mut seen = vec![written.to_string()];
    let mut found = Vec::new();
    for (path, is_read) in files {
        let path = match path {
            Ok(path) => path,
            Err(error) => {
                found.push(OtherSettings {
                    settings_path: "$CLAUDE_CONFIG_DIR/settings.json".to_string(),
                    commands: Vec::new(),
                    error: Some(error),
                });
                continue;
            }
        };
        if seen.iter().any(|seen| is_same_file(seen, &path)) {
            continue;
        }
        let (commands, error) = match hook.read_file(&path) {
            Ok(Some(settings)) => {
                if is_read {
                    invalid_timeouts.extend(invalid_timeouts_in(&path, &settings));
                }
                (guards_to_tell(&settings, is_read), None)
            }
            Ok(None) => (Vec::new(), None),
            Err(e) => (Vec::new(), Some(e)),
        };
        if error.is_some() || !commands.is_empty() {
            found.push(OtherSettings {
                settings_path: path.clone(),
                commands,
                error,
            });
        }
        seen.push(path);
    }
    found
}

/// One for each file.
fn invalid_timeout_warnings(invalid_timeouts: &[InvalidTimeout]) -> Vec<String> {
    invalid_timeouts
        .chunk_by(|one, next| one.settings_path == next.settings_path)
        .map(|of_file| {
            let found: Vec<String> = of_file
                .iter()
                .map(|hook| format!("{}: {}", hook.event, hook.timeout))
                .collect();
            format!(
                "Claude Code 는 {} 전체를 적용하지 않으므로 이 파일의 guard 가 모두 동작하지 않습니다. hook 의 timeout 이 0보다 큰 숫자가 아닙니다({}). 고치지 않았습니다. 편집기로 그 timeout 을 지우거나 0보다 큰 숫자로 바꾸세요.",
                of_file[0].settings_path,
                found.join(", ")
            )
        })
        .collect()
}
