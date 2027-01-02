//! Claude Code's settings of the user.

use crate::git::core::guard_registration::{
    invalid_timeouts_in, remove_own, rewrite, UserGuards, WrittenHook,
};
use crate::git::types::HookScope;
use crate::plugins::core::state::read_text;
use crate::shared::store::check_unique_keys;
use regex::Regex;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::LazyLock;

const HOOKS: &str = "hooks";
const AGENT_TEAMS: &str = "CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS";
const ON: &str = "1";

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// `None` when there is no file.
    text: Option<String>,
    value: Value,
}

impl Settings {
    /// An error tells why the file cannot be changed without loss.
    pub fn read(path: &Path) -> Result<Self, String> {
        let text = read_text(path)?;
        let wrong = |why: String| format!("{}: {why}", path.display());
        let value = match &text {
            None => json!({}),
            Some(text) => {
                let value = serde_json::from_str(text).map_err(|error| {
                    wrong(format!(
                        "JSON으로 읽을 수 없습니다 ({error}). 주석과 BOM도 지우세요"
                    ))
                })?;
                check_unique_keys(text.as_bytes()).map_err(|error| wrong(error.to_string()))?;
                value
            }
        };
        let is_usable = |value: &Value| value.is_null() || value.is_object();
        if !value.is_object() {
            return Err(wrong("JSON 객체가 아닙니다".to_string()));
        }
        for key in ["hooks", "env"] {
            if !is_usable(&value[key]) || value.get(key).is_some_and(Value::is_null) {
                return Err(wrong(format!("`{key}`가 객체가 아닙니다")));
            }
        }
        Ok(Settings { text, value })
    }

    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// The same text when nothing was changed.
    pub fn rendered(&self, before: &Settings) -> Result<Option<String>, String> {
        if self.value == before.value {
            return Ok(before.text.clone());
        }
        if before.text().is_some_and(|text| text.contains('\r')) {
            return Err("줄바꿈이 CRLF입니다. LF로 바꾸세요".to_string());
        }
        Ok(Some(format!("{:#}\n", self.value)))
    }

    pub fn guards(&self, written: &[WrittenHook]) -> UserGuards {
        UserGuards::find(&self.value, written)
    }

    /// Brings the guards to the current form, and adds the missing ones when
    /// `adds` is set.
    pub fn set_guards(&mut self, adds: bool) -> Result<(), String> {
        let had_hooks = self.value.get(HOOKS).is_some();
        let fields = self.value.as_object_mut().ok_or("not an object")?;
        fields.entry(HOOKS).or_insert(json!({}));
        rewrite(&mut self.value, HookScope::User, !adds, None)?;
        if !had_hooks {
            self.drop_when_empty(HOOKS);
        }
        Ok(())
    }

    pub fn remove_guards(&mut self, written: &[WrittenHook]) -> Result<(), String> {
        if self.guards(written).own.is_empty() {
            return Ok(());
        }
        remove_own(&mut self.value, written)?;
        self.drop_when_empty(HOOKS);
        Ok(())
    }

    fn drop_when_empty(&mut self, key: &str) {
        if self.value[key]
            .as_object()
            .is_some_and(|map| map.is_empty())
        {
            let fields = self.value.as_object_mut();
            fields.map(|fields| fields.shift_remove(key));
        }
    }

    /// `None` when there is no value.
    pub fn agent_teams(&self) -> Option<bool> {
        let value = self.value["env"].get(AGENT_TEAMS)?;
        Some(value.as_str() == Some(ON))
    }

    pub fn turn_on_agent_teams(&mut self) {
        self.value["env"][AGENT_TEAMS] = json!(ON);
    }

    pub fn remove_agent_teams(&mut self) {
        let env = self.value["env"].as_object_mut();
        env.map(|env| env.shift_remove(AGENT_TEAMS));
        self.drop_when_empty("env");
    }

    /// Why Claude Code runs no hook of this file.
    pub fn hooks_are_off(&self) -> Option<String> {
        if self.value["disableAllHooks"] == json!(true) {
            return Some("settings.json의 `disableAllHooks`가 true입니다".to_string());
        }
        let invalid = invalid_timeouts_in("", &self.value);
        let first = invalid.first()?;
        Some(format!(
            "settings.json의 {} hook에 잘못된 timeout({})이 있어 Claude Code가 이 파일을 적용하지 않습니다",
            first.event, first.timeout
        ))
    }

    pub fn has_skills_folder_plugin_off(&self) -> bool {
        self.value["enabledPlugins"]["atelier@skills-dir"] == json!(false)
    }

    /// Whether the plugin is on or off here.
    pub fn names_plugin(&self, id: &str) -> bool {
        self.value["enabledPlugins"].get(id).is_some()
    }

    pub fn turns_on(&self, id: &str) -> bool {
        self.value["enabledPlugins"][id] == json!(true)
    }

    /// Whether the user turned agent teams off in the options of the plugin.
    pub fn has_agent_teams_off_in(&self, plugin: &str) -> bool {
        let options = &self.value["pluginConfigs"][plugin]["options"];
        let value = &options["agent_teams"];
        *value == json!(false) || *value == json!("false")
    }

    /// The hooks that start the CLI, as the event and the command.
    pub fn hooks_calling_cli(&self) -> Vec<String> {
        static CALL: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?:^|[\s;&|(/`])atelier\s+[a-z]").unwrap());
        self.hooks_where(|command| CALL.is_match(&command.replace(['"', '\''], "")))
    }

    /// As the event and the command.
    pub fn hooks_where(&self, is_wanted: impl Fn(&str) -> bool) -> Vec<String> {
        let events = self.value["hooks"].as_object().into_iter().flatten();
        let hooks = events.flat_map(|(event, groups)| {
            let groups = groups.as_array().into_iter().flatten();
            let hooks = groups.filter_map(|group| group["hooks"].as_array());
            hooks.flatten().map(move |hook| (event, hook))
        });
        hooks
            .filter_map(|(event, hook)| {
                let args = hook["args"].as_array().into_iter().flatten();
                let words = [hook["command"].as_str()?].into_iter();
                let words: Vec<&str> = words.chain(args.filter_map(Value::as_str)).collect();
                let command = words.join(" ");
                is_wanted(&command).then(|| format!("hooks.{event}: {}", shortened(&command)))
            })
            .collect()
    }
}

fn shortened(command: &str) -> String {
    const SHOWN: usize = 80;
    match command.char_indices().nth(SHOWN) {
        Some((end, _)) => format!("{}…", &command[..end]),
        None => command.to_string(),
    }
}
