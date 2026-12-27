use super::outside::End;
use super::plan::Stop;
use crate::config::core::key::Job;
use crate::sources::gh::GhError;
use crate::sources::orca::{OrcaError, Refusal};

/// What became of the automation of a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobReport {
    pub job: Job,
    /// Whether the automation is on, when this program knows one.
    pub enabled: Option<bool>,
    pub events: Vec<Event>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Done,
    /// Something to know, and nothing to do.
    Notice,
    /// The user has to act.
    Todo,
    Failure,
}

/// Why an automation is not armed although nothing is wrong with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    NoRepos,
    GitHub(GhError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Created,
    TextReplaced,
    Baselined,
    TurnedOn,

    /// Orca stored a text with other blanks or line ends.
    Tidied,
    /// The user changed a text of an automation that was armed.
    TextEdited,
    /// The user turned it off.
    LeftOff,
    /// The user removed the automation with this ID.
    Gone(String),

    Stopped(Stop),
    Blocked(Blocked),
    /// The user changed a text before it was armed.
    HeldForText,
    /// It belongs to another bot than the chosen one. `held` keeps it off.
    OtherBot {
        held: bool,
    },
    /// Orca did not create it, and the user can do it from a chat with `bot`.
    CreateRefused {
        reason: Option<Refusal>,
        bot: String,
    },

    /// Not in the list after it was created. `None` when Orca said it was.
    NotCreated(Option<OrcaError>),
    /// The list could not be read after it was created.
    CreateUnknown(OrcaError),
    MarkLost(Vec<String>),
    SeveralCreated(Vec<String>),
    StoredDifferently,
    /// It was sent as disabled.
    CreatedOn,
    TextNotReplaced(Option<OrcaError>),
    /// The list could not be read after a text was replaced.
    TextUnknown(OrcaError),
    Vanished(String),
    BaselineFailed(End),
    TrialFailed(End),
    NotTurnedOn(Option<OrcaError>),
    /// The list could not be read after it was turned on.
    TurnOnUnknown(OrcaError),
    /// The automation with this ID should be off.
    NotTurnedOff(String),
    /// The install record could not be written. Holds the line for the user.
    Unrecorded(String),
}

impl Event {
    pub fn kind(&self) -> Kind {
        match self {
            Event::Created | Event::TextReplaced | Event::Baselined | Event::TurnedOn => Kind::Done,
            Event::Tidied | Event::TextEdited | Event::LeftOff | Event::Gone(_) => Kind::Notice,
            Event::Stopped(_)
            | Event::Blocked(_)
            | Event::HeldForText
            | Event::OtherBot { .. }
            | Event::CreateRefused { .. } => Kind::Todo,
            Event::NotCreated(_)
            | Event::CreateUnknown(_)
            | Event::MarkLost(_)
            | Event::SeveralCreated(_)
            | Event::StoredDifferently
            | Event::CreatedOn
            | Event::TextNotReplaced(_)
            | Event::TextUnknown(_)
            | Event::Vanished(_)
            | Event::BaselineFailed(_)
            | Event::TrialFailed(_)
            | Event::NotTurnedOn(_)
            | Event::TurnOnUnknown(_)
            | Event::NotTurnedOff(_)
            | Event::Unrecorded(_) => Kind::Failure,
        }
    }

    pub fn is_finished(&self) -> bool {
        matches!(self.kind(), Kind::Done | Kind::Notice)
    }
}

impl JobReport {
    pub fn is_finished(&self) -> bool {
        self.events.iter().all(Event::is_finished)
    }
}
