//! The groups of hooks in Claude Code's settings.

use serde_json::{json, Value};

pub fn drop_empty_groups(groups: &mut Vec<Value>) {
    groups.retain(|group| {
        group
            .get("hooks")
            .and_then(Value::as_array)
            .is_none_or(|hooks| !hooks.is_empty())
    });
}

/// The matcher groups of `hook_type`, created when absent.
pub fn groups_mut<'a>(
    settings: &'a mut Value,
    hook_type: &str,
) -> Result<&'a mut Vec<Value>, String> {
    settings["hooks"]
        .as_object_mut()
        .ok_or("hooks is not an object")?
        .entry(hook_type)
        .or_insert(json!([]))
        .as_array_mut()
        .ok_or_else(|| "hook type is not an array".to_string())
}

/// Appends `hook` to the first group with `matcher`, created when absent.
pub fn add_hook(groups: &mut Vec<Value>, matcher: &str, hook: Value) -> Result<(), String> {
    let group = groups
        .iter_mut()
        .find(|group| group.get("matcher").and_then(Value::as_str) == Some(matcher));
    match group {
        Some(group) => group["hooks"]
            .as_array_mut()
            .ok_or("hooks is not an array")?
            .push(hook),
        None => groups.push(json!({ "matcher": matcher, "hooks": [hook] })),
    }
    Ok(())
}
