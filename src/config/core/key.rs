use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;

static REPO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z0-9][A-Za-z0-9_-]{0,38}/[A-Za-z0-9._-]{1,100}$").expect("valid pattern")
});

const MAX_ID_CHARS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Intake,
    Health,
}

impl Job {
    pub const ALL: [Job; 2] = [Job::Intake, Job::Health];

    pub fn name(self) -> &'static str {
        match self {
            Job::Intake => "intake",
            Job::Health => "health",
        }
    }

    pub fn parse(name: &str) -> Option<Job> {
        Job::ALL.into_iter().find(|job| job.name() == name)
    }

    fn default_check(self) -> &'static str {
        match self {
            Job::Intake => "new",
            Job::Health => "health",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Repos,
    Account,
    GhPath,
    OrcaPath,
    Checks(Job),
    Bot(Job),
}

impl Key {
    pub const ALL: [Key; 8] = [
        Key::Repos,
        Key::Account,
        Key::GhPath,
        Key::OrcaPath,
        Key::Checks(Job::Intake),
        Key::Bot(Job::Intake),
        Key::Checks(Job::Health),
        Key::Bot(Job::Health),
    ];

    pub fn parse(name: &str) -> Option<Key> {
        Key::ALL.into_iter().find(|key| key.name() == name)
    }

    pub fn path(self) -> Vec<&'static str> {
        match self {
            Key::Repos => vec!["repos"],
            Key::Account => vec!["account"],
            Key::GhPath => vec!["paths", "gh"],
            Key::OrcaPath => vec!["paths", "orca"],
            Key::Checks(job) => vec!["jobs", job.name(), "checks"],
            Key::Bot(job) => vec!["jobs", job.name(), "bot"],
        }
    }

    pub fn name(self) -> String {
        self.path().join(".")
    }

    pub fn is_list(self) -> bool {
        matches!(self, Key::Repos | Key::Checks(_))
    }

    pub fn is_path(self) -> bool {
        matches!(self, Key::GhPath | Key::OrcaPath)
    }

    pub fn default_values(self) -> Option<Vec<String>> {
        match self {
            Key::Checks(job) => Some(vec![job.default_check().to_string()]),
            _ => None,
        }
    }

    /// Checks the form of the values. Whether a check name is known is not
    /// part of the form.
    pub fn validate(self, values: &[String]) -> Result<(), String> {
        for value in values {
            let valid = match self {
                Key::Repos => is_repo(value),
                Key::Account | Key::Bot(_) => is_id(value),
                Key::GhPath | Key::OrcaPath => is_absolute_path(value),
                Key::Checks(_) => true,
            };
            if !valid {
                return Err(format!("{value:?}: {}", self.expected(value)));
            }
        }
        if self == Key::Repos {
            for (index, repo) in values.iter().enumerate() {
                if values[..index].iter().any(|r| r.eq_ignore_ascii_case(repo)) {
                    return Err(format!("{repo:?}: 같은 저장소가 두 번 있습니다"));
                }
            }
        }
        Ok(())
    }

    fn expected(self, value: &str) -> &'static str {
        match self {
            Key::Repos if value.ends_with(".git") => "끝의 `.git`을 빼고 `owner/repo`로 적으세요",
            Key::Repos => "github.com 저장소를 `owner/repo` 형식으로 적으세요",
            Key::Account | Key::Bot(_) => "제어 문자가 없고 `-`로 시작하지 않는 1~128자로 적으세요",
            Key::GhPath | Key::OrcaPath => "절대 경로로 적으세요",
            Key::Checks(_) => "점검 이름을 적으세요",
        }
    }
}

fn is_repo(value: &str) -> bool {
    REPO.is_match(value)
        && !value.ends_with("/.")
        && !value.ends_with("/..")
        && !value.ends_with(".git")
}

fn is_id(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && !value.chars().any(char::is_control)
        && value.chars().count() <= MAX_ID_CHARS
}

fn is_absolute_path(value: &str) -> bool {
    Path::new(value).is_absolute() && !value.chars().any(char::is_control)
}
