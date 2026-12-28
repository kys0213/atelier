//! `hook` command — registers, removes and lists the hooks in Claude Code's
//! settings files.

use crate::git::types::{
    CmdResult, HookListInput, HookRegisterInput, HookRegisterOutput, HookUnregisterInput,
    HookUnregisterOutput, OnFailure,
};
use crate::shared::process::default_project_dir;
use crate::shared::store::check_unique_keys;
use serde_json::{json, Map, Value};

pub trait HookFs {
    /// `None` when the file does not exist.
    fn read(&self, path: &str) -> Result<Option<String>, String>;
    /// Fails without writing when the file no longer holds `before`.
    fn replace(&self, path: &str, before: Option<&str>, after: &str) -> Result<(), String>;
}

pub struct HookCommand<'a> {
    fs: &'a dyn HookFs,
}

pub fn create_hook_command(fs: &dyn HookFs) -> HookCommand<'_> {
    HookCommand { fs }
}

pub fn settings_path(project_dir: &str) -> String {
    format!("{project_dir}/.claude/settings.json")
}

fn serialize_settings(settings: &Value) -> String {
    format!("{settings:#}\n")
}

/// Settings with a `hooks` object, which is added when the file has none.
fn parse_settings(content: Option<&str>) -> Result<Value, String> {
    let mut settings = match content {
        None => json!({}),
        Some(content) => serde_json::from_str(content).map_err(|e| e.to_string())?,
    };
    let Some(document) = settings.as_object_mut() else {
        return Err("settings.json is not an object".to_string());
    };
    if !document.entry("hooks").or_insert(json!({})).is_object() {
        return Err("hooks is not an object".to_string());
    }
    Ok(settings)
}

/// Writing the parsed settings would drop all but the last value of a key.
fn refuse_repeated_keys(path: &str, content: &str) -> Result<(), String> {
    check_unique_keys(content.as_bytes()).map_err(|e| {
        format!(
            "{path} 를 바꾸지 않았습니다: {e}\n\
             그대로 저장하면 앞에 적은 값이 지워집니다. 편집기로 객체와 목록이면 합치고, 아니면 하나만 남기세요. 그다음 다시 실행하세요. 줄 번호는 뒤에 적은 key 의 위치이고, Claude Code 는 지금 그 값만 씁니다."
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookAction {
    Register,
    Unregister,
    List,
}

impl HookAction {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "register" => Some(Self::Register),
            "unregister" => Some(Self::Unregister),
            "list" => Some(Self::List),
            _ => None,
        }
    }

    /// `args` are the words after the name of the action.
    pub fn refuse_extra(self, args: &[String]) -> Result<(), String> {
        let taken = match self {
            Self::Register => 3,
            Self::Unregister => 2,
            Self::List => 1,
        };
        match args.get(taken..) {
            None | Some([]) => Ok(()),
            Some(extra) => Err(self.refusal(&format!("남는 인자가 있습니다: {extra:?}"))),
        }
    }

    /// `--timeout` and `--on-failure` describe the hook that `register` writes.
    pub fn refuse_options(
        self,
        timeout: Option<i64>,
        on_failure: Option<OnFailure>,
    ) -> Result<(), String> {
        let given: Vec<&str> = [
            timeout.map(|_| "--timeout"),
            on_failure.map(|_| "--on-failure"),
        ]
        .into_iter()
        .flatten()
        .collect();
        if self == Self::Register || given.is_empty() {
            return Ok(());
        }
        Err(self.refusal(&format!(
            "{} 은 atelier git hook register 의 옵션입니다.",
            given.join(", ")
        )))
    }

    fn refuse_blank(self, hook_type: &str, command: Option<&str>) -> Result<(), String> {
        let is_blank = |part: &str| part.trim().is_empty();
        let missing = match (is_blank(hook_type), command.is_some_and(is_blank)) {
            (false, false) => return Ok(()),
            (true, false) => "종류가",
            (false, true) => "명령이",
            (true, true) => "종류와 명령이",
        };
        Err(self.refusal(&format!("{missing} 없거나 비었습니다.")))
    }

    fn refusal(self, wrong: &str) -> String {
        let (not_done, usage) = match self {
            Self::Register => ("등록하지", "register <종류> <matcher> <명령>"),
            Self::Unregister => ("지우지", "unregister <종류> <명령>"),
            Self::List => ("보여 주지", "list [종류]"),
        };
        format!("hook 을 {not_done} 않았습니다: {wrong}\n사용법: atelier git hook {usage}")
    }
}

/// Removes the hooks running `command`, and the groups that leaves empty.
fn remove_command(groups: &mut Vec<Value>, command: &str) -> bool {
    let mut removed = false;
    for group in groups.iter_mut() {
        if let Some(hooks) = group.get_mut("hooks").and_then(Value::as_array_mut) {
            let before = hooks.len();
            hooks.retain(|hook| hook.get("command").and_then(Value::as_str) != Some(command));
            removed |= hooks.len() != before;
        }
    }
    drop_empty_groups(groups);
    removed
}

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

impl HookCommand<'_> {
    /// The settings in the file at `path`; `None` when it does not exist.
    pub fn read_file(&self, path: &str) -> Result<Option<Value>, String> {
        let content = self.fs.read(path)?;
        content.map(|text| parse_settings(Some(&text))).transpose()
    }

    /// Runs `change` on the settings in the file at `path` and writes them once if it changed them,
    /// unless `dry_run` is set. A file it cannot write without loss is refused in both cases.
    pub fn edit<T>(
        &self,
        path: &str,
        dry_run: bool,
        change: impl FnOnce(&mut Value) -> Result<T, String>,
    ) -> Result<T, String> {
        let content = self.fs.read(path)?;
        let mut settings = parse_settings(content.as_deref())?;
        let before = serialize_settings(&settings);
        let result = change(&mut settings)?;
        let after = serialize_settings(&settings);
        if after != before {
            if let Some(content) = &content {
                refuse_repeated_keys(path, content)?;
            }
            if !dry_run {
                self.fs.replace(path, content.as_deref(), &after)?;
            }
        }
        Ok(result)
    }

    /// A hook is identified by its command: registering one again replaces it.
    pub fn register(
        &self,
        input: &HookRegisterInput,
    ) -> Result<CmdResult<HookRegisterOutput>, String> {
        HookAction::Register.refuse_blank(&input.hook_type, Some(&input.command))?;
        let mut hook = Map::new();
        hook.insert("type".to_string(), json!("command"));
        hook.insert("command".to_string(), json!(input.command));
        if let Some(timeout) = input.timeout {
            hook.insert("timeout".to_string(), json!(timeout));
        }
        if let Some(on_failure) = input.on_failure {
            hook.insert("onFailure".to_string(), json!(on_failure));
        }

        let project_dir = default_project_dir(input.project_dir.clone());
        let existed = self.edit(&settings_path(&project_dir), false, |settings| {
            let groups = groups_mut(settings, &input.hook_type)?;
            let existed = remove_command(groups, &input.command);
            add_hook(groups, &input.matcher, Value::Object(hook))?;
            Ok(existed)
        })?;
        Ok(CmdResult::Ok(HookRegisterOutput {
            action: if existed { "updated" } else { "created" }.to_string(),
            command: input.command.clone(),
        }))
    }

    pub fn unregister(
        &self,
        input: &HookUnregisterInput,
    ) -> Result<CmdResult<HookUnregisterOutput>, String> {
        let path = settings_path(&default_project_dir(input.project_dir.clone()));
        HookAction::Unregister
            .refuse_blank(&input.hook_type, Some(&input.command))
            .map_err(|refusal| {
                format!(
                    "{refusal}\n종류나 명령이 빈 채로 등록된 hook 은 편집기로 {path} 를 열어, 이름이 빈 종류나 `command` 가 빈 항목을 지우세요."
                )
            })?;
        self.edit(&path, false, |settings| {
            let hooks = settings["hooks"].as_object_mut().unwrap();
            let Some(groups) = hooks
                .get_mut(&input.hook_type)
                .and_then(Value::as_array_mut)
            else {
                return Ok(CmdResult::Err(format!(
                    "No hooks found for type: {}",
                    input.hook_type
                )));
            };
            if !remove_command(groups, &input.command) {
                return Ok(CmdResult::Err(format!("Hook not found: {}", input.command)));
            }
            if groups.is_empty() {
                hooks.shift_remove(&input.hook_type);
            }
            if hooks.is_empty() {
                settings.as_object_mut().unwrap().shift_remove("hooks");
            }
            Ok(CmdResult::Ok(HookUnregisterOutput {
                command: input.command.clone(),
            }))
        })
    }

    pub fn list(&self, input: &HookListInput) -> Result<CmdResult<Value>, String> {
        if let Some(hook_type) = &input.hook_type {
            HookAction::List.refuse_blank(hook_type, None)?;
        }
        let project_dir = default_project_dir(input.project_dir.clone());
        let hooks = self
            .read_file(&settings_path(&project_dir))?
            .map_or_else(|| json!({}), |mut settings| settings["hooks"].take());
        Ok(CmdResult::Ok(match &input.hook_type {
            Some(hook_type) => {
                let groups = hooks.get(hook_type).cloned().unwrap_or_else(|| json!([]));
                json!({ hook_type: groups })
            }
            None => hooks,
        }))
    }
}
