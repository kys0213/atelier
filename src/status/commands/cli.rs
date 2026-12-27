use crate::shared::executable::{resolve_command, LookupError};
use crate::status::commands::render::render;
use crate::status::core::claude_cli::{ClaudeCli, ListError, LIST_TIMEOUT};
use crate::status::core::old_plugin::{OldPluginCheck, OldPluginStatus, UnverifiedReason};
use clap::Parser;
use std::io::Write;

#[derive(Parser)]
#[command(
    name = "status",
    version,
    about = "Report whether an old atelier plugin can overwrite this CLI (read-only)"
)]
pub struct Cli {}

/// `argv` includes the leading program name.
pub fn run_from<I, T>(argv: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    run(Cli::parse_from(argv))
}

pub fn run(_cli: Cli) -> i32 {
    let path = std::env::var_os("PATH");
    let status = match resolve_command("claude", path.as_deref()) {
        Ok(claude) => OldPluginCheck::new(&ClaudeCli::new(claude, LIST_TIMEOUT)).run(),
        Err(error) => OldPluginStatus::Unverified(UnverifiedReason::List(match error {
            LookupError::NoAbsoluteEntry => ListError::NoAbsolutePathEntry,
            LookupError::NotFound => ListError::ClaudeNotFound,
        })),
    };
    let report = render(&status);
    match std::io::stdout().write_all(report.as_bytes()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Error: cannot write the report: {e}");
            1
        }
    }
}
