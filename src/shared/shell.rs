//! Runs other programs and collects their output.

use crate::shared::executable::{resolve_command, LookupError};
use std::collections::HashMap;
use std::ffi::OsString;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

#[derive(Debug, Clone, Default)]
pub struct ExecOptions {
    pub cwd: Option<String>,
    /// Extra env vars merged on top of the inherited environment.
    pub env: Option<HashMap<String, String>>,
}

fn trim_end(s: &str) -> String {
    s.trim_end().to_string()
}

/// A command that could not be started has exit code `-1` and the reason on
/// stderr.
pub fn exec(command: &[&str], options: Option<&ExecOptions>) -> ExecResult {
    let Some((name, args)) = command.split_first() else {
        return not_started("empty command".to_string());
    };
    let path = options
        .and_then(|opts| opts.env.as_ref()?.get("PATH").map(OsString::from))
        .or_else(|| std::env::var_os("PATH"));
    let resolved = match resolve_command(name, path.as_deref()) {
        Ok(resolved) => resolved,
        Err(LookupError::NoAbsoluteEntry) => {
            return not_started("PATH has no absolute entry".to_string())
        }
        Err(LookupError::NotFound) => {
            return not_started(format!("`{name}` not found in the absolute PATH entries"))
        }
    };

    let mut cmd = Command::new(resolved.program);
    cmd.args(args);

    if let Some(opts) = options {
        if let Some(cwd) = &opts.cwd {
            cmd.current_dir(cwd);
        }
        if let Some(env) = &opts.env {
            for (k, v) in env {
                cmd.env(k, v);
            }
        }
    }

    cmd.env("PATH", resolved.path);

    match cmd.output() {
        Ok(out) => ExecResult {
            stdout: trim_end(&String::from_utf8_lossy(&out.stdout)),
            stderr: trim_end(&String::from_utf8_lossy(&out.stderr)),
            exit_code: out.status.code().unwrap_or(-1),
        },
        Err(e) => not_started(e.to_string()),
    }
}

fn not_started(reason: String) -> ExecResult {
    ExecResult {
        stdout: String::new(),
        stderr: reason,
        exit_code: -1,
    }
}

/// The trimmed stdout, or an error message for any exit code but 0.
pub fn exec_or_throw(command: &[&str], options: Option<&ExecOptions>) -> Result<String, String> {
    let result = exec(command, options);
    if result.exit_code != 0 {
        return Err(format!(
            "Command failed (exit {}): {}\n{}",
            result.exit_code,
            command.join(" "),
            result.stderr
        ));
    }
    Ok(result.stdout)
}
