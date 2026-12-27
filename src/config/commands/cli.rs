use crate::config::commands::{ConfigError, ConfigService};
use crate::config::core::key::Key;
use crate::config::core::settings::{Problem, Setting, Settings, SCHEMA};
use crate::shared::store::{AtelierHome, StoreError};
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
            say(&store_error_line(&error));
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

fn error_lines(error: &ConfigError, file: &Path) -> Vec<String> {
    match error {
        ConfigError::Store(error) => vec![store_error_line(error)],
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

/// Scripts look for these names to tell that trying again is enough.
fn store_error_line(error: &StoreError) -> String {
    match error {
        StoreError::LockBusy { .. } => format!("오류[lock_busy]: {error}"),
        StoreError::FileChanged { .. } => format!("오류[file_changed]: {error}"),
        _ => format!("오류: {error}"),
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
                say(&format!("경고: {name}: 모르는 점검 {check:?}도 지웠습니다"));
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

/// Shows characters that would move the cursor or reorder the text as `\u{…}`.
fn escape_unprintable(text: &str) -> String {
    let mut shown = String::new();
    for c in text.chars() {
        let hidden = c.is_control()
            || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        if hidden {
            shown.extend(c.escape_unicode());
        } else {
            shown.push(c);
        }
    }
    shown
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_failures_worth_another_try_are_named() {
        let path = std::path::PathBuf::from("/x");
        let busy = StoreError::LockBusy { path: path.clone() };
        assert!(store_error_line(&busy).starts_with("오류[lock_busy]: "));
        let changed = store_error_line(&StoreError::FileChanged { path });
        assert!(changed.starts_with("오류[file_changed]: ") && changed.contains("다시 실행"));
        assert!(store_error_line(&StoreError::Home).starts_with("오류: "));
    }
}
