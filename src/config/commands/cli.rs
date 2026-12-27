use crate::config::commands::{ConfigError, ConfigService};
use crate::config::core::key::Key;
use crate::config::core::settings::{Setting, Settings, SCHEMA};
use crate::shared::store::AtelierHome;
use clap::{CommandFactory as _, Parser, Subcommand};
use std::io::{self, Write as _};
use std::path::Path;

const OK: i32 = 0;
const NO_VALUE: i32 = 1;
const USAGE: i32 = 2;
const BAD_CONFIG: i32 = 3;
const OUTPUT_FAILED: i32 = 5;

#[derive(Parser)]
#[command(
    name = "config",
    version,
    about = "Read and change the settings of this computer",
    arg_required_else_help = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Print the value in use, one list item per line (exit 1 when there is none)
    Get {
        #[arg(value_parser = parse_key)]
        key: Key,
    },
    /// Replace a value; a list key takes every item as its own argument
    Set {
        #[arg(value_parser = parse_key)]
        key: Key,
        #[arg(required_unless_present = "unset", conflicts_with = "unset")]
        values: Vec<String>,
        /// Remove the key so that its default applies
        #[arg(long)]
        unset: bool,
    },
    /// Print every key and warn about entries this version does not know
    List,
}

fn parse_key(name: &str) -> Result<Key, String> {
    Key::parse(name).ok_or_else(|| {
        format!(
            "모르는 key입니다. 쓸 수 있는 key: {}",
            Key::ALL.map(Key::name).join(", ")
        )
    })
}

/// `argv` includes the leading program name.
pub fn run_from<I, T>(argv: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    run(Cli::parse_from(argv))
}

pub fn run(cli: Cli) -> i32 {
    if let Commands::Set { key, values, .. } = &cli.command {
        if values.len() > 1 && !key.is_list() {
            let message = format!("{}에는 값을 하나만 적으세요", key.name());
            let _ = Cli::command()
                .error(clap::error::ErrorKind::TooManyValues, message)
                .print();
            return USAGE;
        }
    }
    let service = AtelierHome::new(std::env::var_os("HOME"))
        .map(|home| ConfigService::new(home.document("config.json", SCHEMA)))
        .map_err(ConfigError::from);
    match service.and_then(|service| execute(&service, cli.command)) {
        Ok(code) => code,
        Err(error) => {
            say(&format!("오류: {error}"));
            BAD_CONFIG
        }
    }
}

fn execute(service: &ConfigService, command: Commands) -> Result<i32, ConfigError> {
    match command {
        Commands::Get { key } => match service.settings()?.get(key) {
            Some(setting) => Ok(print(&lines(setting.values()))),
            None => {
                let name = key.name();
                say(&format!(
                    "{name}: 값이 없습니다. `atelier config set {name} <값>`으로 정하세요"
                ));
                Ok(NO_VALUE)
            }
        },
        Commands::Set { key, values, .. } => {
            service.set(key, &values)?;
            for path in values.iter().filter(|_| key.is_path()) {
                if !Path::new(path).is_file() {
                    say(&format!("경고: {path}: 파일이 없습니다"));
                }
            }
            let done = if values.is_empty() {
                "지웠습니다"
            } else {
                "저장했습니다"
            };
            say(&format!("{}: {done}", key.name()));
            Ok(OK)
        }
        Commands::List => {
            let settings = service.settings()?;
            for warning in settings.warnings() {
                say(&format!("경고: {warning}"));
            }
            Ok(print(&lines(&Key::ALL.map(|key| describe(&settings, key)))))
        }
    }
}

fn describe(settings: &Settings, key: Key) -> String {
    let name = key.name();
    match settings.get(key) {
        None => format!("{name} = (없음)"),
        Some(Setting::Stored(values)) => format!("{name} = {}", values.join(" ")),
        Some(Setting::Default(values)) => format!("{name} = {} (기본값)", values.join(" ")),
    }
}

fn lines(items: &[String]) -> String {
    items.iter().map(|item| format!("{item}\n")).collect()
}

fn print(text: &str) -> i32 {
    let mut stdout = io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => OK,
        Err(_) => OUTPUT_FAILED,
    }
}

fn say(message: &str) {
    let _ = writeln!(io::stderr(), "{message}");
}
