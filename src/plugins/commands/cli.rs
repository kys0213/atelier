use super::change::Ending;
use super::place::{lock, Place, Tools};
use super::{install, restore, status, uninstall, update};
use crate::plugins::core::item::{Item, Items};
use crate::shared::dialog::{code_of, Declined, Mode, FAILED, USAGE};
use crate::shared::output::Output;
use crate::shared::panic::hide_panic_messages;
use crate::shared::store::AtelierHome;
use clap::error::ErrorKind;
use clap::{Args, CommandFactory as _, Parser, Subcommand, ValueEnum};
use std::ffi::OsString;
use std::io::{self, IsTerminal as _};

#[derive(Parser)]
#[command(
    name = "plugins",
    version,
    about = "Give coding agents the skills and rules of this atelier",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Install for an agent, or go on with what is left to do (exit 0: done, or
    /// shown for --dry-run, 1: refused, failed, not confirmed, or something is
    /// left for you, 2: usage). It keeps what you chose before. When the
    /// plugin `atelier@kys-claude-plugin` is installed for you, it replaces
    /// that plugin and keeps what you used of it, also with --yes
    Install(InstallArgs),
    /// Bring what is installed to the version of this atelier, also an older
    /// one (exit codes as for install). What you changed stays
    Update(UpdateArgs),
    /// Remove what atelier wrote, and keep what you changed (exit 0: done, or
    /// shown for --dry-run, 1: refused, failed, not confirmed, or something is
    /// left for you, such as a hook that starts atelier, 2: usage). Run it
    /// before you remove the CLI
    Uninstall(UninstallArgs),
    /// Show what is installed (read-only; exit 0: nothing to do, 1: something
    /// to do or unknown, 2: usage). 0 does not mean that the guard blocks:
    /// look for `claude-code/guard=ENFORCED`. It cannot see a hook turned off
    /// by the settings of a repository, by managed settings or by an argument
    /// of `claude`. Nor can it see that Claude Code does not apply your
    /// settings because of another wrong value in the same file
    Status(StatusArgs),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Agent {
    ClaudeCode,
}

#[derive(Args)]
struct InstallArgs {
    /// The agent to install for
    #[arg(long, required = true, value_enum)]
    agent: Vec<Agent>,
    /// Add items to the skills, separated by commas
    #[arg(long, value_enum, value_delimiter = ',', value_name = "ITEMS")]
    with: Vec<Item>,
    /// Remove items, separated by commas
    #[arg(long, value_enum, value_delimiter = ',', value_name = "ITEMS")]
    without: Vec<Item>,
    #[command(flatten)]
    consent: Consent,
}

#[derive(Args)]
struct UpdateArgs {
    /// The agent to update (default: every one with an installation)
    #[arg(long, value_enum)]
    agent: Vec<Agent>,
    #[command(flatten)]
    consent: Consent,
}

#[derive(Args)]
struct UninstallArgs {
    /// The agent to remove it from
    #[arg(long, required = true, value_enum)]
    agent: Vec<Agent>,
    /// Also install the plugin `atelier@kys-claude-plugin` again with the
    /// rules it had, when `install` replaced it. Nothing is changed otherwise
    #[arg(long)]
    restore_plugin: bool,
    #[command(flatten)]
    consent: Consent,
}

#[derive(Args)]
struct StatusArgs {
    /// The agent to show (default: every one)
    #[arg(long, value_enum)]
    agent: Vec<Agent>,
}

#[derive(Args)]
struct Consent {
    /// Apply the plan without asking; needed without a terminal
    #[arg(long)]
    yes: bool,
    /// Only show the plan, also with --yes
    #[arg(long)]
    dry_run: bool,
}

impl Consent {
    fn mode(&self) -> Mode {
        let in_terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
        match (self.dry_run, self.yes) {
            (true, _) => Mode::Show,
            (false, true) => Mode::Apply,
            (false, false) if in_terminal => Mode::Ask,
            (false, false) => Mode::Unasked,
        }
    }
}

fn options(args: InstallArgs) -> install::Options {
    let [with, without]: [Items; 2] =
        [args.with, args.without].map(|items| items.into_iter().collect());
    if let Some(item) = with.intersection(&without).next() {
        let why = format!("`{}` is in both --with and --without", item.name());
        Cli::command()
            .error(ErrorKind::ArgumentConflict, why)
            .exit();
    }
    install::Options {
        mode: args.consent.mode(),
        with,
        without,
    }
}

/// `argv` includes the leading program name.
pub fn run_from<I, T>(argv: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    hide_panic_messages();
    let command = Cli::parse_from(argv).command;
    let (mut stdout, mut stderr) = (io::stdout().lock(), io::stderr().lock());
    let mut output = Output::new(&mut stdout, &mut stderr);
    let output = &mut output;
    let code = match command {
        Commands::Install(args) => {
            let options = options(args);
            on_this_computer(options.mode, output, |tools, output| {
                install::run(tools, &options, &mut io::stdin().lock(), output)
            })
        }
        Commands::Update(args) => {
            let mode = args.consent.mode();
            on_this_computer(mode, output, |tools, output| {
                update::run(tools, mode, &mut io::stdin().lock(), output)
            })
        }
        Commands::Uninstall(args) => {
            let mode = args.consent.mode();
            on_this_computer(mode, output, |tools, output| {
                let ask = &mut io::stdin().lock();
                match args.restore_plugin {
                    true => restore::run(tools, mode, ask, output),
                    false => uninstall::run(tools, mode, ask, output),
                }
            })
        }
        Commands::Status(_) => on_this_computer(Mode::Show, output, |tools, output| {
            Ok(status::run(tools, output))
        }),
    };
    if output.lost {
        code.max(FAILED)
    } else {
        code
    }
}

/// Runs `act` under the lock when it can change something.
fn on_this_computer(
    mode: Mode,
    output: &mut Output,
    act: impl FnOnce(&Tools, &mut Output) -> Result<i32, Ending>,
) -> i32 {
    let home = match AtelierHome::new(std::env::var_os("HOME")) {
        Ok(home) => home,
        Err(error) => {
            output.say(&error.line());
            return USAGE;
        }
    };
    let place = match Place::new(&home) {
        Ok(place) => place,
        Err(why) => {
            output.say(&format!("오류: {why}"));
            return USAGE;
        }
    };
    let locked = match mode {
        Mode::Show | Mode::Unasked => Ok(None),
        Mode::Ask | Mode::Apply => lock(&home).map(Some),
    };
    let _lock = match locked {
        Ok(lock) => lock,
        Err(error) => {
            output.say(&error.line());
            return FAILED;
        }
    };
    match place.with(|tools| act(tools, output)) {
        Ok(code) | Err(Ending::Code(code)) => code,
        Err(Ending::Declined) => code_of(Err(Declined), output),
    }
}
