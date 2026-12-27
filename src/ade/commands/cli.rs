use super::dialog::{Mode, FAILED, USAGE};
use super::install::{self, Options};
use super::output::Output;
use super::uninstall;
use crate::ade::core::facts::{Files, RECORD_SCHEMA};
use crate::ade::core::install::Installer;
use crate::ade::core::outside::{Installed, Outside};
use crate::ade::core::uninstall::Uninstaller;
use crate::config::core::key::Key;
use crate::config::core::settings::{Settings, SCHEMA as CONFIG_SCHEMA};
use crate::shared::clock::SystemClock;
use crate::shared::store::{AtelierHome, LOCK_WAIT};
use crate::sources::gh::Gh;
use crate::sources::orca::{OrcaCli, APP_PATH, CALL_LIMIT};
use clap::{Args, Parser, Subcommand};
use std::ffi::OsString;
use std::io::{self, IsTerminal as _};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "ade",
    version,
    about = "Set up an agentic development environment",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Automations that run `atelier check`
    Plugin {
        #[command(subcommand)]
        command: PluginCommands,
    },
}

#[derive(Subcommand)]
enum PluginCommands {
    /// Register the automations, or go on with what is left to do (exit 0:
    /// done or only shown, 1: failed or something is left for you, 2: usage)
    Install(InstallArgs),
    /// Remove the automations, and only turn off the ones you changed (exit 0:
    /// done or only shown, 1: failed or something is left for you, 2: usage)
    Uninstall(UninstallArgs),
}

#[derive(Args)]
struct InstallArgs {
    /// Register them in Orca
    #[arg(long, required = true)]
    orca: bool,
    /// The bot for new automations; it does not change registered ones
    #[arg(long, value_name = "NAME")]
    bot: Option<String>,
    /// Add a repo to the ones watched for new issues; repeat it for more
    #[arg(long = "repo", value_name = "OWNER/REPO", value_parser = parse_repo)]
    repos: Vec<String>,
    #[command(flatten)]
    consent: Consent,
}

#[derive(Args)]
struct UninstallArgs {
    /// Remove them from Orca
    #[arg(long, required = true)]
    orca: bool,
    #[command(flatten)]
    consent: Consent,
}

#[derive(Args)]
struct Consent {
    /// Apply the plan without asking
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
            (false, false) => Mode::Show,
        }
    }
}

fn parse_repo(repo: &str) -> Result<String, String> {
    let repo = repo.to_string();
    Key::Repos.validate(std::slice::from_ref(&repo))?;
    Ok(repo)
}

/// `argv` includes the leading program name.
pub fn run_from<I, T>(argv: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let Commands::Plugin { command } = Cli::parse_from(argv).command;
    let (mut stdout, mut stderr) = (io::stdout().lock(), io::stderr().lock());
    let mut output = Output::new(&mut stdout, &mut stderr);
    let code = match command {
        PluginCommands::Install(args) => {
            let options = Options {
                mode: args.consent.mode(),
                bot: args.bot,
                repos: args.repos,
            };
            let (mode, command) = (options.mode, options.command_line());
            on_this_computer(mode, &command, &mut output, |place, output| {
                install_in(place, options, output)
            })
        }
        PluginCommands::Uninstall(args) => {
            let mode = args.consent.mode();
            on_this_computer(mode, uninstall::COMMAND, &mut output, |place, output| {
                uninstall_in(place, mode, output)
            })
        }
    };
    if output.lost {
        code.max(FAILED)
    } else {
        code
    }
}

/// `ORCA_ENVIRONMENT=local` is this computer.
fn points_elsewhere() -> Vec<&'static str> {
    let given = |name: &&str| match std::env::var_os(name) {
        Some(value) if *name == "ORCA_ENVIRONMENT" => !value.is_empty() && value != "local",
        Some(value) => !value.is_empty(),
        None => false,
    };
    let names = ["ORCA_ENVIRONMENT", "ORCA_PAIRING_CODE"];
    names.into_iter().filter(given).collect()
}

/// Where the files are and the programs run.
struct Place {
    home: PathBuf,
    files: Files,
    /// An existing folder.
    folder: PathBuf,
    path: Option<OsString>,
}

/// Runs `act` when the environment is right, under the lock when it can change
/// something. `command` is the one to run again.
fn on_this_computer(
    mode: Mode,
    command: &str,
    output: &mut Output,
    act: impl FnOnce(&Place, &mut Output) -> i32,
) -> i32 {
    let elsewhere = points_elsewhere();
    if !elsewhere.is_empty() {
        output.say(&format!(
            "오류: {} 값이 있어서 다른 컴퓨터의 Orca에 연결될 수 있습니다. 설정과 처리 기록은 이 컴퓨터에 있어 아무것도 바꾸지 않았습니다",
            elsewhere.join(", ")
        ));
        output.say(&format!(
            "두 값을 빼고 다시 실행하세요: env -u ORCA_ENVIRONMENT -u ORCA_PAIRING_CODE {command}"
        ));
        return USAGE;
    }
    let home = std::env::var_os("HOME");
    let folder = match AtelierHome::new(home.clone()) {
        Ok(folder) => folder,
        Err(error) => {
            output.say(&error.line());
            return USAGE;
        }
    };
    let locked = match mode {
        Mode::Show => Ok(None),
        Mode::Ask | Mode::Apply => folder.lock("ade-install", LOCK_WAIT).map(Some),
    };
    let _lock = match locked {
        Ok(lock) => lock,
        Err(error) => {
            output.say(&error.line());
            return FAILED;
        }
    };
    let home = PathBuf::from(home.unwrap_or_default());
    let own = folder.folder();
    let place = Place {
        files: Files {
            config: folder.document("config.json", CONFIG_SCHEMA),
            record: folder.document("install.json", RECORD_SCHEMA),
        },
        folder: if own.is_dir() { own } else { &home }.to_path_buf(),
        home,
        path: std::env::var_os("PATH"),
    };
    act(&place, output)
}

impl Place {
    /// `None` also for settings with mistakes: the command tells about them
    /// before it starts a program.
    fn configured(&self, key: Key) -> Option<String> {
        let document = self.files.config.read().ok().flatten().unwrap_or_default();
        let settings = Settings::from_document(&document).ok()?;
        settings.values(key).into_iter().next()
    }

    fn orca(&self) -> OrcaCli {
        OrcaCli {
            configured: self.configured(Key::OrcaPath),
            path: self.path.clone(),
            app: APP_PATH.to_string(),
            folder: self.folder.clone(),
            limit: CALL_LIMIT,
        }
    }
}

fn install_in(place: &Place, options: Options, output: &mut Output) -> i32 {
    let (orca, folder) = (place.orca(), place.folder.clone());
    let gh = Gh::new(
        place.configured(Key::GhPath),
        place.path.clone(),
        folder.clone(),
    );
    let program = Installed {
        home: place.home.clone(),
        folder,
    };
    let outside = Outside {
        orca: &orca,
        accounts: &gh,
        program: &program,
        clock: &SystemClock,
    };
    let call = install::Call {
        installer: Installer {
            outside: &outside,
            files: &place.files,
        },
        gh: gh.program().ok(),
        orca: orca.program().ok(),
        options,
    };
    install::run(&call, &mut io::stdin().lock(), output)
}

fn uninstall_in(place: &Place, mode: Mode, output: &mut Output) -> i32 {
    let orca = place.orca();
    let call = uninstall::Call {
        uninstaller: Uninstaller {
            orca: &orca,
            files: &place.files,
        },
        mode,
    };
    uninstall::run(&call, &mut io::stdin().lock(), output)
}
