use super::install::{self, Call, Mode, Options};
use super::output::Output;
use crate::ade::core::facts::{Files, RECORD_SCHEMA};
use crate::ade::core::install::Installer;
use crate::ade::core::outside::{Installed, Outside};
use crate::config::core::key::Key;
use crate::config::core::settings::{Settings, SCHEMA as CONFIG_SCHEMA};
use crate::shared::clock::SystemClock;
use crate::shared::store::{AtelierHome, StoreError, LOCK_WAIT};
use crate::sources::gh::Gh;
use crate::sources::orca::{OrcaCli, APP_PATH, CALL_LIMIT};
use clap::{Args, Parser, Subcommand};
use std::ffi::OsString;
use std::io::{self, IsTerminal as _};
use std::path::PathBuf;

const FAILED: i32 = 1;
const USAGE: i32 = 2;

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
    /// Apply the plan without asking
    #[arg(long)]
    yes: bool,
    /// Only show the plan, also with --yes
    #[arg(long)]
    dry_run: bool,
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
    let Commands::Plugin {
        command: PluginCommands::Install(args),
    } = Cli::parse_from(argv).command;
    let in_terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
    let options = Options {
        mode: match (args.dry_run, args.yes) {
            (true, _) => Mode::Show,
            (false, true) => Mode::Apply,
            (false, false) if in_terminal => Mode::Ask,
            (false, false) => Mode::Show,
        },
        bot: args.bot,
        repos: args.repos,
    };
    let (mut stdout, mut stderr) = (io::stdout().lock(), io::stderr().lock());
    let mut output = Output::new(&mut stdout, &mut stderr);
    let code = install(options, &mut output);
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

fn install(options: Options, output: &mut Output) -> i32 {
    let elsewhere = points_elsewhere();
    if !elsewhere.is_empty() {
        output.say(&format!(
            "오류: {} 값이 있어서 다른 컴퓨터의 Orca에 연결될 수 있습니다. 설정과 처리 기록은 이 컴퓨터에 있어 아무것도 바꾸지 않았습니다",
            elsewhere.join(", ")
        ));
        output.say(&format!(
            "두 값을 빼고 다시 실행하세요: env -u ORCA_ENVIRONMENT -u ORCA_PAIRING_CODE {}",
            options.command_line()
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
    let lock = match options.mode {
        Mode::Show => None,
        Mode::Ask | Mode::Apply => match folder.lock("ade-install", LOCK_WAIT) {
            Ok(lock) => Some(lock),
            Err(error) => return fail(&error, output),
        },
    };
    let code = install_in(
        PathBuf::from(home.unwrap_or_default()),
        &folder,
        options,
        output,
    );
    drop(lock);
    code
}

fn fail(error: &StoreError, output: &mut Output) -> i32 {
    output.say(&error.line());
    FAILED
}

fn install_in(home: PathBuf, folder: &AtelierHome, options: Options, output: &mut Output) -> i32 {
    let files = Files {
        config: folder.document("config.json", CONFIG_SCHEMA),
        record: folder.document("install.json", RECORD_SCHEMA),
    };
    // A file with mistakes is told about before either program is started.
    let configured = |key| {
        let document = files.config.read().ok().flatten().unwrap_or_default();
        let settings = Settings::from_document(&document).ok()?;
        settings.values(key).into_iter().next()
    };
    let path = std::env::var_os("PATH");
    let run_in = if folder.folder().is_dir() {
        folder.folder().to_path_buf()
    } else {
        home.clone()
    };
    let gh = Gh::new(configured(Key::GhPath), path.clone(), run_in.clone());
    let orca = OrcaCli {
        configured: configured(Key::OrcaPath),
        path,
        app: APP_PATH.to_string(),
        folder: run_in.clone(),
        limit: CALL_LIMIT,
    };
    let program = Installed {
        home,
        folder: run_in,
    };
    let outside = Outside {
        orca: &orca,
        accounts: &gh,
        program: &program,
        clock: &SystemClock,
    };
    let call = Call {
        installer: Installer {
            outside: &outside,
            files: &files,
        },
        gh: gh.program().ok(),
        orca: orca.program().ok(),
        options,
    };
    install::run(&call, &mut io::stdin().lock(), output)
}
