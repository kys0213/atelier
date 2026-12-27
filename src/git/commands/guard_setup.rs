//! `setup guard` command — installs the guard hooks and rewrites the ones an
//! earlier version registered.

use crate::git::commands::hook::{
    add_hook, drop_empty_groups, groups_mut, settings_path, HookCommand,
};
use crate::git::core::git::{GitService, OriginHeadWarmer};
use crate::git::core::github::RepoDefaultBranch;
use crate::git::core::guard_command::{mentions_guard, plain_guard, Form, GuardCommand};
use crate::git::core::installed_cli::InstalledCli;
use crate::git::types::{
    CmdResult, DetectedBranch, GuardChange, GuardSetupOutput, GuardTargetKind, HookScope,
    OnFailure, OtherSettings,
};
use serde_json::{json, Value};

const HOOK_TYPE: &str = "PreToolUse";

/// The guards every setup installs.
const INSTALLED_GUARDS: [GuardTargetKind; 2] = [GuardTargetKind::Write, GuardTargetKind::Commit];

/// Hook fields that do not narrow when the hook runs or what its failure does.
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

    let origin_head_warmed = (!input.existing_only).then(|| deps.warmer.warm_origin_head());
    let detected = if !input.existing_only && input.scope.pins_default_branch() {
        detect_branch(deps)
    } else {
        None
    };
    let pin = match (&detected, input.scope) {
        _ if input.existing_only => Pin::Keep,
        (Some(branch), _) => Pin::Set(branch),
        (None, HookScope::Project) => Pin::Keep,
        (None, HookScope::User) => Pin::Remove,
    };

    let settings_dir = input.scope.settings_dir(&input.project_dir)?;
    let outcome = deps.hook.edit(&settings_dir, input.dry_run, |settings| {
        rewrite(settings, input, &pin)
    })?;

    let removed = outcome
        .changes
        .iter()
        .filter_map(|change| command_of(change.before.as_ref()?))
        .filter(|command| !outcome.commands.iter().any(|kept| kept == command))
        .map(str::to_string)
        .collect();
    let settings_path = settings_path(&settings_dir);
    Ok(GuardSetupOutput {
        scope: input.scope,
        elsewhere: elsewhere(deps.hook, &input.project_dir, &settings_path),
        settings_path,
        default_branch: detected.map(|branch| branch.as_str().to_string()),
        origin_head_warmed,
        commands: outcome.commands,
        removed,
        changes: outcome.changes,
        left_as_is: outcome.left_as_is,
        dry_run: input.dry_run,
    })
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

/// What happens to `--default-branch` in the registrations.
enum Pin<'a> {
    Keep,
    Set(&'a DetectedBranch),
    Remove,
}

impl Pin<'_> {
    fn apply(&self, command: &mut GuardCommand) {
        match self {
            Pin::Keep => {}
            Pin::Set(branch) => command.set_default_branch(Some(branch.as_str())),
            Pin::Remove => command.set_default_branch(None),
        }
    }
}

struct Outcome {
    commands: Vec<String>,
    changes: Vec<GuardChange>,
    left_as_is: Vec<String>,
}

/// A guard atelier registered, and where it stands in the settings.
struct Registered {
    group: usize,
    index: usize,
    matcher: Option<String>,
    before: Value,
    after: Value,
    command: GuardCommand,
    dropped: bool,
}

/// A command that runs a guard and that atelier did not write.
struct Foreign {
    command: String,
    /// The guard that does not have to be registered again.
    runs: Option<GuardTargetKind>,
}

fn rewrite(settings: &mut Value, input: &GuardSetupInput, pin: &Pin) -> Result<Outcome, String> {
    let (mut found, foreign) = find_guards(settings);
    for guard in &mut found {
        pin.apply(&mut guard.command);
        guard.after["command"] = json!(guard.command.render(input.scope));
        guard.after["onFailure"] = json!(OnFailure::Block);
    }
    drop_redundant(&mut found);

    let mut changes: Vec<GuardChange> = found
        .iter()
        .filter(|guard| guard.dropped || guard.before != guard.after)
        .map(|guard| GuardChange {
            guard: guard.command.target,
            matcher: guard.matcher.clone(),
            before: Some(guard.before.clone()),
            after: (!guard.dropped).then(|| guard.after.clone()),
        })
        .collect();

    if !found.is_empty() {
        let groups = groups_mut(settings, HOOK_TYPE)?;
        for guard in found.iter().rev() {
            let hooks = groups[guard.group]["hooks"].as_array_mut();
            let hooks = hooks.ok_or("hooks is not an array")?;
            if guard.dropped {
                hooks.remove(guard.index);
            } else {
                hooks[guard.index] = guard.after.clone();
            }
        }
        if found.iter().any(|guard| guard.dropped) {
            drop_empty_groups(groups);
        }
    }

    if !input.existing_only {
        for target in INSTALLED_GUARDS {
            if found.iter().any(|guard| guard.command.target == target)
                || foreign.iter().any(|guard| guard.runs == Some(target))
            {
                continue;
            }
            let mut command = GuardCommand::new(target);
            pin.apply(&mut command);
            let hook = json!({
                "type": "command",
                "command": command.render(input.scope),
                "onFailure": OnFailure::Block,
            });
            let matcher = own_matcher(target);
            add_hook(groups_mut(settings, HOOK_TYPE)?, matcher, hook.clone())?;
            changes.push(GuardChange {
                guard: target,
                matcher: Some(matcher.to_string()),
                before: None,
                after: Some(hook),
            });
        }
    }

    let (now, _) = find_guards(settings);
    Ok(Outcome {
        commands: now
            .iter()
            .filter_map(|guard| command_of(&guard.after))
            .map(str::to_string)
            .collect(),
        changes,
        left_as_is: foreign.into_iter().map(|guard| guard.command).collect(),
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
            match GuardCommand::parse(text).filter(|_| shell_text) {
                Some(command) => found.push(Registered {
                    group,
                    index,
                    matcher: entry
                        .get("matcher")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    before: hook.clone(),
                    after: hook.clone(),
                    command,
                    dropped: false,
                }),
                None if mentions_guard(text) => foreign.push(Foreign {
                    command: text.to_string(),
                    runs: plain_guard(text).filter(|_| shell_text),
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
        let redundant = is_untouched(&found[at])
            && found
                .iter()
                .enumerate()
                .any(|(other, guard)| other != at && !guard.dropped && covers(guard, &found[at]));
        found[at].dropped = redundant;
    }
}

fn is_untouched(guard: &Registered) -> bool {
    let fields_are_own = guard.before.as_object().is_some_and(|hook| {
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

fn covers(kept: &Registered, dropped: &Registered) -> bool {
    let runs_always = kept.before.as_object().is_some_and(|hook| {
        hook.keys()
            .all(|field| HARMLESS_FIELDS.contains(&field.as_str()))
    });
    runs_always
        && kept.command.protects_as_much_as(&dropped.command)
        && matches_every_tool_of(kept.matcher.as_deref(), dropped.matcher.as_deref())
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

/// The guards not in the current form in the other files Claude Code reads for
/// this user and project.
fn elsewhere(hook: &HookCommand, project_dir: &str, written: &str) -> Vec<OtherSettings> {
    let mut paths: Vec<String> = [HookScope::User, HookScope::Project]
        .iter()
        .filter_map(|scope| scope.settings_dir(project_dir).ok())
        .map(|dir| settings_path(&dir))
        .collect();
    paths.push(format!("{project_dir}/.claude/settings.local.json"));
    paths.dedup();
    paths
        .into_iter()
        .filter(|path| path != written)
        .filter_map(|settings_path| {
            let (commands, error) = match hook.read_file(&settings_path) {
                Ok(settings) => (old_guards(&settings?), None),
                Err(e) => (Vec::new(), Some(e)),
            };
            (error.is_some() || !commands.is_empty()).then_some(OtherSettings {
                settings_path,
                commands,
                error,
            })
        })
        .collect()
}

fn old_guards(settings: &Value) -> Vec<String> {
    let (found, foreign) = find_guards(settings);
    found
        .iter()
        .filter(|guard| guard.command.form == Form::OnPath)
        .filter_map(|guard| command_of(&guard.before))
        .map(str::to_string)
        .chain(foreign.into_iter().map(|guard| guard.command))
        .collect()
}
