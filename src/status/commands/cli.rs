use crate::status::commands::render::render;
use crate::status::core::claude_cli::{ClaudeCli, LIST_TIMEOUT};
use crate::status::core::old_plugin::OldPluginCheck;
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
    let claude = ClaudeCli::new("claude", LIST_TIMEOUT);
    let report = render(&OldPluginCheck::new(&claude).run());
    match std::io::stdout().write_all(report.as_bytes()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Error: cannot write the report: {e}");
            1
        }
    }
}
