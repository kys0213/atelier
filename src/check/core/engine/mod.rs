//! The ledger with its pure state transitions, and the round that runs them on
//! the file.

mod condition;
mod exit;
mod handout;
mod ledger;
mod round;
mod transitions;

pub use condition::{Condition, LastCheck, OpenRound};
pub use exit::{AllRead, Exit};
pub use handout::{Acked, Due, DueItem, FailingUnit};
pub use ledger::{AckResult, Ledger, ScopeId};
pub use round::{MarkedUnit, Preview, Round, RoundError, Runner, BUDGET};
pub use transitions::{
    BaselineMark, Class, CommitReport, Failure, Forgotten, Found, Outcome, Scan, Ticket,
    TicketScope, UnitFailure, UnknownRound, Verdict,
};
