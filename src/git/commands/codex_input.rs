//! What a `PreToolUse` hook of Codex gets.

use crate::git::types::{GuardTarget, GuardTargetKind, OpaqueExecPolicy};
use serde_json::Value;
use std::path::Path;

/// Codex reads a file name up to the end of the line, without quotes.
const FILE_HEADERS: [&str; 4] = [
    "*** Add File: ",
    "*** Update File: ",
    "*** Delete File: ",
    "*** Move to: ",
];

const OTHER_HEADERS: [&str; 4] = [
    "*** Begin Patch",
    "*** End Patch",
    "*** End of File",
    "*** Environment ID:",
];

/// The tools of Codex that a guard judges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodexTool {
    Patch,
    Shell,
}

impl CodexTool {
    /// The error tells which argument does not go with the input of Codex.
    pub fn guarded_by(
        kind: GuardTargetKind,
        opaque_exec: OpaqueExecPolicy,
    ) -> Result<CodexTool, &'static str> {
        if opaque_exec == OpaqueExecPolicy::Ask {
            return Err("`--input codex` 에는 `--opaque-exec ask` 를 쓸 수 없습니다");
        }
        match kind {
            GuardTargetKind::Write => Ok(CodexTool::Patch),
            GuardTargetKind::Commit => Ok(CodexTool::Shell),
            GuardTargetKind::Pr => Err("`pr` 에는 `--input codex` 를 쓸 수 없습니다"),
        }
    }

    /// The error tells why the call cannot be judged.
    pub fn target(self, raw: &str) -> Result<GuardTarget, String> {
        let input: Value =
            serde_json::from_str(raw).map_err(|error| format!("JSON 이 아닙니다 ({error})"))?;
        let missing = |field: &str| format!("`{field}` 가 없거나 형식이 다릅니다");
        let command = input["tool_input"]["command"].as_str();
        let command = command.ok_or_else(|| missing("tool_input.command"))?;
        let cwd = input["cwd"].as_str();
        let cwd = cwd.filter(|cwd| Path::new(cwd).is_absolute());
        let cwd = cwd.ok_or_else(|| missing("cwd"))?.to_string();
        // Codex leaves it out of a command on this computer.
        let is_remote = match &input["tool_target_is_remote"] {
            Value::Null => false,
            Value::Bool(is_remote) => *is_remote,
            _ => return Err(missing("tool_target_is_remote")),
        };
        Ok(match (self, is_remote) {
            (CodexTool::Patch, true) => GuardTarget::RemotePatch,
            (CodexTool::Patch, false) => GuardTarget::Patch {
                paths: paths_in(command)?,
                cwd,
            },
            (CodexTool::Shell, true) => GuardTarget::RemoteCommand {
                command: command.to_string(),
                cwd,
            },
            (CodexTool::Shell, false) => GuardTarget::Commit {
                command: Some(command.to_string()),
                cwd: Some(cwd),
            },
        })
    }
}

/// Codex reads some headers also after spaces. Taking all of them can only name
/// a file too many.
fn paths_in(patch: &str) -> Result<Vec<String>, String> {
    let mut paths = Vec::new();
    for line in patch.lines() {
        let trimmed = line.trim();
        let mut headers = FILE_HEADERS.iter();
        if let Some(path) = headers.find_map(|header| trimmed.strip_prefix(header)) {
            paths.push(path.to_string());
        } else if line.starts_with("***")
            && !OTHER_HEADERS.iter().any(|known| line.starts_with(known))
        {
            return Err(format!("patch 에 모르는 줄이 있습니다 ({trimmed})"));
        }
    }
    match paths.is_empty() {
        true => Err("patch 에서 바꿀 파일을 찾지 못했습니다".to_string()),
        false => Ok(paths),
    }
}
