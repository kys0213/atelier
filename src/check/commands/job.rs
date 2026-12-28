use super::hints::Lack;
use crate::check::core::engine::ScopeId;
use crate::check::core::rules::health_check::{HealthCheck, WatchedJob, WatchedUnit};
use crate::check::core::rules::new_issue::NewIssue;
use crate::check::core::rules::CheckRule;
use crate::config::commands::cli::error_lines;
use crate::config::commands::ConfigService;
use crate::config::core::checks::{Rule, SkippedChecks};
use crate::config::core::key::{Job, Key};
use crate::config::core::settings::{Settings, SCHEMA as CONFIG_SCHEMA};
use crate::shared::store::{AtelierHome, Document};
use crate::sources::gh::Gh;
use std::ffi::OsString;

const LEDGER_SCHEMA: u64 = 1;

/// A job as the settings describe it.
pub struct JobChecks {
    pub job: Job,
    pub ledger: Document,
    pub rules: Vec<Box<dyn CheckRule>>,
    pub skipped_checks: SkippedChecks,
    /// Jobs whose commands end before they open the ledger.
    pub lacking: Vec<(Job, Lack)>,
    /// Entries of the settings that this version skips.
    pub warnings: Vec<String>,
}

impl JobChecks {
    /// `home` and `path` are the values of HOME and PATH. The error holds the
    /// lines for the user.
    pub fn load(
        name: &str,
        home: Option<OsString>,
        path: Option<OsString>,
    ) -> Result<Self, Vec<String>> {
        let job = parse_job(name).map_err(|line| vec![line])?;
        let home = AtelierHome::new(home).map_err(|error| vec![error.line()])?;
        let config = ConfigService::new(home.document("config.json", CONFIG_SCHEMA));
        let settings = config
            .settings()
            .map_err(|error| error_lines(&error, config.path()))?;
        let after_warnings = |error: String| {
            let warnings = settings.warnings().iter();
            let warnings = warnings.map(|warning| format!("경고: {warning}"));
            warnings.chain([error]).collect::<Vec<_>>()
        };
        let rules = settings.rules(job).into_iter().map(|rule| match rule {
            Rule::NewIssue => new_issue(&settings, &home, path.clone()),
            Rule::HealthCheck => Ok(health_check(&settings, &home)),
        });
        let rules: Vec<_> = rules.collect::<Result<_, _>>().map_err(after_warnings)?;
        if rules.is_empty() {
            return Err(after_warnings(format!(
                "오류: {}에 이 버전이 아는 점검이 없습니다",
                Key::Checks(job).name()
            )));
        }
        let lacking = Job::ALL.into_iter().filter_map(|job| {
            let rules = settings.rules(job);
            if rules.is_empty() {
                return Some((job, Lack::KnownCheck));
            }
            let nothing = rules.iter().all(|rule| settings.units(*rule).is_empty());
            nothing.then_some((job, Lack::Repo))
        });
        Ok(JobChecks {
            job,
            ledger: ledger(&home, job),
            rules,
            skipped_checks: settings.skipped_checks(job),
            lacking: lacking.collect(),
            warnings: settings.warnings().to_vec(),
        })
    }
}

/// The error is the line for the user.
pub fn parse_job(name: &str) -> Result<Job, String> {
    Job::parse(name).ok_or_else(|| {
        let known = Job::ALL.map(Job::name).join(", ");
        format!("오류: 모르는 작업입니다: {name:?}. 쓸 수 있는 작업: {known}")
    })
}

fn ledger(home: &AtelierHome, job: Job) -> Document {
    home.document(&format!("state/{}.json", job.name()), LEDGER_SCHEMA)
}

/// Of the job that does the watching, only the settings are watched.
fn health_check(settings: &Settings, home: &AtelierHome) -> Box<dyn CheckRule> {
    let watched = |job| {
        let rules = settings.rules(job);
        let watches = rules.contains(&Rule::HealthCheck);
        let units = |rule| {
            let names = settings.units(rule).into_iter();
            names.map(move |name| WatchedUnit {
                scope: ScopeId::new(rule, &name),
                name,
            })
        };
        WatchedJob {
            job,
            ledger: (!watches).then(|| ledger(home, job)),
            units: rules.into_iter().flat_map(units).collect(),
            skipped_checks: settings.skipped_checks(job),
        }
    };
    Box::new(HealthCheck {
        jobs: Job::ALL.into_iter().map(watched).collect(),
    })
}

fn new_issue(
    settings: &Settings,
    home: &AtelierHome,
    path: Option<OsString>,
) -> Result<Box<dyn CheckRule>, String> {
    let single = |key| settings.values(key).into_iter().next();
    let repos = settings.values(Key::Repos);
    if repos.is_empty() {
        return Err(
            "오류: 새 이슈를 볼 저장소가 없습니다. `atelier config set repos <owner/repo>`로 정하세요"
                .to_string(),
        );
    }
    Ok(Box::new(NewIssue {
        gh: Gh::new(single(Key::GhPath), path, home.folder().to_path_buf()),
        repos,
        account: single(Key::Account),
    }))
}
