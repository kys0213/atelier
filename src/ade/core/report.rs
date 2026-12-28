use super::outside::{Action, End};
use super::plan::Stop;
use crate::config::core::key::Job;
use crate::sources::gh::GhError;
use crate::sources::orca::{Bot, OrcaError, Refusal};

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
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// It was on already.
    Tried,

    /// What a check that worked told.
    CheckSaid(Action, String),
    /// Orca stored a text with other blanks or line ends.
    Tidied,
    /// The user changed a text of an automation that was armed.
    TextEdited,
    /// The user turned it off.
    LeftOff,
    /// The same as `LeftCut` once the user has been told.
    LeftTold,
    /// Orca does not list the registered automation with this ID.
    Gone(String),

    Stopped(Stop),
    Blocked(Blocked),
    /// The user changed a text before it was armed.
    HeldForText,
    /// An install that was turning on the one with this ID was cut, or the user
    /// turned it off.
    LeftCut(String),
    /// A text of the one with this ID is from Orca or from the user, and the
    /// automation is off.
    TextUnexplained(String),
    /// It is on, but its test did not end well.
    LeftUntried,
    /// It belongs to another bot than the chosen one. `held` keeps it off.
    OtherBot {
        held: bool,
    },
    /// The bot that it belongs to runs nothing now.
    BotPaused(Bot),
    /// The user made another one with the mark.
    Copy {
        id: String,
        name: String,
        enabled: bool,
    },
    /// Orca did not create it, and the user can do it from a chat with the bot
    /// that has this ID.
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
    /// Holds the ID.
    StoredDifferently(String),
    /// It was sent as disabled.
    CreatedOn,
    TextNotReplaced(Option<OrcaError>),
    /// The list could not be read after a text was replaced.
    TextUnknown(OrcaError),
    /// It is not as it was when the plan was made, or right before.
    ChangedMeanwhile,
    /// The list could not be read again before a change.
    NotReread(OrcaError),
    Vanished(String),
    BaselineFailed(End),
    TrialFailed(End),
    NotTurnedOn(Option<OrcaError>),
    /// It was not on, but may still come on.
    StartUnanswered {
        id: String,
        error: Option<OrcaError>,
    },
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
            Event::Created
            | Event::TextReplaced
            | Event::Baselined
            | Event::TurnedOn
            | Event::Tried => Kind::Done,
            Event::CheckSaid(..)
            | Event::Tidied
            | Event::TextEdited
            | Event::LeftOff
            | Event::LeftTold
            | Event::Gone(_)
            | Event::Copy { enabled: false, .. } => Kind::Notice,
            Event::Stopped(_)
            | Event::Blocked(_)
            | Event::HeldForText
            | Event::LeftCut(_)
            | Event::TextUnexplained(_)
            | Event::LeftUntried
            | Event::OtherBot { .. }
            | Event::BotPaused(_)
            | Event::Copy { enabled: true, .. }
            | Event::CreateRefused { .. } => Kind::Todo,
            Event::NotCreated(_)
            | Event::CreateUnknown(_)
            | Event::MarkLost(_)
            | Event::SeveralCreated(_)
            | Event::StoredDifferently(_)
            | Event::CreatedOn
            | Event::TextNotReplaced(_)
            | Event::TextUnknown(_)
            | Event::ChangedMeanwhile
            | Event::NotReread(_)
            | Event::Vanished(_)
            | Event::BaselineFailed(_)
            | Event::TrialFailed(_)
            | Event::NotTurnedOn(_)
            | Event::StartUnanswered { .. }
            | Event::TurnOnUnknown(_)
            | Event::NotTurnedOff(_)
            | Event::Unrecorded(_) => Kind::Failure,
        }
    }

    pub fn is_finished(&self) -> bool {
        matches!(self.kind(), Kind::Done | Kind::Notice)
    }

    /// Whether only the user can turn it on from now on.
    pub fn leaves_to_user(&self) -> bool {
        matches!(self, Event::LeftCut(_) | Event::StartUnanswered { .. })
    }
}

impl JobReport {
    pub fn is_finished(&self) -> bool {
        self.events.iter().all(Event::is_finished)
    }

    /// Whether another install would do more.
    pub fn is_to_repeat(&self) -> bool {
        let mut left = self.events.iter().filter(|event| !event.is_finished());
        left.any(|event| !event.leaves_to_user() && !matches!(event, Event::BotPaused(_)))
    }
}
