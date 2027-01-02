use crate::ade::commands::place::{points_elsewhere, Place};
use crate::plugins::commands as plugins;
use crate::shared::clock::SystemClock;
use crate::shared::executable::{resolve_command, LookupError};
use crate::shared::panic::hide_panic_messages;
use crate::shared::store::AtelierHome;
use crate::sources::orca::STATUS_CALL_LIMIT;
use crate::status::commands::orca;
use crate::status::commands::render::render;
use crate::status::core::claude_cli::{ClaudeCli, ListError, LIST_TIMEOUT};
use crate::status::core::old_plugin::{OldPluginCheck, OldPluginStatus, UnverifiedReason};
use clap::Parser;
use std::io::Write;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "status",
    version,
    about = "Show the CLI version, the automations in Orca, what is installed for coding agents, and whether an old atelier plugin can overwrite this CLI (read-only; exit 0: shown, also when something is left for you or could not be read, 1: the report could not be written, 2: usage)"
)]
pub struct Cli {}

/// `argv` includes the leading program name.
pub fn run_from<I, T>(argv: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    hide_panic_messages();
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
    let version = env!("CARGO_PKG_VERSION");
    let report = format!(
        "atelier {version}\n\n{}\n{}\n{}",
        in_orca(),
        in_agents(status.is_installed()),
        render(&status)
    );
    match std::io::stdout().write_all(report.as_bytes()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Error: cannot write the report: {e}");
            1
        }
    }
}

fn in_agents(has_old_plugin: Option<bool>) -> String {
    let failed = |why: &str| format!("{}\n  실패: {why}\n", plugins::TITLE);
    let home = match AtelierHome::new(std::env::var_os("HOME")) {
        Ok(home) => home,
        Err(error) => return failed(&error.to_string()),
    };
    match plugins::place::Place::new(&home) {
        Ok(place) => place.with(|tools| plugins::status::summary(tools, has_old_plugin)),
        Err(why) => failed(&why),
    }
}

fn in_orca() -> String {
    let home = std::env::var_os("HOME");
    let own = match AtelierHome::new(home.clone()) {
        Ok(own) => own,
        Err(error) => return format!("{}\n  실패: {}\n", orca::TITLE, error),
    };
    let home = PathBuf::from(home.unwrap_or_default());
    let place = Place::new(&own, home, std::env::var_os("PATH"));
    orca::section(&orca::Place {
        files: &place.files,
        orca: &place.orca(STATUS_CALL_LIMIT),
        clock: &SystemClock,
        elsewhere: points_elsewhere(),
    })
}
