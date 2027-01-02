//! The guards in Claude Code's settings: finding them, and writing them in the
//! current form.

use crate::git::core::guard_command::{mentions_guard, plain_guard, Form, GuardCommand};
use crate::git::core::hook_groups::{add_hook, drop_empty_groups, groups_mut};
use crate::git::types::{
    DetectedBranch, GuardChange, GuardTargetKind, HookScope, InvalidTimeout, OnFailure,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const HOOK_TYPE: &str = "PreToolUse";

/// The guards every setup installs.
const INSTALLED_GUARDS: [GuardTargetKind; 2] = [GuardTargetKind::Write, GuardTargetKind::Commit];

/// Hook fields that do not narrow when the hook runs or what its failure does.
/// How long it may run is compared apart.
const HARMLESS_FIELDS: [&str; 5] = ["type", "command", "timeout", "onFailure", "statusMessage"];

pub struct Outcome {
    pub commands: Vec<String>,
    pub changes: Vec<GuardChange>,
    pub left_as_is: Vec<String>,
    /// The guards that were there and stay with a fixed default branch.
    pub fixed_branches: Vec<(String, GuardCommand)>,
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
pub fn rewrite(
    settings: &mut Value,
    scope: HookScope,
    existing_only: bool,
    for_new: Option<&DetectedBranch>,
) -> Result<Outcome, String> {
    let (mut found, foreign) = find_guards(settings);
    for entry in &mut found {
        entry.after["command"] = json!(entry.guard.command.render(scope));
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

    if !existing_only {
        for target in INSTALLED_GUARDS {
            let own = GuardHook::own(target, scope, for_new);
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

pub fn command_of(hook: &Value) -> Option<&str> {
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

pub fn invalid_timeouts_in(settings_path: &str, settings: &Value) -> Vec<InvalidTimeout> {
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

/// `is_read` is whether Claude Code reads the file they are in.
pub fn guards_to_tell(settings: &Value, is_read: bool) -> Vec<String> {
    let (found, foreign) = find_guards(settings);
    found
        .iter()
        .filter(|entry| !is_read || entry.guard.command.form != Form::Installed)
        .filter_map(|entry| command_of(&entry.guard.hook))
        .map(str::to_string)
        .chain(foreign.into_iter().map(|entry| entry.command))
        .collect()
}

/// A hook in the settings of the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WrittenHook {
    pub event: String,
    pub matcher: Option<String>,
    pub hook: Value,
}

/// The guards in the settings of the user.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UserGuards {
    /// The ones nobody changed, in file order.
    pub own: Vec<WrittenHook>,
    /// The commands of the others.
    pub changed: Vec<String>,
}

impl UserGuards {
    /// `written` is what atelier is known to have registered.
    pub fn find(settings: &Value, written: &[WrittenHook]) -> Self {
        let (found, foreign) = find_guards(settings);
        let (own, changed): (Vec<_>, Vec<_>) = found
            .into_iter()
            .map(|entry| entry.guard)
            .partition(|guard| is_own(guard, written));
        let changed = changed.iter().filter_map(|guard| command_of(&guard.hook));
        UserGuards {
            own: own.iter().map(written_hook).collect(),
            changed: changed
                .map(str::to_string)
                .chain(foreign.into_iter().map(|entry| entry.command))
                .collect(),
        }
    }

    /// Whether every guard that `rewrite` installs is among the own ones.
    pub fn is_complete(&self) -> bool {
        let commands = self.own.iter().filter_map(|own| command_of(&own.hook));
        let found: Vec<GuardTargetKind> = commands
            .filter_map(GuardCommand::parse)
            .map(|command| command.target)
            .collect();
        INSTALLED_GUARDS.iter().all(|target| found.contains(target))
    }
}

fn written_hook(guard: &GuardHook) -> WrittenHook {
    WrittenHook {
        event: HOOK_TYPE.to_string(),
        matcher: guard.matcher.clone(),
        hook: guard.hook.clone(),
    }
}

/// A default branch in the settings of the user is a choice of the user: it
/// leaves the other repositories without protection.
fn is_own(guard: &GuardHook, written: &[WrittenHook]) -> bool {
    let has_no_choice = is_untouched(guard) && guard.command.fixed_default_branch().is_none();
    has_no_choice || written.contains(&written_hook(guard))
}

/// Removes the guards nobody changed, and the lists that then are empty.
pub fn remove_own(settings: &mut Value, written: &[WrittenHook]) -> Result<(), String> {
    let (found, _) = find_guards(settings);
    let own = found
        .iter()
        .filter(|entry| is_own(&entry.guard, written))
        .rev();
    for entry in own {
        let groups = groups_mut(settings, HOOK_TYPE)?;
        let hooks = groups[entry.group]["hooks"].as_array_mut();
        let hooks = hooks.ok_or("hooks is not an array")?;
        hooks.remove(entry.index);
        if hooks.is_empty() {
            groups.remove(entry.group);
        }
        if groups.is_empty() {
            let events = settings["hooks"].as_object_mut();
            events.map(|events| events.shift_remove(HOOK_TYPE));
        }
    }
    Ok(())
}
