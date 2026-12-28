use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Stays until someone fixes it.
    Fix,
    /// May pass by itself.
    Transient,
}

impl Class {
    /// A code this version does not know has to be fixed.
    pub fn of(code: &str) -> Self {
        Code::parse(code).map_or(Class::Fix, Code::class)
    }

    pub fn name(self) -> &'static str {
        match self {
            Class::Fix => "fix",
            Class::Transient => "transient",
        }
    }
}

macro_rules! codes {
    ($($code:ident => $name:literal, $class:ident;)*) => {
        /// Why something failed, in a word that programs read.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Code {
            $($code,)*
        }

        impl Code {
            pub const ALL: &'static [Code] = &[$(Code::$code,)*];

            pub fn name(self) -> &'static str {
                match self {
                    $(Code::$code => $name,)*
                }
            }

            pub fn class(self) -> Class {
                match self {
                    $(Code::$code => Class::$class,)*
                }
            }
        }
    };
}

codes! {
    PathUnusable => "path_unusable", Fix;
    GhNotFound => "gh_not_found", Fix;
    GhIncompatible => "gh_incompatible", Fix;
    Auth => "auth", Fix;
    Forbidden => "forbidden", Fix;
    RepoNotFound => "repo_not_found", Fix;
    IssuesDisabled => "issues_disabled", Fix;
    TooManyIssues => "too_many_issues", Fix;
    OutputTooLarge => "output_too_large", Fix;
    UnexpectedFormat => "unexpected_format", Fix;
    BaselineRequired => "baseline_required", Fix;
    InternalError => "internal_error", Fix;
    Unknown => "unknown", Fix;
    Timeout => "timeout", Transient;
    Network => "network", Transient;
    RateLimited => "rate_limited", Transient;
    ServerError => "server_error", Transient;
    BudgetExhausted => "budget_exhausted", Transient;
    RoundUnfinished => "round_unfinished", Fix;
    LedgerUnreadable => "ledger_unreadable", Fix;
    ItemsUnclaimed => "items_unclaimed", Fix;
    CheckUnknown => "check_unknown", Fix;
}

impl Code {
    /// `None` for a code of another version.
    pub fn parse(name: &str) -> Option<Self> {
        Code::ALL.iter().copied().find(|code| code.name() == name)
    }
}
