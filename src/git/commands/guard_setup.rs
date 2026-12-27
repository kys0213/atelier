//! `setup guard` command — installs the guard hooks and rewrites the ones an
//! earlier version registered.

use crate::git::commands::hook::{
    add_hook, drop_empty_groups, groups_mut, settings_path, HookCommand,
};
use crate::git::core::git::{GitService, OriginHeadWarmer};
use crate::git::core::github::RepoDefaultBranch;
use crate::git::core::guard_command::{mentions_guard, plain_guard, Form, GuardCommand};
use crate::git::core::installed_cli::InstalledCli;
use crate::git::core::repo_layout::repository_above;
use crate::git::types::{
    CmdResult, DetectedBranch, GuardChange, GuardSetupOutput, GuardTargetKind, HookScope,
    InvalidTimeout, OnFailure, OtherSettings,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::Path;

const HOOK_TYPE: &str = "PreToolUse";

/// The guards every setup installs.
const INSTALLED_GUARDS: [GuardTargetKind; 2] = [GuardTargetKind::Write, GuardTargetKind::Commit];

/// Hook fields that do not narrow when the hook runs or what its failure does.
/// How long it may run is compared apart.
const HARMLESS_FIELDS: [&str; 5] = ["type", "command", "timeout", "onFailure", "statusMessage"];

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
    /// The environment variable `HOME`.
    pub home: Option<OsString>,
    /// The environment variable `CLAUDE_CONFIG_DIR`.
    pub claude_config_dir: Option<OsString>,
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
        HookScope::User => user_settings(input)?,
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
        let outcome = rewrite(settings, input, for_new.as_ref())?;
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

struct Outcome {
    commands: Vec<String>,
    changes: Vec<GuardChange>,
    left_as_is: Vec<String>,
    /// The guards that were there and stay with a fixed default branch.
    fixed_branches: Vec<(String, GuardCommand)>,
}

/// Claude Code gives a command hook this many seconds unless it has a `timeout`.
const DEFAULT_TIMEOUT: f64 = 600.0;

/// A hook that runs a guard, and the tools it runs for.
struct GuardHook {
    matcher: Option<String>,
    hook: Value,
    command: GuardCommand,
}

impl GuardHook {
    fn own(
        target: GuardTargetKind,
        scope: HookScope,
        default_branch: Option<&DetectedBranch>,
    ) -> Self {
        let command = GuardCommand::new(target, default_branch);
        GuardHook {
            matcher: Some(own_matcher(target).to_string()),
            hook: json!({
                "type": "command",
                "command": command.render(scope),
                "onFailure": OnFailure::Block,
            }),
            command,
        }
    }

    /// Whether every call that `other` blocks is blocked by this one too.
    fn covers(&self, other: &GuardHook) -> bool {
        let runs_always = self.hook.as_object().is_some_and(|hook| {
            hook.keys()
                .all(|field| HARMLESS_FIELDS.contains(&field.as_str()))
        });
        let waits_as_long = match (self.timeout(), other.timeout()) {
            (Some(mine), Some(others)) => mine >= others,
            _ => false,
        };
        runs_always
            && waits_as_long
            && self.command.protects_as_much_as(&other.command)
            && matches_every_tool_of(self.matcher.as_deref(), other.matcher.as_deref())
    }

    /// `None` when it is not a number.
    fn timeout(&self) -> Option<f64> {
        match self.hook.get("timeout") {
            Some(timeout) => timeout.as_f64(),
            None => Some(DEFAULT_TIMEOUT),
        }
    }
}

/// A guard atelier registered, and where it stands in the settings.
struct Registered {
    group: usize,
    index: usize,
    guard: GuardHook,
    after: Value,
    dropped: bool,
}

/// A command that runs a guard and that atelier did not write.
struct Foreign {
    command: String,
    /// `None` when it does more than run the guard.
    guard: Option<GuardHook>,
}

/// `for_new` is the default branch that added registrations get.
fn rewrite(
    settings: &mut Value,
    input: &GuardSetupInput,
    for_new: Option<&DetectedBranch>,
) -> Result<Outcome, String> {
    let (mut found, foreign) = find_guards(settings);
    for entry in &mut found {
        entry.after["command"] = json!(entry.guard.command.render(input.scope));
        entry.after["onFailure"] = json!(OnFailure::Block);
    }
    drop_redundant(&mut found);

    let kept = found.iter().filter(|entry| !entry.dropped);
    let fixed_branches = kept
        .map(|entry| &entry.guard)
        .chain(foreign.iter().filter_map(|entry| entry.guard.as_ref()))
        .filter_map(|guard| Some((guard.command.fixed_default_branch()?, guard.command.clone())))
        .collect();

    let mut changes: Vec<GuardChange> = found
        .iter()
        .filter(|entry| entry.dropped || entry.guard.hook != entry.after)
        .map(|entry| GuardChange {
            guard: entry.guard.command.target,
            matcher: entry.guard.matcher.clone(),
            before: Some(entry.guard.hook.clone()),
            after: (!entry.dropped).then(|| entry.after.clone()),
        })
        .collect();

    if !found.is_empty() {
        let groups = groups_mut(settings, HOOK_TYPE)?;
        for entry in found.iter().rev() {
            let hooks = groups[entry.group]["hooks"].as_array_mut();
            let hooks = hooks.ok_or("hooks is not an array")?;
            if entry.dropped {
                hooks.remove(entry.index);
            } else {
                hooks[entry.index] = entry.after.clone();
            }
        }
        if found.iter().any(|entry| entry.dropped) {
            drop_empty_groups(groups);
        }
    }

    if !input.existing_only {
        for target in INSTALLED_GUARDS {
            let own = GuardHook::own(target, input.scope, for_new);
            if found
                .iter()
                .any(|entry| entry.guard.command.target == target)
                || foreign
                    .iter()
                    .filter_map(|entry| entry.guard.as_ref())
                    .any(|guard| guard.covers(&own))
            {
                continue;
            }
            let groups = groups_mut(settings, HOOK_TYPE)?;
            add_hook(groups, own_matcher(target), own.hook.clone())?;
            changes.push(GuardChange {
                guard: target,
                matcher: own.matcher,
                before: None,
                after: Some(own.hook),
            });
        }
    }

    let (now, _) = find_guards(settings);
    Ok(Outcome {
        commands: now
            .iter()
            .filter_map(|entry| command_of(&entry.after))
            .map(str::to_string)
            .collect(),
        changes,
        left_as_is: foreign.into_iter().map(|entry| entry.command).collect(),
        fixed_branches,
    })
}

fn own_matcher(target: GuardTargetKind) -> &'static str {
    match target {
        GuardTargetKind::Write => "Write|Edit",
        GuardTargetKind::Commit | GuardTargetKind::Pr => "Bash",
    }
}

fn command_of(hook: &Value) -> Option<&str> {
    hook.get("command").and_then(Value::as_str)
}

/// The guards atelier registered, in file order, and the commands that run a
/// guard in another way.
fn find_guards(settings: &Value) -> (Vec<Registered>, Vec<Foreign>) {
    let mut found = Vec::new();
    let mut foreign = Vec::new();
    let groups = settings["hooks"][HOOK_TYPE].as_array();
    for (group, entry) in groups.into_iter().flatten().enumerate() {
        let hooks = entry.get("hooks").and_then(Value::as_array);
        for (index, hook) in hooks.into_iter().flatten().enumerate() {
            let Some(text) = command_of(hook) else {
                continue;
            };
            // With `args`, `command` is a program and not shell text.
            let shell_text = hook["type"] == "command" && hook.get("args").is_none();
            let guard = |command| GuardHook {
                matcher: entry
                    .get("matcher")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                hook: hook.clone(),
                command,
            };
            match GuardCommand::parse(text).filter(|_| shell_text) {
                Some(command) => found.push(Registered {
                    group,
                    index,
                    guard: guard(command),
                    after: hook.clone(),
                    dropped: false,
                }),
                None if mentions_guard(text) => foreign.push(Foreign {
                    command: text.to_string(),
                    guard: plain_guard(text).filter(|_| shell_text).map(guard),
                }),
                None => {}
            }
        }
    }
    (found, foreign)
}

/// Drops the registrations nobody changed whose calls another one covers. Later
/// ones go first: a setup run by an older version appends its own.
fn drop_redundant(found: &mut [Registered]) {
    for at in (0..found.len()).rev() {
        let guard = &found[at].guard;
        let redundant = is_untouched(guard)
            && found
                .iter()
                .enumerate()
                .any(|(other, entry)| other != at && !entry.dropped && entry.guard.covers(guard));
        found[at].dropped = redundant;
    }
}

fn is_untouched(guard: &GuardHook) -> bool {
    let fields_are_own = guard.hook.as_object().is_some_and(|hook| {
        hook.iter().all(|(field, value)| match field.as_str() {
            "type" | "command" => true,
            "onFailure" => *value == json!(OnFailure::Block),
            "timeout" => guard.command.target == GuardTargetKind::Pr && *value == json!(10),
            _ => false,
        })
    });
    fields_are_own
        && guard.matcher.as_deref() == Some(own_matcher(guard.command.target))
        && guard.command.has_only_own_args()
}

/// Compares matchers that are plain tool names joined by `|`; any other pattern
/// has to be the same text.
fn matches_every_tool_of(wide: Option<&str>, narrow: Option<&str>) -> bool {
    let (Some(wide), Some(narrow)) = (wide, narrow) else {
        return wide.is_none();
    };
    let plain = |matcher: &str| {
        matcher
            .chars()
            .all(|c| c.is_alphanumeric() || "_|".contains(c))
    };
    wide == narrow
        || (plain(wide)
            && plain(narrow)
            && narrow
                .split('|')
                .all(|tool| wide.split('|').any(|other| other == tool)))
}

/// Where the settings of the user are unless `CLAUDE_CONFIG_DIR` is set.
fn usual_user_settings(input: &GuardSetupInput) -> Result<String, String> {
    let home = input.home.as_deref().and_then(OsStr::to_str);
    home.map(settings_path)
        .ok_or_else(|| "환경 변수 HOME 이 없거나 UTF-8 이 아닙니다".to_string())
}

/// The settings file Claude Code reads for the user.
fn user_settings(input: &GuardSetupInput) -> Result<String, String> {
    let folder = input.claude_config_dir.as_deref();
    let Some(folder) = folder.filter(|folder| !folder.is_empty()) else {
        return usual_user_settings(input);
    };
    match folder.to_str() {
        Some(folder) if Path::new(folder).is_absolute() => {
            let file = Path::new(folder).join("settings.json");
            Ok(file.to_string_lossy().into())
        }
        _ => Err(format!(
            "환경 변수 CLAUDE_CONFIG_DIR 가 UTF-8 로 적은 절대 경로가 아니라서 개인 설정의 위치를 정할 수 없습니다: {}\n\
             상대 경로는 실행한 위치에 따라 다른 폴더를 가리키고, 따옴표 안의 `~` 는 홈 폴더로 바뀌지 않습니다. 절대 경로로 정하고 다시 실행하세요.",
            folder.to_string_lossy()
        )),
    }
}

/// Whether both lead to one file, also through links.
fn is_same_file(one: &str, other: &str) -> bool {
    let real = |path: &str| std::fs::canonicalize(path).ok();
    Path::new(one) == Path::new(other) || real(one).is_some_and(|one| real(other) == Some(one))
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
        (user_settings(input), true),
        (Ok(project("settings.json")), true),
        (Ok(project("settings.local.json")), true),
        (usual_user_settings(input), false),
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

fn invalid_timeouts_in(settings_path: &str, settings: &Value) -> Vec<InvalidTimeout> {
    let hooks = [HOOK_TYPE, "PermissionRequest"]
        .into_iter()
        .flat_map(|event| {
            let groups = settings["hooks"][event].as_array();
            groups
                .into_iter()
                .flatten()
                .filter_map(|group| group["hooks"].as_array())
                .flatten()
                .map(move |hook| (event, hook))
        });
    hooks
        .filter_map(|(event, hook)| {
            let timeout = hook.get("timeout")?;
            let is_valid = timeout.as_f64().is_some_and(|seconds| seconds > 0.0);
            (!is_valid).then(|| InvalidTimeout {
                settings_path: settings_path.to_string(),
                event,
                command: command_of(hook).map(str::to_string),
                timeout: timeout.clone(),
            })
        })
        .collect()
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

/// `is_read` is whether Claude Code reads the file they are in.
fn guards_to_tell(settings: &Value, is_read: bool) -> Vec<String> {
    let (found, foreign) = find_guards(settings);
    found
        .iter()
        .filter(|entry| !is_read || entry.guard.command.form != Form::Installed)
        .filter_map(|entry| command_of(&entry.guard.hook))
        .map(str::to_string)
        .chain(foreign.into_iter().map(|entry| entry.command))
        .collect()
}
