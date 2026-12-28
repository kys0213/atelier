use crate::config::commands::{ConfigError, ConfigService};
use crate::config::core::checks::{cut_check, Rule};
use crate::config::core::key::{Job, Key};
use crate::config::core::settings::{Problem, Setting, Settings, SCHEMA};
use crate::shared::store::AtelierHome;
use crate::shared::text::escape_unprintable;
use clap::{CommandFactory as _, Parser, Subcommand};
use std::io::{self, Write as _};
use std::os::unix::fs::PermissionsExt as _;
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
    let home = match AtelierHome::new(std::env::var_os("HOME")) {
        Ok(home) => home,
        Err(error) => {
            say(&error.line());
            return BAD_CONFIG;
        }
    };
    let service = ConfigService::new(home.document("config.json", SCHEMA));
    match execute(&service, cli.command) {
        Ok(code) => code,
        Err(error) => {
            for line in error_lines(&error, service.path()) {
                say(&line);
            }
            BAD_CONFIG
        }
    }
}

/// The lines for the user. `file` is the settings file.
pub fn error_lines(error: &ConfigError, file: &Path) -> Vec<String> {
    match error {
        ConfigError::Store(error) => vec![error.line()],
        ConfigError::Invalid(problems) => problems
            .iter()
            .map(|problem| format!("오류: {}", in_file(problem, file)))
            .collect(),
        ConfigError::Refused(refusal) => {
            let added = refusal.added.iter().map(|problem| match problem {
                Problem::NotAnObject { .. } => format!("오류: {}", in_file(problem, file)),
                Problem::BadValue { .. } | Problem::Overlap { .. } => format!("오류: {problem}"),
            });
            let hints = refusal.fix_first.iter().map(|([first, second], rule)| {
                format!(
                    "이미 겹친 점검부터 고치세요: {}와 {} 가운데 하나에서 {}를 빼고 다시 실행하세요",
                    Key::Checks(*first).name(),
                    Key::Checks(*second).name(),
                    rule.name()
                )
            });
            added.chain(hints).collect()
        }
    }
}

fn in_file(problem: &Problem, file: &Path) -> String {
    format!("{}: {problem}", file.display())
}

fn execute(service: &ConfigService, command: Commands) -> Result<i32, ConfigError> {
    match command {
        Commands::Get { key } => match service.settings()?.get(key) {
            Some(setting) if matches!(key, Key::Checks(_)) => {
                let names = setting.values().iter().map(|name| escape_unprintable(name));
                Ok(print(&lines(&names.collect::<Vec<_>>())))
            }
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
            let name = key.name();
            let updated = service.set(key, &values)?;
            for path in values.iter().filter(|_| key.is_path()) {
                if let Some(reason) = cannot_run(path) {
                    say(&format!("경고: {path:?}: {reason}"));
                }
            }
            for check in updated.value.forgotten {
                let shown = match cut_check(&check) {
                    Some(start) => format!("{start:?}…"),
                    None => format!("{check:?}"),
                };
                say(&format!("경고: {name}: 모르는 점검 {shown}도 지웠습니다"));
            }
            for problem in updated.value.remaining {
                let problem = in_file(&problem, service.path());
                say(&format!("경고: 아직 고쳐야 할 오류가 있습니다: {problem}"));
            }
            if let Some(error) = updated.unsynced {
                say(&format!(
                    "경고: 저장했지만 디스크까지 내려갔는지 확인하지 못했습니다 ({error})"
                ));
            }
            if let Some(path) = updated.created {
                say(&format!("새 설정 파일을 만들었습니다: {}", path.display()));
            }
            let done = if values.is_empty() {
                "지웠습니다"
            } else {
                "저장했습니다"
            };
            say(&format!("{name}: {done}"));
            if key == Key::Repos && !values.is_empty() {
                if let Some(job) = job_with(service, Rule::NewIssue) {
                    say(&format!(
                        "처음 넣은 저장소가 있으면 `atelier check baseline {}`로 지금 있는 이슈를 확인한 것으로 표시하세요",
                        job.name()
                    ));
                }
            }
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

/// `None` when no job has the rule or the settings have mistakes.
fn job_with(service: &ConfigService, rule: Rule) -> Option<Job> {
    let settings = service.settings().ok()?;
    let mut jobs = Job::ALL.into_iter();
    jobs.find(|job| settings.rules(*job).contains(&rule))
}

fn describe(settings: &Settings, key: Key) -> String {
    let name = key.name();
    match settings.get(key) {
        None => format!("{name} = (없음)"),
        Some(Setting::Stored(values)) => {
            format!("{name} = {}", escape_unprintable(&values.join(" ")))
        }
        Some(Setting::Default(values)) => format!("{name} = {} (기본값)", values.join(" ")),
    }
}

fn cannot_run(path: &str) -> Option<&'static str> {
    match std::fs::metadata(path) {
        Ok(file) if !file.is_file() => Some("파일이 아닙니다"),
        Ok(file) if file.permissions().mode() & 0o111 == 0 => Some("실행 권한이 없습니다"),
        Ok(_) => None,
        Err(_) => Some("파일이 없습니다"),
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
